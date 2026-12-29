//! HTTP service mode: declared-topology API and async apply dispatch.
//!
//! One binary serves both modes. The HTTP core is a pure request handler
//! over owned state, so tests drive it without sockets; `run_server` and
//! the stoppable `start_serve_server` run the thin `TcpListener` loop
//! around it. Bearer tokens gate every route: read scope for
//! topology/validate/diff/status, write scope for apply.

use crate::apply::get_target_label;
use crate::config::{Config, load_config};
use crate::constant as keys;
use crate::diff::unified_file_diff;
use crate::drift::{
    DriftReport, GraphNode, build_drift_report, check_graph_watch, fetch_graph_nodes,
};
use crate::error::{GitSyncError, OpLogError, ServeError};
use crate::git_sync::GitSync;
use crate::http::{HttpResponse, UreqHttpRequester};
use crate::op_log::{OpLog, OpLogEntry, OpLogRecord, build_hex_digest};
use crate::process::SystemProcessRunner;
use crate::render_emitters::{RenderedOutputs, render_all};
use crate::teardown::DataDisposition;
use crate::text::build_templated_text;
use crate::text::get_strerror_text;
use crate::topology::{Target, TargetSelection, resolve_targets};
use crate::workflow::{WorkflowDispatcher, WorkflowInputs, WorkflowRun, WorkflowRunStatus};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Settings of one service process.
#[derive(Clone, Default)]
pub struct ServeArguments {
    /// Bind address of the HTTP listener (host and port).
    pub bind_address: String,
    /// Bearer token required for read-scope routes.
    pub read_token: String,
    /// Bearer token required for write-scope routes.
    pub write_token: String,
    /// Directory holding the op log and content-addressed artifacts.
    pub state_directory: PathBuf,
    /// Local checkout directory of the instance repository.
    pub repository_directory: PathBuf,
    /// Remote url of the instance repository.
    pub remote_url: String,
    /// Reference whose config the declared endpoints serve.
    pub reference: String,
    /// Otti server base url for graph reads and change records.
    pub otti_server: Option<String>,
    /// Otti read token for graph watches and status projections.
    pub otti_read_token: String,
    /// Deploy workflow name dispatched for applies, when configured.
    pub workflow: Option<String>,
    /// Seconds between background run polls; zero polls without waiting.
    pub poll_interval_seconds: u64,
    /// Seconds between background drift watch polls; zero disables the watch.
    pub drift_watch_interval_seconds: u64,
}

impl fmt::Debug for ServeArguments {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ServeArguments")
            .field("bind_address", &self.bind_address)
            .field("read_token", &crate::constant::REDACTED_TOKEN_TEXT)
            .field("write_token", &crate::constant::REDACTED_TOKEN_TEXT)
            .field("state_directory", &self.state_directory)
            .field("repository_directory", &self.repository_directory)
            .field("remote_url", &self.remote_url)
            .field("reference", &self.reference)
            .field("otti_server", &self.otti_server)
            .field("otti_read_token", &crate::constant::REDACTED_TOKEN_TEXT)
            .field("workflow", &self.workflow)
            .field("poll_interval_seconds", &self.poll_interval_seconds)
            .field(
                "drift_watch_interval_seconds",
                &self.drift_watch_interval_seconds,
            )
            .finish()
    }
}

/// One parsed incoming HTTP request of the service.
#[derive(Clone, PartialEq, Eq)]
pub struct ServeHttpRequest {
    /// HTTP method, such as `GET` or `POST`.
    pub method: String,
    /// Request path without the query string.
    pub path: String,
    /// Query parameters by name.
    pub query: BTreeMap<String, String>,
    /// Headers by lowercase name.
    pub headers: BTreeMap<String, String>,
    /// Raw request body bytes.
    pub body: Vec<u8>,
}

impl fmt::Debug for ServeHttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers = crate::http::get_debug_headers(
            self.headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str())),
        );
        formatter
            .debug_struct("ServeHttpRequest")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("query", &self.query)
            .field("headers", &headers)
            .field("body", &self.body)
            .finish()
    }
}

/// One plan-bound apply: resolved targets, pending removals, plan digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyPlan {
    /// Targets the plan deploys, in topology order.
    pub targets: Vec<Target>,
    /// Labels of applied targets the plan removes and must tear down.
    pub removals: Vec<String>,
    /// Reference whose config the plan was built from.
    pub reference: String,
    /// Explicit data disposition of the removals, when the plan carries any.
    pub data_disposition: Option<DataDisposition>,
    /// Digest binding the apply request to exactly this plan.
    pub plan_id: String,
}

/// Cached commit and declared config of the served reference.
struct ServedConfig {
    /// Commit id the config was loaded from.
    sha: String,
    /// Declared config loaded from that commit's checkout.
    config: Arc<Config>,
}

/// State shared by every request of one service process.
pub struct ServeState {
    /// Settings of the process.
    pub arguments: ServeArguments,
    /// Operation log recording every accepted operation.
    ///
    /// Shared behind an `Arc` so background polling threads append
    /// through the same serialized instance as the request handlers.
    pub op_log: Arc<OpLog>,
    /// Synchronizer of the instance repository, serialized across requests.
    git_sync: Mutex<GitSync>,
    /// Last verified served commit and config, shared across requests and
    /// the drift watch.
    served_config: Mutex<Option<ServedConfig>>,
    /// Workflow dispatcher for apply operations, when configured.
    ///
    /// Shared behind an `Arc` so background polling threads can own a
    /// clone while requests keep borrowing the state.
    pub dispatcher: Option<std::sync::Arc<dyn WorkflowDispatcher + Send + Sync>>,
    /// Labels of targets the op log records as applied.
    ///
    /// Shared behind a mutex so background polling threads can record
    /// a succeeded run while requests keep borrowing the state.
    pub applied_labels: Arc<Mutex<BTreeSet<String>>>,
    /// Whether one apply execution owns the apply lifecycle.
    ///
    /// The execute handler takes the slot before reading the applied
    /// snapshot and the poll thread holds it until the terminal record,
    /// so executions serialize instead of completing out of order.
    pub apply_in_progress: Arc<Mutex<bool>>,
}

/// Handles one request against the service state and returns the response.
///
/// Authentication is checked inside, before routing and per route
/// scope: write routes require the write token, every other route
/// accepts the read token or the write token. An unconfigured (empty)
/// token never matches, so a process without tokens fails closed.
pub fn handle_request(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
    match is_authorized(state, request) {
        true => route_request(state, request),
        false => build_error_response(
            keys::SERVE_HTTP_UNAUTHORIZED,
            keys::SERVE_UNAUTHORIZED_MESSAGE,
        ),
    }
}

/// Runs the HTTP listener loop until the process is stopped.
///
/// Each accepted connection is handled on its own thread and closed
/// after its request is answered, so a slow client cannot stall other
/// requests. A configured drift watch starts once the listener is bound.
pub fn run_server(state: ServeState) -> Result<(), ServeError> {
    let listener = bind_serve_listener(&state.arguments.bind_address)?;
    run_serve_loop(
        Arc::new(state),
        listener,
        Arc::new((Mutex::new(false), Condvar::new())),
    )
}

/// Binds the serve listener and spawns its loop on a background thread.
///
/// Binding happens before this returns, so the bound address is known
/// (and the port connectable) without reserving and rebinding a port.
/// The returned handle stops the loop and joins its thread.
pub fn start_serve_server(state: ServeState) -> Result<ServeServer, ServeError> {
    let listener = bind_serve_listener(&state.arguments.bind_address)?;
    let address = listener
        .local_addr()
        .map_err(|error| build_bind_error(&state.arguments.bind_address, &error))?;
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let thread_stop = Arc::clone(&stop);
    let handle = std::thread::spawn(move || run_serve_loop(Arc::new(state), listener, thread_stop));
    Ok(ServeServer {
        address,
        stop,
        handle: Some(handle),
    })
}

/// Running serve server whose listener loop runs on a background thread.
pub struct ServeServer {
    /// Address the listener is bound to, with the assigned port.
    address: SocketAddr,
    /// Signal asking the listener loop and the drift watch to stop.
    stop: Arc<(Mutex<bool>, Condvar)>,
    /// Thread running the listener loop, taken when it is joined.
    handle: Option<std::thread::JoinHandle<Result<(), ServeError>>>,
}

impl ServeServer {
    /// Returns the address the serve listener is bound to.
    pub fn get_address(&self) -> SocketAddr {
        self.address
    }

    /// Asks the listener loop to stop and joins its thread, returning
    /// the loop outcome.
    pub fn stop(mut self) -> Result<(), ServeError> {
        self.shutdown_serve_server()
    }

    /// Signals stop and joins the listener thread when it is still
    /// running. The loop polls the signal between accepts, so shutdown
    /// needs no wakeup connection.
    fn shutdown_serve_server(&mut self) -> Result<(), ServeError> {
        request_stop(&self.stop);
        match self.handle.take() {
            Some(handle) => match handle.join() {
                Ok(result) => result,
                Err(_panic) => Err(ServeError::new(keys::SERVE_THREAD_FAILED_MESSAGE)),
            },
            None => Ok(()),
        }
    }
}

