//! Background drift watch thread and report-only live drift sweep endpoint.

use super::apply::surface_op_log_record_failure;
use super::endpoints::{
    build_otti_availability_response, build_serve_timestamp_now, build_string_array,
    get_declared_targets,
};
use super::{
    BTreeSet, Map, ServeState, Target, Value, build_declared_targets, build_templated_text, keys,
};
use crate::apply::get_target_label;
use crate::drift::{
    DriftReport, GraphNode, build_drift_report, check_graph_watch, fetch_graph_nodes,
};
use crate::http::{HttpResponse, UreqHttpRequester};
use crate::op_log::OpLogRecord;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Owned state of the background drift watch.
struct DriftWatchState {
    /// Shared service state supplying config, targets and the op log.
    state: Arc<ServeState>,
    /// Otti server base url watched for graph revisions.
    server_url: String,
    /// Otti read token of the conditional graph requests.
    token: String,
    /// Seconds between watch polls.
    interval_seconds: u64,
}

/// Starts the tier-1 conditional graph watch when Otti is configured.
///
/// Startup and later poll failures are surfaced on stderr and never stop
/// the watch: the next sweep still reports whatever drift remains.
pub(super) fn start_drift_watch(
    state: &Arc<ServeState>,
    stop: Arc<(Mutex<bool>, Condvar)>,
) -> Option<std::thread::JoinHandle<()>> {
    let server = match &state.arguments.otti_server {
        Some(server)
            if !state.arguments.otti_read_token.is_empty()
                && state.arguments.drift_watch_interval_seconds > 0 =>
        {
            server.clone()
        }
        _ => return None,
    };
    if let Err(message) = build_declared_targets(state) {
        surface_drift_watch_failure(&message);
        return None;
    }
    let watch = DriftWatchState {
        state: Arc::clone(state),
        server_url: server,
        token: state.arguments.otti_read_token.clone(),
        interval_seconds: state.arguments.drift_watch_interval_seconds,
    };
    Some(std::thread::spawn(move || poll_drift_watch(watch, stop)))
}

/// Polls the Otti graph conditionally until the process stops or the
/// listener loop stops the watch.
///
/// The watched revision advances only after a changed response has
/// been fully processed from its own body, so a failed record append
/// retries on the next poll instead of losing the revision.
fn poll_drift_watch(watch: DriftWatchState, stop: Arc<(Mutex<bool>, Condvar)>) {
    let mut etag: Option<String> = None;
    loop {
        if is_stop_requested(&stop) {
            return;
        }
        match check_graph_watch(
            &UreqHttpRequester,
            &watch.server_url,
            &watch.token,
            etag.as_deref(),
        ) {
            Ok(result) => {
                if is_stop_requested(&stop) {
                    return;
                }
                let processed = match result.changed {
                    true => record_detected_drift(&watch, &result.nodes),
                    false => true,
                };
                if processed && let Some(current) = &result.etag {
                    etag = Some(current.clone());
                }
            }
            Err(error) => surface_drift_watch_failure(&error.0),
        }
        wait_for_drift_watch_interval(&stop, watch.interval_seconds);
    }
}

/// Returns whether a stop was requested on the shared stop signal.
pub(super) fn is_stop_requested(stop: &Arc<(Mutex<bool>, Condvar)>) -> bool {
    *stop.0.lock().expect("stop signal lock")
}

/// Asks background loops sharing the signal to stop and wakes their waits.
pub(super) fn request_stop(stop: &Arc<(Mutex<bool>, Condvar)>) {
    *stop.0.lock().expect("stop signal lock") = true;
    stop.1.notify_all();
}

/// Waits one watch interval, waking early when the watch is stopped.
///
/// The predicate is rechecked inside the wait, so a stop signalled
/// while a graph request was in flight (before this wait began) is
/// not lost.
fn wait_for_drift_watch_interval(stop: &Arc<(Mutex<bool>, Condvar)>, seconds: u64) {
    let guard = match stop.0.lock() {
        Ok(guard) => guard,
        Err(poison) => poison.into_inner(),
    };
    let _wait = stop
        .1
        .wait_timeout_while(guard, Duration::from_secs(seconds), |stopped| !*stopped);
}

