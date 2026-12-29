//! Dispatch of the instance repository's deploy workflows over HTTP.
//!
//! Applies run inside the git host's workflow runners, which keep the fleet
//! SSH keys and the Otti write token. The service holds only a dispatch
//! token and polls the run it started.

use crate::constant as keys;
use crate::error::WorkflowError;
use crate::otti_client::{HttpRequest, HttpRequester, quote_path_segment, redact_token};
use crate::render_emitters::build_templated_text;
use crate::teardown::DataDisposition;
use crate::topology::TargetSelection;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::time::Duration;

/// Inputs of one dispatched deploy workflow run.
#[derive(Debug, Clone)]
pub struct WorkflowInputs {
    /// Target selection the run deploys.
    pub selection: TargetSelection,
    /// Whether the run only reports what it would change.
    pub dry_run: bool,
    /// Actor the run records for its Otti change.
    pub actor: String,
    /// Base reference the run diffs or plans against.
    pub base_reference: String,
    /// Explicit data disposition of teardown targets in the plan.
    pub data_disposition: Option<DataDisposition>,
    /// Plan the dispatch executes, binding inputs to the approved plan.
    pub plan_id: String,
    /// Workload project names the run teardowns before applying.
    pub removals: Vec<String>,
}

/// One dispatched workflow run on the git host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRun {
    /// Git-host run identifier, used to poll the run.
    pub id: String,
}

/// Lifecycle state of one dispatched workflow run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowRunStatus {
    /// Accepted by the git host, not started yet.
    Queued,
    /// Executing on a runner.
    Running,
    /// Finished successfully.
    Succeeded,
    /// Finished with a failure.
    Failed,
    /// Cancelled before finishing.
    Cancelled,
}

/// Dispatches deploy workflows and polls their runs on the git host.
pub trait WorkflowDispatcher {
    /// Dispatches one workflow at one reference with the run inputs.
    fn dispatch(
        &self,
        _workflow: &str,
        _reference: &str,
        _inputs: &WorkflowInputs,
    ) -> Result<WorkflowRun, WorkflowError>;

    /// Returns the current lifecycle state of one dispatched run.
    fn get_run_status(&self, _run: &WorkflowRun) -> Result<WorkflowRunStatus, WorkflowError>;
}

/// Workflow dispatcher speaking the Gitea actions HTTP API.
pub struct HttpWorkflowDispatcher {
    /// Git host API base url, without a trailing slash.
    pub base_url: String,
    /// `owner/repository` the workflows run in.
    pub repository: String,
    /// Bearer token with workflow-dispatch permission.
    pub token: String,
    /// Requester sending the dispatch and polling requests.
    pub requester: Box<dyn HttpRequester + Send + Sync>,
}

/// The runs list document of one workflow.
#[derive(Deserialize)]
struct WorkflowRunsDocument {
    /// Runs of the workflow, newest first.
    workflow_runs: Vec<WorkflowRunDocument>,
}

/// One run entry of the runs list document.
#[derive(Deserialize)]
struct WorkflowRunDocument {
    /// Run identifier.
    id: u64,
}

/// One workflow run document.
#[derive(Deserialize)]
struct WorkflowRunStatusDocument {
    /// Lifecycle status word of the run.
    status: String,
    /// Conclusion word of a completed run; empty until then.
    #[serde(default)]
    conclusion: String,
}

impl HttpWorkflowDispatcher {
    /// Builds one HTTP workflow dispatcher, trimming trailing slashes
    /// from the API base url.
    pub fn new(
        base_url: String,
        repository: String,
        token: String,
        requester: Box<dyn HttpRequester + Send + Sync>,
    ) -> Self {
        HttpWorkflowDispatcher {
            base_url: base_url.trim_end_matches(keys::PATH_SEPARATOR).to_string(),
            repository,
            token,
            requester,
        }
    }

