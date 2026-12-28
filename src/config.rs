//! Load, schema-validate and semantically validate the instance config.

use crate::error::ConfigError;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Validated instance configuration, normalized like the Python engine's.
pub struct Config {
    /// The normalized `instance.yaml` document.
    pub instance: serde_json::Value,
    /// Normalized host documents in file order.
    pub hosts: Vec<serde_json::Value>,
    /// Host documents by id.
    pub hosts_by_id: BTreeMap<String, serde_json::Value>,
    /// The normalized `routes.yaml` document, or `None` when absent.
    pub routes: Option<serde_json::Value>,
    /// Normalized probe documents.
    pub probes: Vec<serde_json::Value>,
    /// Normalized workload documents by project.
    pub workloads: BTreeMap<String, serde_json::Value>,
    /// Resolved blueprint overlay directories, in configured order.
    pub blueprint_directories: Vec<PathBuf>,
}

/// Loads and fully validates one config directory.
pub fn load_config(config_directory: &Path) -> Result<Config, ConfigError> {
    let _ = config_directory;
    todo!()
}