/// Records drift detected in one changed graph response.
///
/// Returns whether the response was fully processed: an empty report
/// records nothing, a failed append is surfaced on stderr and reports
/// false so the watched revision is not advanced past it.
fn record_detected_drift(watch: &DriftWatchState, nodes: &[GraphNode]) -> bool {
    let targets = match build_declared_targets(&watch.state) {
        Ok(targets) => targets,
        Err(message) => {
            surface_drift_watch_failure(&message);
            return false;
        }
    };
    let declared: Vec<String> = targets.iter().map(get_target_label).collect();
    let live = get_live_label_sets(nodes, &targets);
    let report = build_drift_report_for_targets(&declared, &live);
    match report.missing.is_empty() && report.stopped.is_empty() && report.orphaned.is_empty() {
        true => true,
        false => {
            let record = build_drift_op_log_record(&watch.state.arguments.reference, &report);
            match watch.state.op_log.append(&record) {
                Ok(_entry) => true,
                Err(error) => {
                    surface_op_log_record_failure(&error);
                    false
                }
            }
        }
    }
}

/// Reports one drift watch failure on stderr.
fn surface_drift_watch_failure(error: &str) {
    eprintln!(
        "{}",
        build_templated_text(
            keys::SERVE_DRIFT_WATCH_ERROR_MESSAGE,
            &[(keys::ERROR_PLACEHOLDER, error)],
        )
    );
}

/// Builds the JSON detail object of one drift report.
///
/// Details carry only the missing, stopped and orphaned labels.
fn build_drift_detail(report: &DriftReport) -> Map<String, Value> {
    let mut detail = Map::new();
    detail.insert(
        keys::SERVE_MISSING_KEY.to_string(),
        build_string_array(&report.missing),
    );
    detail.insert(
        keys::SERVE_STOPPED_KEY.to_string(),
        build_string_array(&report.stopped),
    );
    detail.insert(
        keys::SERVE_ORPHANED_KEY.to_string(),
        build_string_array(&report.orphaned),
    );
    detail
}

/// Builds one op-log record of a detected drift change.
fn build_drift_op_log_record(reference: &str, report: &DriftReport) -> OpLogRecord {
    OpLogRecord {
        timestamp: build_serve_timestamp_now(),
        actor: keys::OTTI_DEFAULT_ACTOR.to_string(),
        operation: keys::SERVE_DRIFT_OPERATION.to_string(),
        plan_id: None,
        reference: Some(reference.to_string()),
        result: keys::SERVE_DRIFT_RESULT_DETECTED.to_string(),
        detail: Value::Object(build_drift_detail(report)),
    }
}

/// Builds the report-only drift sweep response (tier 2).
///
/// Declared-only operation keeps working with Otti down: an unset or
/// unreachable Otti server reports an empty report with
/// `otti_available` false instead of failing the request. Orphaned
/// live containers are reported under their public id.
pub(super) fn build_drift_response(state: &ServeState) -> HttpResponse {
    match get_declared_targets(state) {
        Ok(targets) => {
            let declared: Vec<String> = targets.iter().map(get_target_label).collect();
            let (report, otti_available) = match get_live_label_sets_from_otti(state, &targets) {
                Some(live) => (build_drift_report_for_targets(&declared, &live), true),
                None => (DriftReport::default(), false),
            };
            build_otti_availability_response(build_drift_detail(&report), otti_available)
        }
        Err(response) => response,
    }
}

/// Live labels projected from the Otti graph.
///
/// Alive and stopped hold only labels of declared targets a container
/// node matched exactly; orphaned holds the public ids of unmatched
/// containers in its own namespace, so a public id spelled like a
/// declared label can never satisfy that target.
#[derive(Default)]
struct LiveLabelSets {
    /// Declared labels with an alive matched container.
    alive: BTreeSet<String>,
    /// Declared labels with a stopped matched container.
    stopped: BTreeSet<String>,
    /// Public ids of unmatched alive or stopped containers.
    orphaned: BTreeSet<String>,
}

/// Builds one drift report from declared labels and live label sets.
fn build_drift_report_for_targets(declared: &[String], live: &LiveLabelSets) -> DriftReport {
    let mut report = build_drift_report(declared, &live.alive, &live.stopped);
    report.orphaned = live.orphaned.iter().cloned().collect();
    report
}

/// Returns the alive and stopped labels of the declared targets, plus
/// whether the Otti graph could be read at all.
pub(super) fn get_live_labels(
    state: &ServeState,
    targets: &[Target],
) -> (Vec<String>, Vec<String>, bool) {
    match get_live_label_sets_from_otti(state, targets) {
        Some(live) => {
            let declared: Vec<String> = targets.iter().map(get_target_label).collect();
            let alive: Vec<String> = declared
                .iter()
                .filter(|label| live.alive.contains(*label))
                .cloned()
                .collect();
            let stopped: Vec<String> = declared
                .iter()
                .filter(|label| live.stopped.contains(*label) && !live.alive.contains(*label))
                .cloned()
                .collect();
            (alive, stopped, true)
        }
        None => (Vec::new(), Vec::new(), false),
    }
}