    /// Splits the configured `owner/repository` of this dispatcher.
    fn get_owner_and_name(&self) -> Result<(String, String), WorkflowError> {
        let segments: Vec<&str> = self.repository.split(keys::PATH_SEPARATOR).collect();
        match segments.as_slice() {
            [owner, name] if !owner.is_empty() && !name.is_empty() => {
                Ok((owner.to_string(), name.to_string()))
            }
            _ => Err(build_workflow_error(
                keys::WORKFLOW_INVALID_REPOSITORY_MESSAGE,
                &[(keys::REPOSITORY_PLACEHOLDER, &self.repository)],
            )),
        }
    }

    /// Builds the url of one workflow endpoint below the API base url.
    fn build_workflow_url(&self, owner: &str, name: &str, workflow: &str, suffix: &str) -> String {
        format!(
            "{}{}{}{}{}{}{}{}",
            self.base_url,
            keys::WORKFLOW_API_REPOSITORIES_PREFIX,
            quote_path_segment(owner),
            keys::PATH_SEPARATOR,
            quote_path_segment(name),
            keys::WORKFLOW_API_WORKFLOWS_PATH,
            quote_path_segment(workflow),
            suffix
        )
    }

    /// Builds the url of one workflow run.
    fn build_run_url(&self, owner: &str, name: &str, run_id: &str) -> String {
        format!(
            "{}{}{}{}{}{}{}",
            self.base_url,
            keys::WORKFLOW_API_REPOSITORIES_PREFIX,
            quote_path_segment(owner),
            keys::PATH_SEPARATOR,
            quote_path_segment(name),
            keys::WORKFLOW_API_RUN_PREFIX,
            quote_path_segment(run_id)
        )
    }

    /// Lists the run ids of one workflow, in document order.
    fn list_run_ids(&self, url: &str) -> Result<Vec<u64>, WorkflowError> {
        let response = self.send_get(url, keys::WORKFLOW_RUNS_LIST_FAILED_MESSAGE)?;
        match response.status {
            keys::HTTP_OK_STATUS => parse_run_ids(url, &response.body),
            _ => Err(build_workflow_status_error(url, response.status)),
        }
    }

    /// Lists runs after dispatch until a new run id appears or attempts run out.
    ///
    /// The git host can list the dispatched run with a delay after the
    /// dispatch request succeeds, so one immediate list race would report
    /// a created run as missing.
    fn find_new_run_ids(
        &self,
        runs_url: &str,
        before_maximum: u64,
    ) -> Result<Vec<u64>, WorkflowError> {
        let mut attempt = 0;
        loop {
            let new_run_ids: Vec<u64> = self
                .list_run_ids(runs_url)?
                .into_iter()
                .filter(|run_id| *run_id > before_maximum)
                .collect();
            attempt += 1;
            match new_run_ids.is_empty() && attempt < keys::WORKFLOW_RUN_DISCOVERY_ATTEMPTS {
                true => std::thread::sleep(Duration::from_millis(
                    keys::WORKFLOW_RUN_DISCOVERY_DELAY_MILLIS,
                )),
                false => return Ok(new_run_ids),
            }
        }
    }

    /// Builds one request with this dispatcher's token and timeout.
    fn build_request(&self, method: &str, url: &str, body: Vec<u8>) -> HttpRequest {
        HttpRequest {
            method: method.to_string(),
            url: url.to_string(),
            token: self.token.clone(),
            body,
            timeout_seconds: keys::DEFAULT_TIMEOUT_SECONDS,
            headers: Vec::new(),
        }
    }

    /// Sends one GET request through the configured requester.
    fn send_get(
        &self,
        url: &str,
        failure_template: &str,
    ) -> Result<crate::otti_client::HttpResponse, WorkflowError> {
        let request = self.build_request(keys::HTTP_METHOD_GET, url, Vec::new());
        self.requester.send(&request).map_err(|detail| {
            let redacted = redact_token(&detail, &self.token);
            build_workflow_error(
                failure_template,
                &[
                    (keys::PATH_PLACEHOLDER, url),
                    (keys::DETAIL_PLACEHOLDER, &redacted),
                ],
            )
        })
    }
}

