//! Dispatch of the instance repository's deploy workflows over HTTP.
//!
//! Applies run inside the git host's workflow runners, which keep the fleet
//! SSH keys and the Otti write token. The service holds only a dispatch
//! token and polls the run it started.

use crate::error::WorkflowError;
use crate::otti_client::HttpRequester;

/// Inputs of one dispatched deploy workflow run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowInputs {
    /// Target scope argument, such as `workloads` or `ingress`.
    pub scope: Option<String>,
    /// Workload project names the run deploys.
    pub projects: Vec<String>,
    /// Host ids or aliases limiting the run.
    pub hosts: Vec<String>,
    /// Whether the run only reports what it would change.
    pub dry_run: bool,
    /// Actor the run records for its Otti change.
    pub actor: String,
    /// Base reference the run diffs or plans against.
    pub base_reference: String,
    /// Explicit data disposition of teardown targets in the plan.
    pub data_disposition: Option<String>,
    /// Plan the dispatch executes, binding inputs to the approved plan.
    pub plan_id: String,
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

/// Workflow dispatcher speaking the git host's HTTP API through a requester.
pub struct HttpWorkflowDispatcher {
    /// Git host API base url, without a trailing slash.
    pub base_url: String,
    /// `owner/repository` the workflows run in.
    pub repository: String,
    /// Bearer token with workflow-dispatch permission.
    pub token: String,
    /// Requester sending the dispatch and polling requests.
    pub requester: Box<dyn HttpRequester>,
}

impl HttpWorkflowDispatcher {
    /// Builds one HTTP workflow dispatcher.
    pub fn new(
        _base_url: String,
        _repository: String,
        _token: String,
        _requester: Box<dyn HttpRequester>,
    ) -> Self {
        todo!("workflow dispatcher construction")
    }
}

impl WorkflowDispatcher for HttpWorkflowDispatcher {
    fn dispatch(
        &self,
        _workflow: &str,
        _reference: &str,
        _inputs: &WorkflowInputs,
    ) -> Result<WorkflowRun, WorkflowError> {
        todo!("workflow dispatch")
    }

    fn get_run_status(&self, _run: &WorkflowRun) -> Result<WorkflowRunStatus, WorkflowError> {
        todo!("workflow run status")
    }
}