impl Drop for ServeServer {
    /// Joins the listener thread so a dropped server never leaks it.
    fn drop(&mut self) {
        if self.handle.is_some() {
            let _joined = self.shutdown_serve_server();
        }
    }
}

/// Binds one serve listener at the given address.
fn bind_serve_listener(bind_address: &str) -> Result<TcpListener, ServeError> {
    TcpListener::bind(bind_address).map_err(|error| build_bind_error(bind_address, &error))
}

/// Builds the error reported when the serve listener cannot accept or
/// be configured for its loop.
fn build_accept_error(error: &std::io::Error) -> ServeError {
    ServeError::new(build_templated_text(
        keys::SERVE_ACCEPT_MESSAGE,
        &[(keys::ERROR_PLACEHOLDER, &get_strerror_text(error))],
    ))
}

/// Builds the error reported when the serve listener cannot bind.
fn build_bind_error(bind_address: &str, error: &std::io::Error) -> ServeError {
    ServeError::new(build_templated_text(
        keys::SERVE_BIND_MESSAGE,
        &[
            (keys::ADDRESS_PLACEHOLDER, bind_address),
            (keys::ERROR_PLACEHOLDER, &get_strerror_text(error)),
        ],
    ))
}

/// Runs the HTTP listener loop over one bound listener until it fails
/// or the stop signal is raised.
///
/// The listener is nonblocking and the stop signal is polled between
/// accepts, so a stop never depends on a wakeup connection succeeding;
/// accepted streams are put back in blocking mode for their handler.
fn run_serve_loop(
    state: Arc<ServeState>,
    listener: TcpListener,
    stop: Arc<(Mutex<bool>, Condvar)>,
) -> Result<(), ServeError> {
    listener
        .set_nonblocking(true)
        .map_err(|error| build_accept_error(&error))?;
    let mut watch_handle = start_drift_watch(&state, Arc::clone(&stop));
    loop {
        if is_stop_requested(&stop) {
            finish_drift_watch(&stop, watch_handle.take());
            return Ok(());
        }
        match listener.accept() {
            Ok((stream, _address)) => match stream.set_nonblocking(false) {
                Ok(_configured) => {
                    let connection_state = Arc::clone(&state);
                    std::thread::spawn(move || {
                        handle_connection(stream, &connection_state);
                    });
                }
                Err(error) => {
                    let failure = build_accept_error(&error);
                    finish_drift_watch(&stop, watch_handle.take());
                    return Err(failure);
                }
            },
            Err(error) => match is_retryable_accept_error(&error) {
                true => std::thread::sleep(std::time::Duration::from_millis(
                    keys::SERVE_ACCEPT_POLL_MILLIS,
                )),
                false => {
                    let failure = build_accept_error(&error);
                    finish_drift_watch(&stop, watch_handle.take());
                    return Err(failure);
                }
            },
        }
    }
}

/// Asks the drift watch to stop and joins its thread when it runs.
fn finish_drift_watch(
    stop: &Arc<(Mutex<bool>, Condvar)>,
    watch_handle: Option<std::thread::JoinHandle<()>>,
) {
    request_stop(stop);
    if let Some(handle) = watch_handle {
        let _joined = handle.join();
    }
}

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
fn start_drift_watch(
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
fn is_stop_requested(stop: &Arc<(Mutex<bool>, Condvar)>) -> bool {
    *stop.0.lock().expect("stop signal lock")
}

/// Asks background loops sharing the signal to stop and wakes their waits.
fn request_stop(stop: &Arc<(Mutex<bool>, Condvar)>) {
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

/// Returns whether one listener accept failure is worth retrying.
fn is_retryable_accept_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::WouldBlock
    )
}

/// Returns whether the request bearer token satisfies its route scope.
///
/// Write routes require the write token; every other route accepts the
/// read token or the write token, which is a superset of read scope.
fn is_authorized(state: &ServeState, request: &ServeHttpRequest) -> bool {
    let presented = get_bearer_token(request);
    match is_write_route(request) {
        true => token_matches(&presented, &state.arguments.write_token),
        false => {
            token_matches(&presented, &state.arguments.read_token)
                || token_matches(&presented, &state.arguments.write_token)
        }
    }
}

/// Returns whether one request targets a write-scope route.
fn is_write_route(request: &ServeHttpRequest) -> bool {
    request.path == keys::SERVE_APPLY_PATH && request.method == keys::HTTP_METHOD_POST
}

/// Returns whether one presented token matches one configured token.
fn token_matches(presented: &str, configured: &str) -> bool {
    if configured.is_empty() {
        return false;
    }
    presented == configured
}

/// Returns the bearer token of one request, empty when none is valid.
fn get_bearer_token(request: &ServeHttpRequest) -> String {
    for (name, value) in &request.headers {
        if name.eq_ignore_ascii_case(keys::HTTP_AUTHORIZATION_HEADER) {
            return match value.strip_prefix(keys::HTTP_BEARER_PREFIX) {
                Some(token) => token.trim().to_string(),
                None => String::new(),
            };
        }
    }
    String::new()
}

/// Routes one authenticated request to its endpoint.
fn route_request(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
    match request.path.as_str() {
        keys::SERVE_HEALTH_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_health_response(),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_TOPOLOGY_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_topology_response(state),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_VALIDATE_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_validate_response(state),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_STATUS_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_status_response(state),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_DRIFT_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_drift_response(state),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_DIFF_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_diff_response(state, request),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_APPLY_PATH => match request.method == keys::HTTP_METHOD_POST {
            true => build_apply_response(state, request),
            false => build_method_not_allowed_response(),
        },
        _ => build_error_response(keys::SERVE_HTTP_NOT_FOUND, keys::SERVE_NOT_FOUND_MESSAGE),
    }
}

/// Builds the health response: a fixed ok status.
fn build_health_response() -> HttpResponse {
    let mut body = Map::new();
    body.insert(
        keys::SERVE_STATUS_KEY.to_string(),
        Value::String(keys::SERVE_OK_VALUE.to_string()),
    );
    build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
}

/// Builds the state of one service process from its settings.
///
/// The instance repository is synchronized and the served reference
/// is resolved and checked out under the state directory, so startup
/// fails closed on an unreadable reference or config. Declared endpoints
/// reload the configured reference from the synchronized repository, so
/// the served config follows git while each request stays on one commit.
/// Applied labels are replayed from the op log, so a restart keeps
/// reporting what earlier apply runs completed.
pub fn build_serve_state(
    arguments: ServeArguments,
    dispatcher: Option<Arc<dyn WorkflowDispatcher + Send + Sync>>,
) -> Result<ServeState, ServeError> {
    let git_sync = GitSync::new(
        Box::new(SystemProcessRunner),
        arguments.repository_directory.clone(),
        arguments.remote_url.clone(),
    );
    let checkouts = arguments
        .state_directory
        .join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME);
    let sha = sync_served_reference(&git_sync, &arguments)?;
    let config = load_served_commit_config(&git_sync, &checkouts, &sha)?;
    let op_log = Arc::new(OpLog::new(
        arguments.state_directory.join(keys::OP_LOG_FILENAME),
    ));
    let applied_labels =
        collect_applied_labels(&op_log).map_err(|error| ServeError::new(error.0))?;
    Ok(ServeState {
        arguments,
        op_log,
        git_sync: Mutex::new(git_sync),
        served_config: Mutex::new(Some(ServedConfig { sha, config })),
        dispatcher,
        applied_labels: Arc::new(Mutex::new(applied_labels)),
        apply_in_progress: Arc::new(Mutex::new(false)),
    })
}

/// Synchronizes the instance repository and resolves the served reference.
fn sync_served_reference(
    git_sync: &GitSync,
    arguments: &ServeArguments,
) -> Result<String, ServeError> {
    git_sync
        .ensure_repository()
        .map_err(|error| ServeError::new(error.0))?;
    git_sync
        .resolve_reference(&arguments.reference)
        .map_err(|error| ServeError::new(error.0))
}

/// Prepares one commit checkout and loads its declared config.
fn prepare_checkout_config(
    git_sync: &GitSync,
    checkouts_directory: &Path,
    sha: &str,
) -> Result<(PathBuf, Arc<Config>), ServeError> {
    let checkout = checkouts_directory.join(sha);
    ensure_checkout_at(git_sync, &checkout, sha).map_err(|error| ServeError::new(error.0))?;
    let config_directory = get_checkout_config_directory(&checkout).map_err(ServeError::new)?;
    let config = load_config(&config_directory).map_err(|error| ServeError::new(error.0))?;
    Ok((checkout, Arc::new(config)))
}

/// Loads one commit config and prunes stale scratch checkouts.
fn load_served_commit_config(
    git_sync: &GitSync,
    checkouts_directory: &Path,
    sha: &str,
) -> Result<Arc<Config>, ServeError> {
    let (_checkout, config) = prepare_checkout_config(git_sync, checkouts_directory, sha)?;
    let keep_names = [sha.to_string()];
    git_sync
        .prune_checkouts(checkouts_directory, &keep_names)
        .map_err(|error| ServeError::new(error.0))?;
    Ok(config)
}