impl WorkflowDispatcher for HttpWorkflowDispatcher {
    /// Dispatches one workflow at one reference with the run inputs.
    ///
    /// The git host answers a dispatch with `204` and no run id, so the
    /// runs list is read before and after the dispatch. Exactly one new
    /// run id above the pre-dispatch maximum must appear: zero means the
    /// dispatch created no run, more than one is ambiguous under a
    /// concurrent dispatch and fails closed instead of risking polling
    /// another dispatch's run.
    fn dispatch(
        &self,
        workflow: &str,
        reference: &str,
        inputs: &WorkflowInputs,
    ) -> Result<WorkflowRun, WorkflowError> {
        let (owner, name) = self.get_owner_and_name()?;
        let runs_url = self.build_workflow_url(
            owner.as_str(),
            name.as_str(),
            workflow,
            keys::WORKFLOW_API_RUNS_SUFFIX,
        );
        let before_ids = self.list_run_ids(&runs_url)?;
        let before_maximum = before_ids.iter().max().copied().unwrap_or(0);
        let dispatch_url = self.build_workflow_url(
            owner.as_str(),
            name.as_str(),
            workflow,
            keys::WORKFLOW_API_DISPATCHES_SUFFIX,
        );
        self.send_dispatch(workflow, &dispatch_url, reference, inputs)?;
        let new_run_ids = self.find_new_run_ids(&runs_url, before_maximum)?;
        match new_run_ids.as_slice() {
            [run_id] => Ok(WorkflowRun {
                id: run_id.to_string(),
            }),
            [] => Err(build_workflow_error(
                keys::WORKFLOW_RUN_NOT_CREATED_MESSAGE,
                &[
                    (keys::WORKFLOW_PLACEHOLDER, workflow),
                    (keys::PATH_PLACEHOLDER, &runs_url),
                ],
            )),
            _ => Err(build_workflow_error(
                keys::WORKFLOW_RUN_AMBIGUOUS_MESSAGE,
                &[
                    (keys::WORKFLOW_PLACEHOLDER, workflow),
                    (keys::COUNT_PLACEHOLDER, &new_run_ids.len().to_string()),
                    (keys::PATH_PLACEHOLDER, &runs_url),
                ],
            )),
        }
    }

    /// Returns the current lifecycle state of one dispatched run.
    fn get_run_status(&self, run: &WorkflowRun) -> Result<WorkflowRunStatus, WorkflowError> {
        let (owner, name) = self.get_owner_and_name()?;
        let url = self.build_run_url(owner.as_str(), name.as_str(), &run.id);
        let response = self.send_get(&url, keys::WORKFLOW_RUN_STATUS_FAILED_MESSAGE)?;
        match response.status {
            keys::HTTP_OK_STATUS => parse_run_status(&url, &response.body),
            _ => Err(build_workflow_status_error(&url, response.status)),
        }
    }
}

impl HttpWorkflowDispatcher {
    /// Sends one workflow dispatch request.
    fn send_dispatch(
        &self,
        workflow: &str,
        url: &str,
        reference: &str,
        inputs: &WorkflowInputs,
    ) -> Result<(), WorkflowError> {
        let request = self.build_request(
            keys::HTTP_METHOD_POST,
            url,
            build_dispatch_body(reference, inputs),
        );
        let response = self.requester.send(&request).map_err(|detail| {
            let redacted = redact_token(&detail, &self.token);
            build_workflow_error(
                keys::WORKFLOW_DISPATCH_FAILED_MESSAGE,
                &[
                    (keys::WORKFLOW_PLACEHOLDER, workflow),
                    (keys::PATH_PLACEHOLDER, url),
                    (keys::DETAIL_PLACEHOLDER, &redacted),
                ],
            )
        })?;
        match response.status {
            keys::HTTP_NO_CONTENT_STATUS | keys::HTTP_OK_STATUS => Ok(()),
            _ => Err(build_workflow_error(
                keys::WORKFLOW_DISPATCH_STATUS_FAILED_MESSAGE,
                &[
                    (keys::WORKFLOW_PLACEHOLDER, workflow),
                    (keys::PATH_PLACEHOLDER, url),
                    (keys::STATUS_PLACEHOLDER, &response.status.to_string()),
                ],
            )),
        }
    }
}

