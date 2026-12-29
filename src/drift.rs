//! Tiered drift detection between declared topology and the Otti graph.
//!
//! Tier 1 watches the Otti graph revision ETag conditionally; tier 2 sweeps
//! report-only; tier 3 (optional auto-reconcile) stays off by default.

use crate::error::DriftError;
use crate::otti_client::HttpRequester;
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