/// Ensures one checkout directory sits cleanly at the given commit.
fn ensure_checkout_at(git_sync: &GitSync, checkout: &Path, sha: &str) -> Result<(), GitSyncError> {
    match git_sync.is_checkout_at(checkout, sha) {
        true => Ok(()),
        false => git_sync
            .checkout_reference(sha, checkout)
            .map(|_checked_out_sha| ()),
    }
}

/// Loads the served reference config from the synchronized repository.
///
/// The repository is fetched and the reference resolved on every call so
/// declared endpoints follow git; the loaded config is cached by commit
/// id. Git operations are serialized by the state lock, and stale
/// scratch checkouts are pruned to the current commit.
fn load_served_config(state: &ServeState) -> Result<Arc<Config>, ServeError> {
    let git_sync = state
        .git_sync
        .lock()
        .expect(keys::SERVE_GIT_SYNC_LOCK_MESSAGE);
    let sha = sync_served_reference(&git_sync, &state.arguments)?;
    let mut cached = state
        .served_config
        .lock()
        .expect(keys::SERVE_SERVED_CONFIG_LOCK_MESSAGE);
    if let Some(served) = cached.as_ref()
        && served.sha == sha
    {
        return Ok(Arc::clone(&served.config));
    }
    let checkouts = get_checkouts_directory(state);
    let config = load_served_commit_config(&git_sync, &checkouts, &sha)?;
    *cached = Some(ServedConfig {
        sha,
        config: Arc::clone(&config),
    });
    Ok(config)
}

/// Returns the checkout root of one service state.
fn get_checkouts_directory(state: &ServeState) -> PathBuf {
    state
        .arguments
        .state_directory
        .join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME)
}

/// Returns the checkout names to keep during a prune.
///
/// The currently cached served commit is always kept alongside any
/// commit the caller is actively processing.
fn get_checkout_keep_list(state: &ServeState, extra: &[String]) -> Vec<String> {
    let mut keep = extra.to_vec();
    if let Some(sha) = get_served_sha(state) {
        keep.push(sha);
    }
    keep
}

/// Returns the commit id of the cached served config, when loaded.
fn get_served_sha(state: &ServeState) -> Option<String> {
    state
        .served_config
        .lock()
        .expect(keys::SERVE_SERVED_CONFIG_LOCK_MESSAGE)
        .as_ref()
        .map(|served| served.sha.clone())
}

/// Builds the declared targets of the current served reference config.
fn build_declared_targets(state: &ServeState) -> Result<Vec<Target>, String> {
    let config = load_served_config(state).map_err(|error| error.0)?;
    resolve_targets(&config, &build_declared_selection()).map_err(|error| error.0)
}

/// Replays the applied label set from the op log.
///
/// Only succeeded apply records move the set: their target labels are
/// added and their removal labels dropped, in log order. Every other
/// record (accepted, failed, drift detections) leaves it untouched.
pub fn collect_applied_labels(op_log: &OpLog) -> Result<BTreeSet<String>, OpLogError> {
    let mut applied = BTreeSet::new();
    for entry in op_log.read_entries()? {
        let record = &entry.record;
        if record.operation == keys::APPLY_COMMAND && record.result == keys::SERVE_RESULT_SUCCEEDED
        {
            apply_record_labels(&mut applied, &record.detail);
        }
    }
    Ok(applied)
}

/// Applies the target and removal labels of one succeeded record.
fn apply_record_labels(applied: &mut BTreeSet<String>, detail: &Value) {
    for label in get_detail_labels(detail, keys::TARGETS_KEY) {
        applied.insert(label);
    }
    for label in get_detail_labels(detail, keys::SERVE_REMOVALS_KEY) {
        applied.remove(&label);
    }
}

/// Returns the string labels one detail object carries under one key.
fn get_detail_labels(detail: &Value, key: &str) -> Vec<String> {
    match detail.get(key).and_then(Value::as_array) {
        Some(values) => values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        None => Vec::new(),
    }
}

/// Returns a snapshot of the applied labels recorded so far.
fn get_applied_snapshot(state: &ServeState) -> BTreeSet<String> {
    state
        .applied_labels
        .lock()
        .expect("applied labels lock")
        .clone()
}

/// One parsed apply request body.
struct ApplyRequest {
    /// Target selection the plan resolves.
    selection: TargetSelection,
    /// Presented plan digest, when the request executes a previewed plan.
    plan_id: Option<String>,
    /// Explicit data disposition of the plan removals, when supplied.
    data_disposition: Option<DataDisposition>,
}

/// Owned state of one background apply-run poll.
struct ApplyRunPoll {
    /// Dispatcher polling the run lifecycle.
    dispatcher: Arc<dyn WorkflowDispatcher + Send + Sync>,
    /// Operation log receiving the run outcome.
    op_log: Arc<OpLog>,
    /// Applied labels updated when the run succeeds.
    applied_labels: Arc<Mutex<BTreeSet<String>>>,
    /// Dispatched run being polled.
    run: WorkflowRun,
    /// Digest of the executed plan.
    plan_id: String,
    /// Reference the plan was built from.
    reference: String,
    /// Labels of the targets the plan applies.
    target_labels: Vec<String>,
    /// Labels of the targets the plan removes.
    removals: Vec<String>,
    /// Seconds between polls; zero polls without waiting.
    poll_interval_seconds: u64,
    /// Execution slot held until the terminal outcome is recorded.
    _apply_permit: ApplyPermit,
}

/// Ownership token of the apply execution slot.
///
/// Dropping the permit frees the slot for the next execution; the
/// background poll owns it until the terminal outcome is recorded.
struct ApplyPermit {
    /// Shared slot flag released on drop.
    slot: Arc<Mutex<bool>>,
}

impl Drop for ApplyPermit {
    fn drop(&mut self) {
        let mut taken = self.slot.lock().expect("apply lock");
        *taken = false;
    }
}

/// Takes the apply execution slot, when no execution owns it.
fn take_apply_permit(state: &ServeState) -> Option<ApplyPermit> {
    let mut taken = state.apply_in_progress.lock().expect("apply lock");
    match *taken {
        true => None,
        false => {
            *taken = true;
            Some(ApplyPermit {
                slot: Arc::clone(&state.apply_in_progress),
            })
        }
    }
}

/// Reports one post-dispatch op log append failure on stderr.
///
/// The run already exists, so the failure cannot fail the request; it
/// is surfaced instead of silently dropped.
fn surface_op_log_record_failure(error: &OpLogError) {
    eprintln!(
        "{}",
        build_templated_text(
            keys::SERVE_OP_LOG_RECORD_FAILED_MESSAGE,
            &[(keys::ERROR_PLACEHOLDER, &error.0)],
        )
    );
}

/// Appends one apply record after dispatch, surfacing a failure.
fn append_apply_record_or_surface(op_log: &OpLog, record: &OpLogRecord) {
    match op_log.append(record) {
        Ok(_entry) => {}
        Err(error) => surface_op_log_record_failure(&error),
    }
}

/// Builds the response of a plan-bound apply request.
///
/// Without a presented `plan_id` the request previews the current plan.
/// An executed plan must present the preview digest, which binds the
/// dispatch to exactly the previewed targets, removals, reference and
/// disposition. Removals without an explicit data disposition are a
/// decision the caller must supply, never a guess.
fn build_apply_response(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
    let parsed = match parse_apply_request(&request.body) {
        Ok(parsed) => parsed,
        Err(response) => return response,
    };
    match &parsed.plan_id {
        None => build_apply_preview_response_for(state, &parsed),
        Some(_plan_id) => build_apply_execution_response(state, &parsed),
    }
}

/// Builds the current plan and its target labels for one parsed request.
fn build_current_apply_plan(
    state: &ServeState,
    parsed: &ApplyRequest,
) -> Result<(ApplyPlan, Vec<String>), HttpResponse> {
    let config = match load_served_config(state) {
        Ok(config) => config,
        Err(error) => {
            return Err(build_error_response(
                keys::HTTP_ERROR_STATUS_MINIMUM,
                &error.0,
            ));
        }
    };
    let applied = get_applied_snapshot(state);
    match build_apply_plan(
        &config,
        &parsed.selection,
        &applied,
        &state.arguments.reference,
        parsed.data_disposition,
    ) {
        Ok(plan) => {
            let target_labels: Vec<String> = plan.targets.iter().map(get_target_label).collect();
            Ok((plan, target_labels))
        }
        Err(error) => Err(build_error_response(
            keys::HTTP_ERROR_STATUS_MINIMUM,
            &error.0,
        )),
    }
}

/// Returns the decision response when removals lack a disposition.
fn get_apply_decision_response(plan: &ApplyPlan) -> Option<HttpResponse> {
    match plan.data_disposition.is_none() && !plan.removals.is_empty() {
        true => Some(build_decision_required_response(plan)),
        false => None,
    }
}

/// Builds the preview response of one parsed apply request.
fn build_apply_preview_response_for(state: &ServeState, parsed: &ApplyRequest) -> HttpResponse {
    let (plan, target_labels) = match build_current_apply_plan(state, parsed) {
        Ok(pair) => pair,
        Err(response) => return response,
    };
    match get_apply_decision_response(&plan) {
        Some(response) => response,
        None => build_apply_preview_response(&plan, &target_labels),
    }
}

