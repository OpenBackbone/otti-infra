//! Tiered drift detection between declared topology and the Otti graph.
//!
//! Tier 1 watches the Otti graph revision ETag conditionally; tier 2 sweeps
//! report-only; tier 3 (optional auto-reconcile) stays off by default.

use crate::constant as keys;
use crate::error::DriftError;
use crate::otti_client::{HttpRequest, HttpRequester};
use crate::render_emitters::build_templated_text;
use serde::Deserialize;
use std::collections::BTreeSet;

/// Outcome of one conditional Otti graph watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriftWatch {
    /// Whether the graph revision changed since the watched revision.
    pub changed: bool,
    /// Current graph revision ETag to watch next, when the server sent one.
    pub etag: Option<String>,
    /// Current graph revision, when the server sent one.
    pub revision: Option<String>,
}

/// Drift between declared target labels and the live Otti graph labels.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DriftReport {
    /// Declared labels with no live node at all.
    pub missing: Vec<String>,
    /// Declared labels whose live node reports stopped.
    pub stopped: Vec<String>,
    /// Live labels no declared target accounts for.
    pub orphaned: Vec<String>,
}

/// One live node of the Otti graph, as the status projection reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphNode {
    /// Human id of the node: `host`, `host/project/service` and similar.
    pub public_id: String,
    /// Reporter kind of the node, such as `container`.
    pub kind: String,
    /// Liveness state of the node, such as `alive` or `stopped`.
    pub state: String,
}

/// The Otti graph document, as far as the node projection parses it.
#[derive(Deserialize)]
struct GraphDocument {
    /// Every node of the computed map.
    nodes: Vec<GraphNodeDocument>,
}

/// One node of the Otti graph document.
#[derive(Deserialize)]
struct GraphNodeDocument {
    /// Human id of the node.
    public_id: String,
    /// Reporter kind of the node.
    kind: String,
    /// Liveness state of the node.
    state: String,
}

/// Fetches the live Otti graph nodes with the read token.
///
/// The response is parsed strictly: a body missing node fields fails
/// instead of projecting partial drift.
pub fn fetch_graph_nodes(
    requester: &dyn HttpRequester,
    server_url: &str,
    token: &str,
) -> Result<Vec<GraphNode>, DriftError> {
    let url = format!(
        "{}{}",
        server_url.trim_end_matches(keys::PATH_SEPARATOR),
        keys::OTTI_GRAPH_PATH
    );
    let request = HttpRequest {
        method: keys::HTTP_METHOD_GET.to_string(),
        url: url.clone(),
        token: token.to_string(),
        body: Vec::new(),
        timeout_seconds: keys::DEFAULT_TIMEOUT_SECONDS,
        headers: Vec::new(),
    };
    let response = requester.send(&request).map_err(|detail| {
        DriftError::new(build_templated_text(
            keys::DRIFT_GRAPH_FETCH_FAILED_MESSAGE,
            &[
                (keys::PATH_PLACEHOLDER, &url),
                (keys::DETAIL_PLACEHOLDER, &detail),
            ],
        ))
    })?;
    match response.status {
        keys::HTTP_OK_STATUS => parse_graph_nodes(&url, &response.body),
        _ => Err(build_graph_status_error(&url, response.status)),
    }
}

/// Parses the graph document body into its node projection.
fn parse_graph_nodes(url: &str, body: &[u8]) -> Result<Vec<GraphNode>, DriftError> {
    match serde_json::from_slice::<GraphDocument>(body) {
        Ok(document) => Ok(document
            .nodes
            .into_iter()
            .map(|node| GraphNode {
                public_id: node.public_id,
                kind: node.kind,
                state: node.state,
            })
            .collect()),
        Err(error) => Err(DriftError::new(build_templated_text(
            keys::DRIFT_GRAPH_PARSE_FAILED_MESSAGE,
            &[
                (keys::PATH_PLACEHOLDER, url),
                (keys::DETAIL_PLACEHOLDER, &error.to_string()),
            ],
        ))),
    }
}

/// Builds the error of a graph fetch answered with an error status.
fn build_graph_status_error(url: &str, status: u16) -> DriftError {
    let status_text = status.to_string();
    DriftError::new(build_templated_text(
        keys::DRIFT_GRAPH_STATUS_FAILED_MESSAGE,
        &[
            (keys::PATH_PLACEHOLDER, url),
            (keys::STATUS_PLACEHOLDER, &status_text),
        ],
    ))
}

/// Compares declared labels against alive and stopped live labels.
pub fn build_drift_report(
    _declared: &[String],
    _alive: &BTreeSet<String>,
    _stopped: &BTreeSet<String>,
) -> DriftReport {
    todo!("drift report")
}

/// Watches the Otti graph revision conditionally with the read token.
///
/// A `304` response reports `changed: false` with the watched etag kept.
pub fn check_graph_watch(
    _requester: &dyn HttpRequester,
    _server_url: &str,
    _token: &str,
    _etag: Option<&str>,
) -> Result<DriftWatch, DriftError> {
    todo!("graph watch")
}