/// Returns the live label sets of the Otti graph, when it can be read.
fn get_live_label_sets_from_otti(state: &ServeState, targets: &[Target]) -> Option<LiveLabelSets> {
    let server = match &state.arguments.otti_server {
        Some(server) if !state.arguments.otti_read_token.is_empty() => server,
        _ => return None,
    };
    match fetch_graph_nodes(&UreqHttpRequester, server, &state.arguments.otti_read_token) {
        Ok(nodes) => Some(get_live_label_sets(&nodes, targets)),
        Err(_error) => None,
    }
}

/// Projects live graph nodes onto live label sets.
///
/// A container node with a `host/project/service` public id accounts
/// for the declared target on that host with that project name; any
/// other alive or stopped container is orphaned under its own public
/// id, which is how orphaned live workloads surface.
fn get_live_label_sets(nodes: &[GraphNode], targets: &[Target]) -> LiveLabelSets {
    let mut live = LiveLabelSets::default();
    for node in nodes {
        if node.kind == keys::GRAPH_NODE_KIND_CONTAINER {
            insert_live_node(&mut live, node, targets);
        }
    }
    live
}

/// Inserts one container node into the live label sets.
fn insert_live_node(live: &mut LiveLabelSets, node: &GraphNode, targets: &[Target]) {
    match get_matched_target_label(node, targets) {
        Some(label) => match node.state.as_str() {
            keys::GRAPH_NODE_STATE_ALIVE => {
                live.alive.insert(label);
            }
            keys::GRAPH_NODE_STATE_STOPPED => {
                live.stopped.insert(label);
            }
            _ => {}
        },
        None => {
            if is_live_node_state(&node.state) {
                live.orphaned.insert(node.public_id.clone());
            }
        }
    }
}

/// Returns whether one node state counts as a live workload state.
fn is_live_node_state(state: &str) -> bool {
    matches!(
        state,
        keys::GRAPH_NODE_STATE_ALIVE | keys::GRAPH_NODE_STATE_STOPPED
    )
}

/// Returns the declared label one live container node accounts for.
fn get_matched_target_label(node: &GraphNode, targets: &[Target]) -> Option<String> {
    for target in targets {
        if node_matches_target(node, target) {
            return Some(get_target_label(target));
        }
    }
    None
}

/// Returns whether one graph node belongs to one declared target.
///
/// Container nodes are identified by `host/project/service` public ids.
/// Workload targets match on host and project name; ingress components
/// match on their compose node name, which differs from the component
/// name for traefik and authelia.
fn node_matches_target(node: &GraphNode, target: &Target) -> bool {
    match node.kind == keys::GRAPH_NODE_KIND_CONTAINER {
        false => false,
        true => {
            let segments: Vec<&str> = node.public_id.split(keys::PATH_SEPARATOR).collect();
            match segments.as_slice() {
                [host_id, project, service] => {
                    *host_id == target.host_id && matches_target_segments(target, project, service)
                }
                _ => false,
            }
        }
    }
}

/// Returns whether one node's project and service segments belong to a
/// declared target.
///
/// Ingress components with a known compose node match on both
/// segments, so sibling services sharing an ingress project stay
/// unmatched; every other target matches on project name with a named
/// service.
fn matches_target_segments(target: &Target, project: &str, service: &str) -> bool {
    let Some(node_name) = get_ingress_compose_node_name(target) else {
        return project == target.name && !service.is_empty();
    };
    let segments: Vec<&str> = node_name.split(keys::PATH_SEPARATOR).collect();
    match segments.as_slice() {
        [expected_project, expected_service] => {
            project == *expected_project && service == *expected_service
        }
        _ => false,
    }
}

/// Returns the compose `project/service` node name of one target, when
/// the target is an ingress component with a known compose node.
fn get_ingress_compose_node_name(target: &Target) -> Option<&'static str> {
    match (target.kind.as_str(), target.name.as_str()) {
        (keys::TARGET_KIND_INGRESS, keys::VIA_TRAEFIK) => Some(keys::TRAEFIK_NODE),
        (keys::TARGET_KIND_INGRESS, keys::INGRESS_AUTHELIA_COMPONENT) => Some(keys::AUTHELIA_NODE),
        (keys::TARGET_KIND_INGRESS, keys::INGRESS_CADDY_COMPONENT) => Some(keys::CADDY_NODE),
        _ => None,
    }
}