/// Builds the execution response of one parsed apply request.
///
/// The execution slot is taken before the applied snapshot is read and
/// owned by the background poll until its terminal record, so concurrent
/// executions serialize instead of validating the same snapshot.
fn build_apply_execution_response(state: &ServeState, parsed: &ApplyRequest) -> HttpResponse {
    let permit = match take_apply_permit(state) {
        Some(permit) => permit,
        None => {
            return build_error_response(
                keys::HTTP_CONFLICT_STATUS,
                keys::SERVE_APPLY_IN_PROGRESS_MESSAGE,
            );
        }
    };
    let (plan, target_labels) = match build_current_apply_plan(state, parsed) {
        Ok(pair) => pair,
        Err(response) => return response,
    };
    if let Some(response) = get_apply_decision_response(&plan) {
        return response;
    }
    let presented_plan_id = parsed.plan_id.clone().unwrap_or_default();
    if presented_plan_id != plan.plan_id {
        return build_error_response(
            keys::HTTP_CONFLICT_STATUS,
            &build_templated_text(
                keys::SERVE_APPLY_PLAN_MISMATCH_MESSAGE,
                &[
                    (keys::EXPECTED_PLACEHOLDER, &plan.plan_id),
                    (keys::ACTUAL_PLACEHOLDER, &presented_plan_id),
                ],
            ),
        );
    }
    let dispatcher = match &state.dispatcher {
        Some(dispatcher) => Arc::clone(dispatcher),
        None => {
            return build_error_response(
                keys::HTTP_SERVICE_UNAVAILABLE_STATUS,
                keys::SERVE_APPLY_DISPATCHER_MISSING_MESSAGE,
            );
        }
    };
    let workflow = match &state.arguments.workflow {
        Some(workflow) => workflow.clone(),
        None => {
            return build_error_response(
                keys::HTTP_SERVICE_UNAVAILABLE_STATUS,
                keys::SERVE_APPLY_WORKFLOW_MISSING_MESSAGE,
            );
        }
    };
    let accepted = build_apply_op_log_record(
        &plan.plan_id,
        &plan.reference,
        &target_labels,
        &plan.removals,
        keys::SERVE_RESULT_ACCEPTED,
        None,
    );
    match state.op_log.append(&accepted) {
        Ok(_entry) => {}
        Err(error) => {
            return build_error_response(keys::SERVE_HTTP_INTERNAL_ERROR, &error.0);
        }
    }
    let inputs = WorkflowInputs {
        selection: parsed.selection.clone(),
        dry_run: false,
        actor: keys::OTTI_DEFAULT_ACTOR.to_string(),
        base_reference: plan.reference.clone(),
        data_disposition: plan.data_disposition,
        plan_id: plan.plan_id.clone(),
        removals: build_removal_project_names(&plan.removals),
    };
    match dispatcher.dispatch(&workflow, &plan.reference, &inputs) {
        Err(error) => {
            append_apply_record_or_surface(
                &state.op_log,
                &build_apply_op_log_record(
                    &plan.plan_id,
                    &plan.reference,
                    &target_labels,
                    &plan.removals,
                    keys::SERVE_RESULT_FAILED,
                    None,
                ),
            );
            build_error_response(keys::HTTP_BAD_GATEWAY_STATUS, &error.0)
        }
        Ok(run) => {
            append_apply_record_or_surface(
                &state.op_log,
                &build_apply_op_log_record(
                    &plan.plan_id,
                    &plan.reference,
                    &target_labels,
                    &plan.removals,
                    keys::SERVE_RESULT_DISPATCHED,
                    Some(&run.id),
                ),
            );
            let poll = ApplyRunPoll {
                dispatcher,
                op_log: Arc::clone(&state.op_log),
                applied_labels: Arc::clone(&state.applied_labels),
                run: run.clone(),
                plan_id: plan.plan_id.clone(),
                reference: plan.reference.clone(),
                target_labels: target_labels.clone(),
                removals: plan.removals.clone(),
                poll_interval_seconds: state.arguments.poll_interval_seconds,
                _apply_permit: permit,
            };
            std::thread::spawn(move || poll_apply_run(poll));
            build_apply_accepted_response(&plan, &target_labels, &run.id)
        }
    }
}

/// Parses one apply request body into its selection, plan and disposition.
fn parse_apply_request(body: &[u8]) -> Result<ApplyRequest, HttpResponse> {
    let document: Value = match serde_json::from_slice(body) {
        Ok(document) => document,
        Err(error) => return Err(build_apply_bad_request(&error.to_string())),
    };
    let fields = match document.as_object() {
        Some(fields) => fields,
        None => {
            return Err(build_apply_bad_request(
                keys::SERVE_APPLY_INVALID_BODY_SHAPE_DETAIL,
            ));
        }
    };
    Ok(ApplyRequest {
        selection: parse_apply_selection(fields.get(keys::SERVE_SELECTION_KEY))?,
        plan_id: parse_apply_plan_id(fields.get(keys::OP_LOG_PLAN_ID_KEY))?,
        data_disposition: parse_apply_disposition(
            fields.get(keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY),
        )?,
    })
}

/// Builds a bad-request response naming one apply body detail.
fn build_apply_bad_request(detail: &str) -> HttpResponse {
    build_error_response(
        keys::HTTP_ERROR_STATUS_MINIMUM,
        &build_templated_text(
            keys::SERVE_APPLY_INVALID_BODY_MESSAGE,
            &[(keys::DETAIL_PLACEHOLDER, detail)],
        ),
    )
}

/// Builds the bad-request response of a malformed apply selection.
fn build_apply_selection_error() -> HttpResponse {
    build_apply_bad_request(keys::SERVE_APPLY_INVALID_SELECTION_DETAIL)
}

/// Parses the selection object of an apply request, defaulting declared.
fn parse_apply_selection(field: Option<&Value>) -> Result<TargetSelection, HttpResponse> {
    let fields = match field {
        None | Some(Value::Null) => return Ok(build_declared_selection()),
        Some(Value::Object(fields)) => fields,
        Some(_other) => return Err(build_apply_selection_error()),
    };
    let mut selection = TargetSelection::default();
    for (name, value) in fields {
        match name.as_str() {
            keys::WORKFLOW_INPUT_PROJECTS_KEY => {
                selection.projects = parse_string_array_field(value)?;
            }
            keys::HOSTS_KEY => {
                selection.hosts = parse_string_array_field(value)?;
            }
            keys::SERVE_APPLY_EXCLUDE_PROJECTS_KEY => {
                selection.exclude_projects = parse_string_array_field(value)?;
            }
            keys::INGRESS_FLAG => {
                selection.ingress = parse_apply_optional_string_field(value)?;
            }
            keys::SCOPE_FLAG => {
                selection.scope = parse_apply_optional_string_field(value)?;
            }
            keys::SERVE_APPLY_ALL_WORKLOADS_KEY => {
                selection.all_workloads = parse_boolean_field(value)?;
            }
            keys::SERVE_APPLY_INCLUDE_MANUAL_KEY => {
                selection.include_manual = parse_boolean_field(value)?;
            }
            _other => return Err(build_apply_selection_error()),
        }
    }
    Ok(selection)
}

/// Parses one array-of-strings selection field.
fn parse_string_array_field(field: &Value) -> Result<Vec<String>, HttpResponse> {
    let items = match field.as_array() {
        Some(items) => items,
        None => return Err(build_apply_selection_error()),
    };
    let mut values = Vec::new();
    for item in items {
        match item.as_str() {
            Some(text) => values.push(text.to_string()),
            None => return Err(build_apply_selection_error()),
        }
    }
    Ok(values)
}

/// Parses one nullable string selection field.
fn parse_apply_optional_string_field(field: &Value) -> Result<Option<String>, HttpResponse> {
    match field {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text.clone())),
        _other => Err(build_apply_selection_error()),
    }
}

/// Parses one boolean selection field.
fn parse_boolean_field(field: &Value) -> Result<bool, HttpResponse> {
    match field.as_bool() {
        Some(value) => Ok(value),
        None => Err(build_apply_selection_error()),
    }
}

/// Parses the presented plan digest of an apply request.
fn parse_apply_plan_id(field: Option<&Value>) -> Result<Option<String>, HttpResponse> {
    match field {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_other) => Err(build_apply_bad_request(
            keys::SERVE_APPLY_INVALID_PLAN_ID_DETAIL,
        )),
    }
}

/// Parses the explicit data disposition of an apply request.
fn parse_apply_disposition(field: Option<&Value>) -> Result<Option<DataDisposition>, HttpResponse> {
    match field {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => match text.as_str() {
            keys::RETAIN_VALUE => Ok(Some(DataDisposition::Retain)),
            keys::PURGE_VALUE => Ok(Some(DataDisposition::Purge)),
            _other => Err(build_apply_bad_request(
                keys::SERVE_APPLY_INVALID_DISPOSITION_DETAIL,
            )),
        },
        Some(_other) => Err(build_apply_bad_request(
            keys::SERVE_APPLY_INVALID_DISPOSITION_DETAIL,
        )),
    }
}

