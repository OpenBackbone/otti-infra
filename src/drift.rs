//! Tiered drift detection between declared topology and the Otti graph.
//!
//! Tier 1 watches the Otti graph revision ETag conditionally; tier 2 sweeps
//! report-only; tier 3 (optional auto-reconcile) stays off by default.

use crate::constant as keys;
use crate::error::DriftError;
use crate::otti_client::{HttpRequest, HttpRequester, HttpResponse, redact_token};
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
    /// Live nodes of the changed graph, when the server sent a body.
    pub nodes: Vec<GraphNode>,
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
    /// Content hash of the graph inputs and states, when sent.
    #[serde(default)]
    revision: Option<String>,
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
    let url = build_graph_url(server_url);
    let response = send_graph_request(requester, &url, token, Vec::new())?;
    match response.status {
        keys::HTTP_OK_STATUS => parse_graph_nodes(&url, &response.body),
        _ => Err(build_graph_status_error(&url, response.status)),
    }
}

/// Sends one graph request, redacting the token from transport errors.
fn send_graph_request(
    requester: &dyn HttpRequester,
    url: &str,
    token: &str,
    headers: Vec<(String, String)>,
) -> Result<HttpResponse, DriftError> {
    let request = HttpRequest {
        method: keys::HTTP_METHOD_GET.to_string(),
        url: url.to_string(),
        token: token.to_string(),
        body: Vec::new(),
        timeout_seconds: keys::DEFAULT_TIMEOUT_SECONDS,
        headers,
    };
    requester.send(&request).map_err(|detail| {
        let redacted = redact_token(&detail, token);
        DriftError::new(build_templated_text(
            keys::DRIFT_GRAPH_FETCH_FAILED_MESSAGE,
            &[
                (keys::PATH_PLACEHOLDER, url),
                (keys::DETAIL_PLACEHOLDER, &redacted),
            ],
        ))
    })
}

/// Builds the graph endpoint url of one Otti server base url.
fn build_graph_url(server_url: &str) -> String {
    format!(
        "{}{}",
        server_url.trim_end_matches(keys::PATH_SEPARATOR),
        keys::OTTI_GRAPH_PATH
    )
}

/// Parses the graph document body into its node projection.
fn parse_graph_nodes(url: &str, body: &[u8]) -> Result<Vec<GraphNode>, DriftError> {
    let document = parse_graph_document(url, body)?;
    Ok(convert_to_graph_nodes(document.nodes))
}

/// Converts graph document nodes into live graph nodes.
fn convert_to_graph_nodes(nodes: Vec<GraphNodeDocument>) -> Vec<GraphNode> {
    nodes
        .into_iter()
        .map(|node| GraphNode {
            public_id: node.public_id,
            kind: node.kind,
            state: node.state,
        })
        .collect()
}

/// Parses one graph document body, naming the url on failure.
fn parse_graph_document(url: &str, body: &[u8]) -> Result<GraphDocument, DriftError> {
    match serde_json::from_slice::<GraphDocument>(body) {
        Ok(document) => Ok(document),
        Err(error) => Err(DriftError::new(build_templated_text(
            keys::DRIFT_GRAPH_PARSE_FAILED_MESSAGE,
            &[
                (keys::PATH_PLACEHOLDER, url),
                (keys::DETAIL_PLACEHOLDER, &error.to_string()),
            ],
        ))),
    }
}

/// Returns one response header value by case-insensitive name.
fn get_graph_response_header(headers: &[(String, String)], name: &str) -> Option<String> {
    for (header_name, value) in headers {
        if header_name.eq_ignore_ascii_case(name) {
            return Some(value.clone());
        }
    }
    None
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
///
/// Missing and stopped labels keep declared order; an alive node wins
/// over a stopped one for the same label. Orphaned labels are the live
/// labels no declared target accounts for, in sorted order.
pub fn build_drift_report(
    declared: &[String],
    alive: &BTreeSet<String>,
    stopped: &BTreeSet<String>,
) -> DriftReport {
    let declared_set: BTreeSet<&String> = declared.iter().collect();
    DriftReport {
        missing: declared
            .iter()
            .filter(|label| !alive.contains(*label) && !stopped.contains(*label))
            .cloned()
            .collect(),
        stopped: declared
            .iter()
            .filter(|label| stopped.contains(*label) && !alive.contains(*label))
            .cloned()
            .collect(),
        orphaned: alive
            .union(stopped)
            .filter(|label| !declared_set.contains(label))
            .cloned()
            .collect(),
    }
}

/// Watches the Otti graph revision conditionally with the read token.
///
/// A `304` response reports `changed: false` with the watched etag kept.
/// A `200` reports whether the reply etag (or revision, when no etag is
/// sent) differs from the watched one.
pub fn check_graph_watch(
    requester: &dyn HttpRequester,
    server_url: &str,
    token: &str,
    etag: Option<&str>,
) -> Result<DriftWatch, DriftError> {
    let url = build_graph_url(server_url);
    let headers = match etag {
        Some(watched) if !watched.is_empty() => {
            vec![(
                keys::HTTP_IF_NONE_MATCH_HEADER.to_string(),
                watched.to_string(),
            )]
        }
        _ => Vec::new(),
    };
    let response = send_graph_request(requester, &url, token, headers)?;
    match response.status {
        keys::HTTP_NOT_MODIFIED_STATUS => Ok(DriftWatch {
            changed: false,
            etag: etag.map(str::to_string),
            revision: None,
            nodes: Vec::new(),
        }),
        keys::HTTP_OK_STATUS => {
            let document = parse_graph_document(&url, &response.body)?;
            let revision = document.revision.clone();
            let nodes = convert_to_graph_nodes(document.nodes);
            let current_etag =
                get_graph_response_header(&response.headers, keys::HTTP_ETAG_HEADER_NAME)
                    .filter(|value| !value.is_empty())
                    .or_else(|| revision.clone());
            let changed = match etag {
                Some(watched) => current_etag.as_deref() != Some(watched),
                None => true,
            };
            Ok(DriftWatch {
                changed,
                etag: current_etag,
                revision,
                nodes,
            })
        }
        _ => Err(build_graph_status_error(&url, response.status)),
    }
}