/// Returns the workflow input spelling of one boolean selection facet.
fn build_boolean_workflow_input(value: bool) -> &'static str {
    match value {
        true => keys::JSON_TRUE_VALUE,
        false => keys::JSON_FALSE_VALUE,
    }
}

/// Builds the JSON body of one workflow dispatch request.
fn build_dispatch_body(reference: &str, inputs: &WorkflowInputs) -> Vec<u8> {
    let mut dispatch_inputs = Map::new();
    dispatch_inputs.insert(
        keys::OP_LOG_PLAN_ID_KEY.to_string(),
        Value::String(inputs.plan_id.clone()),
    );
    dispatch_inputs.insert(
        keys::ACTOR_KEY.to_string(),
        Value::String(inputs.actor.clone()),
    );
    dispatch_inputs.insert(
        keys::WORKFLOW_INPUT_BASE_REFERENCE_KEY.to_string(),
        Value::String(inputs.base_reference.clone()),
    );
    dispatch_inputs.insert(
        keys::WORKFLOW_INPUT_DRY_RUN_KEY.to_string(),
        Value::String(build_boolean_workflow_input(inputs.dry_run).to_string()),
    );
    match &inputs.data_disposition {
        Some(DataDisposition::Retain) => {
            dispatch_inputs.insert(
                keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY.to_string(),
                Value::String(keys::RETAIN_VALUE.to_string()),
            );
        }
        Some(DataDisposition::Purge) => {
            dispatch_inputs.insert(
                keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY.to_string(),
                Value::String(keys::PURGE_VALUE.to_string()),
            );
        }
        None => {}
    }
    dispatch_inputs.insert(
        keys::WORKFLOW_INPUT_PROJECTS_KEY.to_string(),
        Value::String(inputs.selection.projects.join(keys::VIA_SEPARATOR)),
    );
    dispatch_inputs.insert(
        keys::HOSTS_KEY.to_string(),
        Value::String(inputs.selection.hosts.join(keys::VIA_SEPARATOR)),
    );
    dispatch_inputs.insert(
        keys::SERVE_APPLY_EXCLUDE_PROJECTS_KEY.to_string(),
        Value::String(inputs.selection.exclude_projects.join(keys::VIA_SEPARATOR)),
    );
    dispatch_inputs.insert(
        keys::SCOPE_FLAG.to_string(),
        Value::String(inputs.selection.scope.clone().unwrap_or_default()),
    );
    dispatch_inputs.insert(
        keys::SERVE_APPLY_ALL_WORKLOADS_KEY.to_string(),
        Value::String(build_boolean_workflow_input(inputs.selection.all_workloads).to_string()),
    );
    dispatch_inputs.insert(
        keys::SERVE_APPLY_INCLUDE_MANUAL_KEY.to_string(),
        Value::String(build_boolean_workflow_input(inputs.selection.include_manual).to_string()),
    );
    dispatch_inputs.insert(
        keys::WORKFLOW_INPUT_INGRESS_KEY.to_string(),
        Value::String(inputs.selection.ingress.clone().unwrap_or_default()),
    );
    dispatch_inputs.insert(
        keys::SERVE_REMOVALS_KEY.to_string(),
        Value::String(inputs.removals.join(keys::VIA_SEPARATOR)),
    );
    let mut body = Map::new();
    body.insert(
        keys::WORKFLOW_DISPATCH_REF_KEY.to_string(),
        Value::String(reference.to_string()),
    );
    body.insert(
        keys::WORKFLOW_DISPATCH_INPUTS_KEY.to_string(),
        Value::Object(dispatch_inputs),
    );
    serde_json::to_vec(&Value::Object(body)).unwrap_or_default()
}