/// Builds the JSON value of one optional data disposition.
fn build_disposition_value(data_disposition: Option<DataDisposition>) -> Value {
    match data_disposition {
        Some(DataDisposition::Retain) => Value::String(keys::RETAIN_VALUE.to_string()),
        Some(DataDisposition::Purge) => Value::String(keys::PURGE_VALUE.to_string()),
        None => Value::Null,
    }
}

/// Returns the workload project names of one plan's removal labels.
///
/// Removal labels are `kind:name` spellings and dispatched runs
/// teardown by project name, so the kind prefix is dropped here —
/// but only for workload labels: an ingress label dropped to its
/// bare name could teardown an unrelated workload of that name
/// (with `purge`, its data directory), and ingress removals have no
/// teardown path (the teardown command refuses ingress targets).
fn build_removal_project_names(removals: &[String]) -> Vec<String> {
    removals
        .iter()
        .filter_map(|label| get_removal_project_name(label))
        .collect()
}

/// Returns the project name one workload removal label names.
fn get_removal_project_name(label: &str) -> Option<String> {
    match label.split_once(keys::JSON_COMPACT_COLON_SEPARATOR) {
        Some((kind, name)) if kind == keys::TARGET_KIND_WORKLOAD => Some(name.to_string()),
        _ => None,
    }
}

/// Builds the shared body fields of an apply plan response.
fn build_apply_plan_body(plan: &ApplyPlan, target_labels: &[String]) -> Map<String, Value> {
    let mut body = Map::new();
    body.insert(
        keys::OP_LOG_PLAN_ID_KEY.to_string(),
        Value::String(plan.plan_id.clone()),
    );
    body.insert(
        keys::OP_LOG_REFERENCE_KEY.to_string(),
        Value::String(plan.reference.clone()),
    );
    body.insert(
        keys::TARGETS_KEY.to_string(),
        build_string_array(target_labels),
    );
    body.insert(
        keys::SERVE_REMOVALS_KEY.to_string(),
        build_string_array(&plan.removals),
    );
    body.insert(
        keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY.to_string(),
        build_disposition_value(plan.data_disposition),
    );
    body
}

/// Builds the preview response carrying the current plan digest.
fn build_apply_preview_response(plan: &ApplyPlan, target_labels: &[String]) -> HttpResponse {
    build_json_response(
        keys::HTTP_OK_STATUS,
        Value::Object(build_apply_plan_body(plan, target_labels)),
    )
}

/// Builds the accepted response carrying the dispatched run id.
fn build_apply_accepted_response(
    plan: &ApplyPlan,
    target_labels: &[String],
    run_id: &str,
) -> HttpResponse {
    let mut body = build_apply_plan_body(plan, target_labels);
    body.insert(
        keys::SERVE_RUN_ID_KEY.to_string(),
        Value::String(run_id.to_string()),
    );
    build_json_response(keys::HTTP_ACCEPTED_STATUS, Value::Object(body))
}

/// Builds the response refusing removals without a data disposition.
fn build_decision_required_response(plan: &ApplyPlan) -> HttpResponse {
    let mut body = Map::new();
    body.insert(
        keys::ERROR_KEY.to_string(),
        Value::String(keys::SERVE_DECISION_REQUIRED_CODE.to_string()),
    );
    body.insert(
        keys::SERVE_DECISION_KEY.to_string(),
        Value::String(keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY.to_string()),
    );
    body.insert(
        keys::OP_LOG_PLAN_ID_KEY.to_string(),
        Value::String(plan.plan_id.clone()),
    );
    body.insert(
        keys::SERVE_REMOVALS_KEY.to_string(),
        build_string_array(&plan.removals),
    );
    build_json_response(keys::HTTP_UNPROCESSABLE_ENTITY_STATUS, Value::Object(body))
}

/// Builds one op-log record of an apply lifecycle step.
///
/// Details carry only target and removal labels plus the run id: names
/// and identifiers, never request or error payloads.
fn build_apply_op_log_record(
    plan_id: &str,
    reference: &str,
    target_labels: &[String],
    removals: &[String],
    result: &str,
    run_id: Option<&str>,
) -> OpLogRecord {
    let mut detail = Map::new();
    detail.insert(
        keys::TARGETS_KEY.to_string(),
        build_string_array(target_labels),
    );
    detail.insert(
        keys::SERVE_REMOVALS_KEY.to_string(),
        build_string_array(removals),
    );
    if let Some(run_id) = run_id {
        detail.insert(
            keys::SERVE_RUN_ID_KEY.to_string(),
            Value::String(run_id.to_string()),
        );
    }
    OpLogRecord {
        timestamp: build_serve_timestamp_now(),
        actor: keys::OTTI_DEFAULT_ACTOR.to_string(),
        operation: keys::APPLY_COMMAND.to_string(),
        plan_id: Some(plan_id.to_string()),
        reference: Some(reference.to_string()),
        result: result.to_string(),
        detail: Value::Object(detail),
    }
}

/// Polls one dispatched run until it finishes or polling is exhausted.
///
/// A succeeded run appends its durable outcome record first and only
/// then records its targets as applied; every other outcome leaves the
/// applied set untouched. The execution permit is held until the
/// terminal record, so executions never complete out of order.
fn poll_apply_run(poll: ApplyRunPoll) {
    let mut attempt = 0;
    loop {
        match poll.dispatcher.get_run_status(&poll.run) {
            Ok(WorkflowRunStatus::Succeeded) => {
                match append_apply_poll_record(&poll, keys::SERVE_RESULT_SUCCEEDED) {
                    Ok(_entry) => record_applied_labels(&poll),
                    Err(error) => surface_op_log_record_failure(&error),
                }
                return;
            }
            Ok(WorkflowRunStatus::Failed | WorkflowRunStatus::Cancelled) => {
                append_apply_failed_poll_record(&poll);
                return;
            }
            Ok(WorkflowRunStatus::Queued | WorkflowRunStatus::Running) => {}
            Err(_error) => {}
        }
        attempt += 1;
        if attempt >= keys::SERVE_POLL_MAXIMUM_ATTEMPTS {
            append_apply_failed_poll_record(&poll);
            return;
        }
        if poll.poll_interval_seconds > 0 {
            std::thread::sleep(Duration::from_secs(poll.poll_interval_seconds));
        }
    }
}

/// Appends one poll outcome record, returning any append failure.
fn append_apply_poll_record(poll: &ApplyRunPoll, result: &str) -> Result<OpLogEntry, OpLogError> {
    poll.op_log.append(&build_apply_op_log_record(
        &poll.plan_id,
        &poll.reference,
        &poll.target_labels,
        &poll.removals,
        result,
        Some(&poll.run.id),
    ))
}

/// Appends the failed poll record, surfacing an append failure.
fn append_apply_failed_poll_record(poll: &ApplyRunPoll) {
    match append_apply_poll_record(poll, keys::SERVE_RESULT_FAILED) {
        Ok(_entry) => {}
        Err(error) => surface_op_log_record_failure(&error),
    }
}

/// Records one succeeded run in the shared applied label set.
fn record_applied_labels(poll: &ApplyRunPoll) {
    let mut applied = poll.applied_labels.lock().expect("applied labels lock");
    for label in &poll.target_labels {
        applied.insert(label.clone());
    }
    for label in &poll.removals {
        applied.remove(label);
    }
}

/// Returns the current UTC time as an RFC 3339 timestamp.
fn build_serve_timestamp_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    format_serve_timestamp(seconds)
}

