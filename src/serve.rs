//! HTTP service mode: declared-topology API and async apply dispatch.
//!
//! One binary serves both modes. The HTTP core is a pure request handler
//! over owned state, so tests drive it without sockets; `run_server` is the
//! thin `TcpListener` loop around it. Bearer tokens gate every route:
//! read scope for topology/validate/diff/status, write scope for apply,
//! teardown and drift sweeps.

use crate::config::Config;
use crate::error::ServeError;
use crate::git_sync::GitSync;
use crate::op_log::OpLog;
use crate::otti_client::HttpResponse;
use crate::teardown::DataDisposition;
use crate::topology::{Target, TargetSelection};
use crate::workflow::WorkflowDispatcher;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;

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
    /// Otti write token the service uses to own change records.
    pub otti_write_token: String,
    /// Deploy workflow name dispatched for applies, when configured.
    pub workflow: Option<String>,
    /// Whether drift sweeps may auto-reconcile; off by default.
    pub auto_reconcile: bool,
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
            .field("otti_write_token", &crate::constant::REDACTED_TOKEN_TEXT)
            .field("workflow", &self.workflow)
            .field("auto_reconcile", &self.auto_reconcile)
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
        let headers: Vec<(&String, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                let shown =
                    match name.eq_ignore_ascii_case(crate::constant::HTTP_AUTHORIZATION_HEADER) {
                        true => crate::constant::REDACTED_TOKEN_TEXT,
                        false => value.as_str(),
                    };
                (name, shown)
            })
            .collect();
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

/// State shared by every request of one service process.
pub struct ServeState {
    /// Settings of the process.
    pub arguments: ServeArguments,
    /// Declared config of the served reference.
    pub config: Config,
    /// Operation log recording every accepted operation.
    pub op_log: OpLog,
    /// Synchronizer of the instance repository.
    pub git_sync: GitSync,
    /// Workflow dispatcher for apply operations, when configured.
    pub dispatcher: Option<Box<dyn WorkflowDispatcher + Send>>,
    /// Labels of targets the op log records as applied.
    pub applied_labels: BTreeSet<String>,
}

/// Handles one request against the service state and returns the response.
///
/// Authentication is checked inside, before routing.
pub fn handle_request(_state: &ServeState, _request: &ServeHttpRequest) -> HttpResponse {
    todo!("serve request handling")
}

/// Runs the HTTP listener loop until the process is stopped.
pub fn run_server(_state: ServeState) -> Result<(), ServeError> {
    todo!("serve listener loop")
}

/// Builds the plan of one apply request against the applied labels.
///
/// Removed targets become teardown removals; the caller decides their
/// explicit data disposition before accepting the plan.
pub fn build_apply_plan(
    _config: &Config,
    _selection: &TargetSelection,
    _applied_labels: &BTreeSet<String>,
    _reference: &str,
    _data_disposition: Option<DataDisposition>,
) -> Result<ApplyPlan, ServeError> {
    todo!("apply plan")
}

/// Returns the digest binding one apply request to its exact plan.
pub fn build_plan_id(
    _targets: &[Target],
    _removals: &[String],
    _reference: &str,
    _data_disposition: Option<DataDisposition>,
) -> String {
    todo!("plan id")
}
