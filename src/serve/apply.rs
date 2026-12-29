//! Apply plan building, preview/execute endpoints, and background run polling.

use super::endpoints::{build_declared_selection, build_serve_timestamp_now, build_string_array};
use super::http::{build_error_response, build_json_response};
use super::{
    ApplyPlan, BTreeSet, Config, Map, OpLog, OpLogError, ServeError, ServeHttpRequest, ServeState,
    Target, Value, WorkflowDispatcher, keys, load_served_config,
};
use crate::apply::get_target_label;
use crate::http::HttpResponse;
use crate::op_log::{OpLogEntry, OpLogRecord, build_hex_digest};
use crate::teardown::DataDisposition;
use crate::text::build_templated_text;
use crate::topology::{TargetSelection, resolve_targets};
use crate::workflow::{WorkflowInputs, WorkflowRun, WorkflowRunStatus};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
pub(super) fn get_applied_snapshot(state: &ServeState) -> BTreeSet<String> {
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
pub(super) fn surface_op_log_record_failure(error: &OpLogError) {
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
pub(super) fn build_apply_response(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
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
    dispatch_apply_plan(
        state,
        parsed,
        permit,
        &plan,
        &target_labels,
        dispatcher,
        &workflow,
    )
}

/// Records an apply lifecycle step, surfacing op-log failures on stderr.
fn record_apply_step(
    op_log: &OpLog,
    plan: &ApplyPlan,
    target_labels: &[String],
    result: &str,
    run_id: Option<&str>,
) {
    append_apply_record_or_surface(
        op_log,
        &build_apply_op_log_record(
            &plan.plan_id,
            &plan.reference,
            target_labels,
            &plan.removals,
            result,
            run_id,
        ),
    );
}

/// Appends the accepted record, dispatches the apply workflow, and spawns polling.
fn dispatch_apply_plan(
    state: &ServeState,
    parsed: &ApplyRequest,
    permit: ApplyPermit,
    plan: &ApplyPlan,
    target_labels: &[String],
    dispatcher: Arc<dyn WorkflowDispatcher + Send + Sync>,
    workflow: &str,
) -> HttpResponse {
    let accepted = build_apply_op_log_record(
        &plan.plan_id,
        &plan.reference,
        target_labels,
        &plan.removals,
        keys::SERVE_RESULT_ACCEPTED,
        None,
    );
    if let Err(error) = state.op_log.append(&accepted) {
        return build_error_response(keys::SERVE_HTTP_INTERNAL_ERROR, &error.0);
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
    match dispatcher.dispatch(workflow, &plan.reference, &inputs) {
        Err(error) => {
            record_apply_step(
                &state.op_log,
                plan,
                target_labels,
                keys::SERVE_RESULT_FAILED,
                None,
            );
            build_error_response(keys::HTTP_BAD_GATEWAY_STATUS, &error.0)
        }
        Ok(run) => {
            record_apply_step(
                &state.op_log,
                plan,
                target_labels,
                keys::SERVE_RESULT_DISPATCHED,
                Some(&run.id),
            );
            let poll = ApplyRunPoll {
                dispatcher,
                op_log: Arc::clone(&state.op_log),
                applied_labels: Arc::clone(&state.applied_labels),
                run: run.clone(),
                plan_id: plan.plan_id.clone(),
                reference: plan.reference.clone(),
                target_labels: target_labels.to_vec(),
                removals: plan.removals.clone(),
                poll_interval_seconds: state.arguments.poll_interval_seconds,
                _apply_permit: permit,
            };
            std::thread::spawn(move || poll_apply_run(poll));
            build_apply_accepted_response(plan, target_labels, &run.id)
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

/// Inserts `plan_id` and `removals` into an apply response body.
fn insert_plan_id_and_removals(body: &mut Map<String, Value>, plan: &ApplyPlan) {
    body.insert(
        keys::OP_LOG_PLAN_ID_KEY.to_string(),
        Value::String(plan.plan_id.clone()),
    );
    body.insert(
        keys::SERVE_REMOVALS_KEY.to_string(),
        build_string_array(&plan.removals),
    );
}

/// Builds the shared body fields of an apply plan response.
fn build_apply_plan_body(plan: &ApplyPlan, target_labels: &[String]) -> Map<String, Value> {
    let mut body = Map::new();
    insert_plan_id_and_removals(&mut body, plan);
    body.insert(
        keys::OP_LOG_REFERENCE_KEY.to_string(),
        Value::String(plan.reference.clone()),
    );
    body.insert(
        keys::TARGETS_KEY.to_string(),
        build_string_array(target_labels),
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
    insert_plan_id_and_removals(&mut body, plan);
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
