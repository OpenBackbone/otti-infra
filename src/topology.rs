//! Deployment target resolution from a validated config.

use crate::config::Config;
use crate::error::ConfigError;

/// One deployable workload or ingress component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// `workload` or `ingress`.
    pub kind: String,
    /// Project or component name.
    pub name: String,
    /// Host id the target runs on.
    pub host_id: String,
    /// Host alias, when the host declares one.
    pub host_alias: Option<String>,
    /// Ingress group (`routing` or `edge`); `None` for workloads.
    pub group: Option<String>,
    /// Workload mode, or `pipeline` for ingress components.
    pub mode: String,
}

impl Target {
    /// Returns the remote bundle directory segment of this target.
    pub fn remote_directory(&self) -> String {
        todo!()
    }

    /// Returns the JSON description used by `--list-targets`.
    pub fn convert_to_json(&self) -> serde_json::Value {
        todo!()
    }
}

/// The selections that resolve into targets, mirroring `apply.py` flags.
#[derive(Debug, Default)]
pub struct TargetSelection {
    /// Explicit workload projects.
    pub projects: Vec<String>,
    /// Host ids or aliases limiting the targets.
    pub hosts: Vec<String>,
    /// Ingress group to deploy (`routing`, `edge` or `all`).
    pub ingress: Option<String>,
    /// Select every pipeline workload.
    pub all_workloads: bool,
    /// Workload projects removed from the selection.
    pub exclude_projects: Vec<String>,
    /// Limit to one scope (`workloads` or `ingress`).
    pub scope: Option<String>,
    /// Allow explicitly named `manual` workloads.
    pub include_manual: bool,
}

/// Resolves selections into ordered targets without touching any host.
pub fn resolve_targets(
    config: &Config,
    selection: &TargetSelection,
) -> Result<Vec<Target>, ConfigError> {
    let _ = (config, selection);
    todo!()
}

/// Returns the sorted names of workloads with mode `pipeline`.
pub fn get_pipeline_workload_names(config: &Config) -> Vec<String> {
    let _ = config;
    todo!()
}