/// Formats epoch seconds as an RFC 3339 UTC timestamp.
///
/// The calendar conversion is the civil-from-days algorithm over
/// 400-year eras, flattened to a year, month and day.
fn format_serve_timestamp(total_seconds: u64) -> String {
    let days = total_seconds / keys::SERVE_TIMESTAMP_SECONDS_PER_DAY;
    let day_seconds = total_seconds % keys::SERVE_TIMESTAMP_SECONDS_PER_DAY;
    let shifted = days + keys::SERVE_TIMESTAMP_EPOCH_SHIFT_DAYS;
    let era = shifted / keys::SERVE_TIMESTAMP_ERA_DAYS;
    let day_of_era = shifted - era * keys::SERVE_TIMESTAMP_ERA_DAYS;
    let year_of_era = (day_of_era - day_of_era / keys::SERVE_TIMESTAMP_QUADRENNIUM_DAYS
        + day_of_era / keys::SERVE_TIMESTAMP_CENTURY_DAYS
        - day_of_era / (keys::SERVE_TIMESTAMP_ERA_DAYS - 1))
        / keys::SERVE_TIMESTAMP_YEAR_DAYS;
    let year = year_of_era + era * keys::SERVE_TIMESTAMP_YEARS_PER_ERA;
    let day_of_year = day_of_era
        - (keys::SERVE_TIMESTAMP_YEAR_DAYS * year_of_era
            + year_of_era / keys::SERVE_TIMESTAMP_LEAP_CYCLE_YEARS
            - year_of_era / keys::SERVE_TIMESTAMP_CENTURY_YEARS);
    let month_prime = (keys::SERVE_TIMESTAMP_MONTH_BLOCK_MONTHS * day_of_year
        + keys::SERVE_TIMESTAMP_MONTH_BLOCK_OFFSET)
        / keys::SERVE_TIMESTAMP_MONTH_BLOCK_DAYS;
    let day = day_of_year
        - (keys::SERVE_TIMESTAMP_MONTH_BLOCK_DAYS * month_prime
            + keys::SERVE_TIMESTAMP_MONTH_BLOCK_OFFSET)
            / keys::SERVE_TIMESTAMP_MONTH_BLOCK_MONTHS
        + 1;
    let month = match month_prime {
        10 | 11 => month_prime - keys::SERVE_TIMESTAMP_MONTH_PRIME_YEAR_END_OFFSET,
        _month_prime => month_prime + keys::SERVE_TIMESTAMP_MONTH_PRIME_OFFSET,
    };
    let year = match month {
        1 | 2 => year + 1,
        _month => year,
    };
    format!(
        "{}{}{}{}{}{}{}{}{}{}{}{}",
        year,
        keys::SERVE_TIMESTAMP_DATE_SEPARATOR,
        pad_timestamp_field(month),
        keys::SERVE_TIMESTAMP_DATE_SEPARATOR,
        pad_timestamp_field(day),
        keys::SERVE_TIMESTAMP_DATE_TIME_SEPARATOR,
        pad_timestamp_field(day_seconds / keys::SERVE_TIMESTAMP_SECONDS_PER_HOUR),
        keys::SERVE_TIMESTAMP_TIME_SEPARATOR,
        pad_timestamp_field(
            (day_seconds % keys::SERVE_TIMESTAMP_SECONDS_PER_HOUR)
                / keys::SERVE_TIMESTAMP_SECONDS_PER_MINUTE
        ),
        keys::SERVE_TIMESTAMP_TIME_SEPARATOR,
        pad_timestamp_field(day_seconds % keys::SERVE_TIMESTAMP_SECONDS_PER_MINUTE),
        keys::SERVE_TIMESTAMP_UTC_SUFFIX
    )
}

/// Returns one timestamp field zero-padded to two digits.
fn pad_timestamp_field(value: u64) -> String {
    let text = value.to_string();
    match text.len() {
        1 => format!("{}{}", keys::JSON_ZERO_TEXT, text),
        _length => text,
    }
}

/// Resolves every declared target, or the error response naming the failure.
fn get_declared_targets(state: &ServeState) -> Result<Vec<Target>, HttpResponse> {
    build_declared_targets(state)
        .map_err(|message| build_error_response(keys::HTTP_ERROR_STATUS_MINIMUM, &message))
}

/// Builds the declared topology response from the served config.
fn build_topology_response(state: &ServeState) -> HttpResponse {
    match get_declared_targets(state) {
        Ok(targets) => {
            let listed: Vec<Value> = targets.iter().map(Target::convert_to_json).collect();
            let mut body = Map::new();
            body.insert(keys::TARGETS_KEY.to_string(), Value::Array(listed));
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
        }
        Err(response) => response,
    }
}

/// Builds the declared config validation response.
fn build_validate_response(state: &ServeState) -> HttpResponse {
    match build_declared_targets(state) {
        Ok(_targets) => {
            let mut body = Map::new();
            body.insert(keys::SERVE_VALID_KEY.to_string(), Value::Bool(true));
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
        }
        Err(message) => {
            let mut body = Map::new();
            body.insert(keys::SERVE_VALID_KEY.to_string(), Value::Bool(false));
            body.insert(keys::ERROR_KEY.to_string(), Value::String(message));
            build_json_response(keys::HTTP_ERROR_STATUS_MINIMUM, Value::Object(body))
        }
    }
}

/// Builds one JSON array of strings.
fn build_string_array(values: &[String]) -> Value {
    Value::Array(
        values
            .iter()
            .map(|value| Value::String(value.clone()))
            .collect(),
    )
}

/// Builds the declared-versus-live status response.
///
/// Declared-only operation keeps working with Otti down: an unset or
/// unreachable Otti server reports `otti_available` false with empty
/// alive and stopped lists instead of failing the request.
fn build_status_response(state: &ServeState) -> HttpResponse {
    match get_declared_targets(state) {
        Ok(targets) => {
            let declared: Vec<String> = targets.iter().map(get_target_label).collect();
            let applied_snapshot = get_applied_snapshot(state);
            let applied: Vec<String> = applied_snapshot.iter().cloned().collect();
            let pending: Vec<String> = declared
                .iter()
                .filter(|label| !applied_snapshot.contains(*label))
                .cloned()
                .collect();
            let declared_set: BTreeSet<&String> = declared.iter().collect();
            let orphaned: Vec<String> = applied
                .iter()
                .filter(|label| !declared_set.contains(label))
                .cloned()
                .collect();
            let (alive, stopped, otti_available) = get_live_labels(state, &targets);
            let mut body = Map::new();
            body.insert(
                keys::SERVE_DECLARED_KEY.to_string(),
                build_string_array(&declared),
            );
            body.insert(
                keys::SERVE_APPLIED_KEY.to_string(),
                build_string_array(&applied),
            );
            body.insert(
                keys::SERVE_PENDING_KEY.to_string(),
                build_string_array(&pending),
            );
            body.insert(
                keys::SERVE_ORPHANED_KEY.to_string(),
                build_string_array(&orphaned),
            );
            body.insert(
                keys::SERVE_ALIVE_KEY.to_string(),
                build_string_array(&alive),
            );
            body.insert(
                keys::SERVE_STOPPED_KEY.to_string(),
                build_string_array(&stopped),
            );
            body.insert(
                keys::SERVE_OTTI_AVAILABLE_KEY.to_string(),
                Value::Bool(otti_available),
            );
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
        }
        Err(response) => response,
    }
}