/// Parses one response document, naming the url and failure template.
fn parse_document<T>(url: &str, body: &[u8], failure_template: &str) -> Result<T, WorkflowError>
where
    T: serde::de::DeserializeOwned,
{
    serde_json::from_slice::<T>(body).map_err(|error| {
        build_workflow_error(
            failure_template,
            &[
                (keys::PATH_PLACEHOLDER, url),
                (keys::DETAIL_PLACEHOLDER, &error.to_string()),
            ],
        )
    })
}

/// Parses the runs list document into its run ids.
fn parse_run_ids(url: &str, body: &[u8]) -> Result<Vec<u64>, WorkflowError> {
    let document: WorkflowRunsDocument =
        parse_document(url, body, keys::WORKFLOW_RUNS_PARSE_FAILED_MESSAGE)?;
    Ok(document
        .workflow_runs
        .into_iter()
        .map(|run| run.id)
        .collect())
}

/// Parses one run document into its lifecycle state.
fn parse_run_status(url: &str, body: &[u8]) -> Result<WorkflowRunStatus, WorkflowError> {
    let document: WorkflowRunStatusDocument =
        parse_document(url, body, keys::WORKFLOW_RUN_PARSE_FAILED_MESSAGE)?;
    map_run_status(url, &document.status, &document.conclusion)
}

/// Maps the git host status and conclusion words to a run state.
fn map_run_status(
    url: &str,
    status: &str,
    conclusion: &str,
) -> Result<WorkflowRunStatus, WorkflowError> {
    match (status, conclusion) {
        (
            keys::WORKFLOW_RUN_STATUS_QUEUED
            | keys::WORKFLOW_RUN_STATUS_PENDING
            | keys::WORKFLOW_RUN_STATUS_REQUESTED
            | keys::WORKFLOW_RUN_STATUS_WAITING,
            "",
        ) => Ok(WorkflowRunStatus::Queued),
        (keys::WORKFLOW_RUN_STATUS_IN_PROGRESS, "") => Ok(WorkflowRunStatus::Running),
        (keys::WORKFLOW_RUN_STATUS_COMPLETED, keys::WORKFLOW_RUN_CONCLUSION_SUCCESS) => {
            Ok(WorkflowRunStatus::Succeeded)
        }
        (
            keys::WORKFLOW_RUN_STATUS_COMPLETED,
            keys::WORKFLOW_RUN_CONCLUSION_FAILURE | keys::WORKFLOW_RUN_CONCLUSION_SKIPPED,
        ) => Ok(WorkflowRunStatus::Failed),
        (keys::WORKFLOW_RUN_STATUS_COMPLETED, keys::WORKFLOW_RUN_CONCLUSION_CANCELLED) => {
            Ok(WorkflowRunStatus::Cancelled)
        }
        (keys::WORKFLOW_RUN_STATUS_COMPLETED, _) => Ok(WorkflowRunStatus::Failed),
        _ => Err(build_workflow_error(
            keys::WORKFLOW_RUN_UNKNOWN_STATUS_MESSAGE,
            &[
                (keys::STATUS_PLACEHOLDER, status),
                (keys::CONCLUSION_PLACEHOLDER, conclusion),
                (keys::PATH_PLACEHOLDER, url),
            ],
        )),
    }
}

/// Builds one workflow error from a message template.
fn build_workflow_error(template: &str, replacements: &[(&str, &str)]) -> WorkflowError {
    WorkflowError::new(build_templated_text(template, replacements))
}

/// Builds the error of a request answered with an error status.
fn build_workflow_status_error(url: &str, status: u16) -> WorkflowError {
    build_workflow_error(
        keys::WORKFLOW_REQUEST_STATUS_FAILED_MESSAGE,
        &[
            (keys::PATH_PLACEHOLDER, url),
            (keys::STATUS_PLACEHOLDER, &status.to_string()),
        ],
    )
}