/// Builds the report-only drift sweep response (tier 2).
///
/// Declared-only operation keeps working with Otti down: an unset or
/// unreachable Otti server reports an empty report with
/// `otti_available` false instead of failing the request. Orphaned
/// live containers are reported under their public id.
fn build_drift_response(state: &ServeState) -> HttpResponse {
    match get_declared_targets(state) {
        Ok(targets) => {
            let declared: Vec<String> = targets.iter().map(get_target_label).collect();
            let (report, otti_available) = match get_live_label_sets_from_otti(state, &targets) {
                Some(live) => (build_drift_report_for_targets(&declared, &live), true),
                None => (DriftReport::default(), false),
            };
            let mut body = build_drift_detail(&report);
            body.insert(
                keys::SERVE_OTTI_AVAILABLE_KEY.to_string(),
                Value::Bool(otti_available),
            );
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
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
fn get_live_labels(state: &ServeState, targets: &[Target]) -> (Vec<String>, Vec<String>, bool) {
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

/// Builds the reference-versus-reference diff response.
fn build_diff_response(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
    let from_reference = match get_required_diff_reference(request, keys::SERVE_FROM_KEY) {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    let to_reference = match get_required_diff_reference(request, keys::SERVE_TO_KEY) {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    match build_diff_body(state, &from_reference, &to_reference) {
        Ok(body) => build_json_response(keys::HTTP_OK_STATUS, body),
        Err(message) => build_error_response(keys::HTTP_ERROR_STATUS_MINIMUM, &message),
    }
}

/// Returns one required diff reference parameter, percent-decoded.
fn get_required_diff_reference(
    request: &ServeHttpRequest,
    key: &str,
) -> Result<String, HttpResponse> {
    match request.query.get(key) {
        Some(value) if !value.is_empty() => Ok(percent_decode_query_value(value)),
        _ => Err(build_error_response(
            keys::HTTP_ERROR_STATUS_MINIMUM,
            keys::SERVE_DIFF_PARAMETERS_MESSAGE,
        )),
    }
}

/// Builds the diff document comparing the renders of two references.
fn build_diff_body(
    state: &ServeState,
    from_reference: &str,
    to_reference: &str,
) -> Result<Value, String> {
    let git_sync = state
        .git_sync
        .lock()
        .expect(keys::SERVE_GIT_SYNC_LOCK_MESSAGE);
    git_sync.ensure_repository().map_err(|error| error.0)?;
    let from_sha = git_sync
        .resolve_reference(from_reference)
        .map_err(|error| error.0)?;
    let to_sha = git_sync
        .resolve_reference(to_reference)
        .map_err(|error| error.0)?;
    let keep = get_checkout_keep_list(state, &[from_sha.clone(), to_sha.clone()]);
    let checkouts = get_checkouts_directory(state);
    git_sync
        .prune_checkouts(&checkouts, &keep)
        .map_err(|error| error.0)?;
    let from_outputs = render_reference(&git_sync, &checkouts, &from_sha)?;
    let to_outputs = render_reference(&git_sync, &checkouts, &to_sha)?;
    let mut paths = BTreeSet::new();
    paths.extend(from_outputs.keys().cloned());
    paths.extend(to_outputs.keys().cloned());
    let mut changed_files = Vec::new();
    let mut diff_text = String::new();
    for path in &paths {
        let old_output = from_outputs.get(path);
        let new_output = to_outputs.get(path);
        match old_output == new_output {
            true => {}
            false => {
                changed_files.push(path.clone());
                diff_text.push_str(&unified_file_diff(
                    path,
                    old_output.map(|text| text.as_bytes()),
                    new_output.map(|text| text.as_bytes()),
                ));
            }
        }
    }
    let mut body = Map::new();
    body.insert(keys::SERVE_FROM_KEY.to_string(), Value::String(from_sha));
    body.insert(keys::SERVE_TO_KEY.to_string(), Value::String(to_sha));
    body.insert(
        keys::SERVE_CHANGED_FILES_KEY.to_string(),
        build_string_array(&changed_files),
    );
    body.insert(keys::SERVE_DIFF_KEY.to_string(), Value::String(diff_text));
    Ok(Value::Object(body))
}

/// Renders the outputs of one resolved commit from its checkout.
fn render_reference(
    git_sync: &GitSync,
    checkouts_directory: &Path,
    sha: &str,
) -> Result<RenderedOutputs, String> {
    let (checkout, config) =
        prepare_checkout_config(git_sync, checkouts_directory, sha).map_err(|error| error.0)?;
    render_all(&config, &checkout).map_err(|error| error.to_string())
}

/// Returns the config directory inside one checkout.
fn get_checkout_config_directory(checkout: &Path) -> Result<PathBuf, String> {
    let nested = checkout.join(keys::SERVE_CONFIG_DIRECTORY_NAME);
    match nested.join(keys::INSTANCE_FILE).is_file() {
        true => Ok(nested),
        false => match checkout.join(keys::INSTANCE_FILE).is_file() {
            true => Ok(checkout.to_path_buf()),
            false => Err(build_templated_text(
                keys::SERVE_DIFF_NO_INSTANCE_MESSAGE,
                &[(keys::PATH_PLACEHOLDER, &checkout.display().to_string())],
            )),
        },
    }
}

/// Returns the selection covering every declared target.
fn build_declared_selection() -> TargetSelection {
    TargetSelection {
        all_workloads: true,
        include_manual: true,
        ingress: Some(keys::INGRESS_GROUP_ALL.to_string()),
        ..TargetSelection::default()
    }
}

/// Builds the response of a known route called with another method.
fn build_method_not_allowed_response() -> HttpResponse {
    build_error_response(
        keys::SERVE_HTTP_METHOD_NOT_ALLOWED,
        keys::SERVE_METHOD_NOT_ALLOWED_MESSAGE,
    )
}

/// Builds one JSON error response of the given status.
fn build_error_response(status: u16, message: &str) -> HttpResponse {
    let mut body = Map::new();
    body.insert(
        keys::ERROR_KEY.to_string(),
        Value::String(message.to_string()),
    );
    build_json_response(status, Value::Object(body))
}

/// Builds one JSON response with a JSON content type.
fn build_json_response(status: u16, value: Value) -> HttpResponse {
    let (status, body) = match serde_json::to_vec(&value) {
        Ok(bytes) => (status, bytes),
        Err(_error) => (keys::SERVE_HTTP_INTERNAL_ERROR, build_internal_error_body()),
    };
    HttpResponse {
        status,
        body,
        headers: vec![(
            keys::HTTP_CONTENT_TYPE_HEADER.to_string(),
            keys::OTTI_JSON_CONTENT_TYPE.to_string(),
        )],
    }
}

/// Builds the fixed body of a serve internal-error response.
fn build_internal_error_body() -> Vec<u8> {
    let mut body = Map::new();
    body.insert(
        keys::ERROR_KEY.to_string(),
        Value::String(keys::SERVE_INTERNAL_ERROR_MESSAGE.to_string()),
    );
    serde_json::to_vec(&Value::Object(body)).unwrap_or_default()
}

/// Handles one accepted connection: read one request, answer, close.
fn handle_connection(mut stream: TcpStream, state: &ServeState) {
    match read_serve_request(&mut stream) {
        Ok(Some(request)) => {
            let response = handle_request(state, &request);
            write_serve_response(&mut stream, &response);
            finish_connection(&mut stream);
        }
        Ok(None) => {}
        Err(()) => {
            let response = build_error_response(
                keys::HTTP_ERROR_STATUS_MINIMUM,
                keys::SERVE_BAD_REQUEST_MESSAGE,
            );
            write_serve_response(&mut stream, &response);
            finish_connection(&mut stream);
        }
    }
}

/// Closes one answered connection without resetting the response.
///
/// Half-closes the write side, then briefly drains any input the client
/// already sent (an oversized request head, for instance) so the close
/// does not discard the response with a reset.
fn finish_connection(stream: &mut TcpStream) {
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_millis(keys::SERVE_DRAIN_TIMEOUT_MILLIS);
    let mut chunk = [0u8; keys::SERVE_SOCKET_READ_CHUNK_BYTES];
    let mut drained = 0usize;
    while let Ok(()) = set_remaining_read_timeout(stream, deadline) {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                drained += read;
                if drained > keys::SERVE_MAX_REQUEST_HEADER_BYTES {
                    break;
                }
            }
            Err(_error) => break,
        }
    }
}

/// Reads and parses one HTTP request from a socket.
///
/// Returns none only when the peer closed without sending anything;
/// malformed or oversized requests are errors.
fn read_serve_request(stream: &mut TcpStream) -> Result<Option<ServeHttpRequest>, ()> {
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(keys::DEFAULT_TIMEOUT_SECONDS);
    set_remaining_read_timeout(stream, deadline)?;
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; keys::SERVE_SOCKET_READ_CHUNK_BYTES];
    let header_end = loop {
        match find_subslice(&buffer, keys::SERVE_HEADER_TERMINATOR) {
            Some(end) => {
                match end + keys::SERVE_HEADER_TERMINATOR.len()
                    > keys::SERVE_MAX_REQUEST_HEADER_BYTES
                {
                    true => return Err(()),
                    false => break end,
                }
            }
            None => match buffer.len() >= keys::SERVE_MAX_REQUEST_HEADER_BYTES {
                true => return Err(()),
                false => {
                    set_remaining_read_timeout(stream, deadline)?;
                    match stream.read(&mut chunk) {
                        Ok(0) => match buffer.is_empty() {
                            true => return Ok(None),
                            false => return Err(()),
                        },
                        Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                        Err(_error) => return Err(()),
                    }
                }
            },
        }
    };
    let head = match std::str::from_utf8(&buffer[..header_end]) {
        Ok(head) => head,
        Err(_error) => return Err(()),
    };
    let head = parse_request_head(head)?;
    let content_length = parse_content_length(&head.headers)?;
    if content_length > keys::SERVE_MAX_REQUEST_BODY_BYTES {
        return Err(());
    }
    let body_start = header_end + keys::SERVE_HEADER_TERMINATOR.len();
    let mut body = buffer[body_start..].to_vec();
    while body.len() < content_length {
        set_remaining_read_timeout(stream, deadline)?;
        match stream.read(&mut chunk) {
            Ok(0) => return Err(()),
            Ok(read) => body.extend_from_slice(&chunk[..read]),
            Err(_error) => return Err(()),
        }
    }
    body.truncate(content_length);
    Ok(Some(ServeHttpRequest {
        method: head.method,
        path: head.path,
        query: head.query,
        headers: head.headers,
        body,
    }))
}

/// Bounds the next socket read by the request deadline.
///
/// Fails when the deadline has passed or the timeout cannot be set, so a
/// client trickling bytes cannot hold the sequential server indefinitely.
fn set_remaining_read_timeout(
    stream: &mut TcpStream,
    deadline: std::time::Instant,
) -> Result<(), ()> {
    match deadline.checked_duration_since(std::time::Instant::now()) {
        Some(remaining) => match stream.set_read_timeout(Some(remaining)) {
            Ok(()) => Ok(()),
            Err(_error) => Err(()),
        },
        None => Err(()),
    }
}

/// The parsed request line and headers of one serve request.
struct RequestHead {
    /// HTTP method of the request.
    method: String,
    /// Request path without the query string.
    path: String,
    /// Query parameters by name.
    query: BTreeMap<String, String>,
    /// Headers by lowercase name.
    headers: BTreeMap<String, String>,
}

/// Parses the request line and headers of one request head.
fn parse_request_head(head: &str) -> Result<RequestHead, ()> {
    let mut lines = head.split(keys::SERVE_CRLF);
    let request_line = match lines.next() {
        Some(line) => line,
        None => return Err(()),
    };
    let mut parts = request_line.split_whitespace();
    let method = match parts.next() {
        Some(method) => method.to_string(),
        None => return Err(()),
    };
    let target = match parts.next() {
        Some(target) => target.to_string(),
        None => return Err(()),
    };
    let version = match parts.next() {
        Some(version) => version,
        None => return Err(()),
    };
    if version != keys::SERVE_HTTP_VERSION && version != keys::SERVE_HTTP_VERSION_10 {
        return Err(());
    }
    if parts.next().is_some() {
        return Err(());
    }
    let (path, query) = parse_request_target(&target);
    let mut headers = BTreeMap::new();
    for line in lines {
        match line.split_once(keys::JSON_COMPACT_COLON_SEPARATOR) {
            Some((name, value)) => {
                let name = name.trim().to_ascii_lowercase();
                if name == keys::SERVE_TRANSFER_ENCODING_HEADER_NAME {
                    return Err(());
                }
                let duplicate_rejected = name == keys::SERVE_CONTENT_LENGTH_HEADER_NAME
                    || name == keys::SERVE_AUTHORIZATION_HEADER_NAME;
                if duplicate_rejected && headers.contains_key(&name) {
                    return Err(());
                }
                headers.insert(name, value.trim().to_string());
            }
            None => return Err(()),
        }
    }
    Ok(RequestHead {
        method,
        path,
        query,
        headers,
    })
}

/// Percent-decodes one diff query parameter value.
///
/// Only `%XX` escapes decode; a `+` stays literal because git
/// references may contain plus signs, and an invalid escape stays
/// literal instead of failing the whole request.
fn percent_decode_query_value(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => match get_percent_escaped_byte(bytes, index) {
                Some((byte, consumed)) => {
                    decoded.push(byte);
                    index += consumed;
                }
                None => {
                    decoded.push(bytes[index]);
                    index += 1;
                }
            },
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Returns the byte and width of the percent escape starting at an index.
fn get_percent_escaped_byte(bytes: &[u8], index: usize) -> Option<(u8, usize)> {
    let high = get_hex_digit_value(*bytes.get(index + 1)?)?;
    let low = get_hex_digit_value(*bytes.get(index + 2)?)?;
    let byte = high * keys::JSON_HEX_BASE + low;
    Some((byte as u8, 3))
}

/// Returns the value of one hexadecimal digit byte.
fn get_hex_digit_value(byte: u8) -> Option<u32> {
    match byte {
        b'0'..=b'9' => Some(u32::from(byte - b'0')),
        b'a'..=b'f' => Some(u32::from(byte - b'a') + keys::JSON_HEX_LETTER_OFFSET),
        b'A'..=b'F' => Some(u32::from(byte - b'A') + keys::JSON_HEX_LETTER_OFFSET),
        _ => None,
    }
}

/// Splits one request target into its path and query parameters.
fn parse_request_target(target: &str) -> (String, BTreeMap<String, String>) {
    let (path, query_text) = match target.split_once(keys::SERVE_QUERY_SEPARATOR) {
        Some((path, query)) => (path.to_string(), query),
        None => (target.to_string(), ""),
    };
    let mut query = BTreeMap::new();
    for pair in query_text.split(keys::SERVE_QUERY_PARAMETER_SEPARATOR) {
        match pair.is_empty() {
            true => {}
            false => {
                let (name, value) = match pair.split_once(keys::SERVE_QUERY_ASSIGNMENT) {
                    Some((name, value)) => (name, value),
                    None => (pair, ""),
                };
                query.insert(name.to_string(), value.to_string());
            }
        }
    }
    (path, query)
}

/// Returns the content-length of parsed headers, zero when absent.
fn parse_content_length(headers: &BTreeMap<String, String>) -> Result<usize, ()> {
    match headers.get(keys::SERVE_CONTENT_LENGTH_HEADER_NAME) {
        Some(text) => match text.trim().parse::<usize>() {
            Ok(length) => Ok(length),
            Err(_error) => Err(()),
        },
        None => Ok(0),
    }
}

/// Returns the index one byte sequence first occurs inside another.
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    match needle.is_empty() || haystack.len() < needle.len() {
        true => None,
        false => haystack
            .windows(needle.len())
            .position(|window| window == needle),
    }
}

/// Writes one response to a socket and closes the write side.
fn write_serve_response(stream: &mut TcpStream, response: &HttpResponse) {
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(
        keys::DEFAULT_TIMEOUT_SECONDS,
    )));
    let mut text = String::new();
    text.push_str(&format!(
        "{}{}{}{}{}",
        keys::SERVE_HTTP_VERSION,
        keys::DIFF_LINE_PREFIX_SPACE,
        response.status,
        keys::DIFF_LINE_PREFIX_SPACE,
        get_reason_phrase(response.status)
    ));
    text.push_str(keys::SERVE_CRLF);
    for (name, value) in &response.headers {
        text.push_str(&format!("{}{}{}", name, keys::COLON_SPACE, value));
        text.push_str(keys::SERVE_CRLF);
    }
    text.push_str(&format!(
        "{}{}{}{}",
        keys::SERVE_CONTENT_LENGTH_HEADER,
        keys::COLON_SPACE,
        response.body.len(),
        keys::SERVE_CRLF
    ));
    text.push_str(&format!(
        "{}{}{}{}",
        keys::SERVE_CONNECTION_HEADER,
        keys::COLON_SPACE,
        keys::SERVE_CONNECTION_CLOSE_VALUE,
        keys::SERVE_CRLF
    ));
    text.push_str(keys::SERVE_CRLF);
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}

/// Returns the reason phrase of one HTTP status.
fn get_reason_phrase(status: u16) -> &'static str {
    match status {
        keys::HTTP_OK_STATUS => keys::SERVE_REASON_OK,
        keys::HTTP_ERROR_STATUS_MINIMUM => keys::SERVE_REASON_BAD_REQUEST,
        keys::SERVE_HTTP_UNAUTHORIZED => keys::SERVE_REASON_UNAUTHORIZED,
        keys::SERVE_HTTP_NOT_FOUND => keys::SERVE_REASON_NOT_FOUND,
        keys::SERVE_HTTP_METHOD_NOT_ALLOWED => keys::SERVE_REASON_METHOD_NOT_ALLOWED,
        keys::SERVE_HTTP_INTERNAL_ERROR => keys::SERVE_REASON_INTERNAL_ERROR,
        keys::HTTP_ACCEPTED_STATUS => keys::SERVE_REASON_ACCEPTED,
        keys::HTTP_CONFLICT_STATUS => keys::SERVE_REASON_CONFLICT,
        keys::HTTP_BAD_GATEWAY_STATUS => keys::SERVE_REASON_BAD_GATEWAY,
        keys::HTTP_SERVICE_UNAVAILABLE_STATUS => keys::SERVE_REASON_SERVICE_UNAVAILABLE,
        keys::HTTP_UNPROCESSABLE_ENTITY_STATUS => keys::SERVE_REASON_UNPROCESSABLE_ENTITY,
        _ => keys::SERVE_REASON_UNKNOWN,
    }
}

/// Returns the selection covering every workload a removal may spare.
///
/// Every non-scaffold configured workload counts, manual ones included:
/// `all_workloads` expands only pipeline workloads, so the declared
/// topology alone would classify an applied manual workload (even an
/// explicitly selected one) as a removal. Only a workload that left
/// the config entirely can become a removal.
fn build_removal_declared_selection(config: &Config) -> TargetSelection {
    TargetSelection {
        projects: config
            .workloads
            .iter()
            .filter(|(_name, workload)| {
                workload.get(keys::MODE_KEY).and_then(Value::as_str)
                    != Some(keys::WORKLOAD_MODE_SCAFFOLD)
            })
            .map(|(name, _workload)| name.clone())
            .collect(),
        include_manual: true,
        ingress: Some(keys::INGRESS_GROUP_ALL.to_string()),
        ..TargetSelection::default()
    }
}

/// Builds the plan of one apply request against the applied labels.
///
/// Removed targets become teardown removals: applied labels no remaining
/// configured target accounts for. The sparing set is every configured
/// workload plus the full ingress topology, not the requested
/// selection, so applying a subset never classifies the rest as
/// removals. The caller decides the removals' explicit data
/// disposition before accepting the plan.
pub fn build_apply_plan(
    config: &Config,
    selection: &TargetSelection,
    applied_labels: &BTreeSet<String>,
    reference: &str,
    data_disposition: Option<DataDisposition>,
) -> Result<ApplyPlan, ServeError> {
    let targets = resolve_targets(config, selection).map_err(|error| ServeError(error.0))?;
    let declared_targets = resolve_targets(config, &build_removal_declared_selection(config))
        .map_err(|error| ServeError(error.0))?;
    let declared: BTreeSet<String> = declared_targets.iter().map(get_target_label).collect();
    let removals: Vec<String> = applied_labels
        .iter()
        .filter(|label| !declared.contains(*label))
        .cloned()
        .collect();
    let plan_id = build_plan_id(&targets, &removals, reference, data_disposition);
    Ok(ApplyPlan {
        targets,
        removals,
        reference: reference.to_string(),
        data_disposition,
        plan_id,
    })
}

/// Returns the digest binding one apply request to its exact plan.
///
/// The digest covers the target labels in topology order, the removal
/// labels, the reference the plan was built from and the data
/// disposition, as one compact JSON document.
pub fn build_plan_id(
    targets: &[Target],
    removals: &[String],
    reference: &str,
    data_disposition: Option<DataDisposition>,
) -> String {
    let labels: Vec<String> = targets.iter().map(get_target_label).collect();
    let mut document = Map::new();
    document.insert(keys::TARGETS_KEY.to_string(), build_string_array(&labels));
    document.insert(
        keys::SERVE_REMOVALS_KEY.to_string(),
        build_string_array(removals),
    );
    document.insert(
        keys::OP_LOG_REFERENCE_KEY.to_string(),
        Value::String(reference.to_string()),
    );
    document.insert(
        keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY.to_string(),
        build_disposition_value(data_disposition),
    );
    let canonical = serde_json::to_vec(&Value::Object(document)).unwrap_or_default();
    build_hex_digest(&canonical)
}
