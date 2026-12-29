//! Load, schema-validate and semantically validate the instance config.
//!
//! Ported from otti-platform `platform/render/render_schema.py` (Apache-2.0):
//! same normalized documents, same accept/reject behavior, same messages.

mod fields;
mod hosts;
mod probes;
mod references;
mod routes;
mod schema;
mod workloads;
mod yaml;

pub(crate) use fields::get_optional_string_field;
pub(crate) use probes::{
    get_route_documents, get_route_project, get_routes_by_name, local_probe_target,
};
pub(crate) use workloads::{get_project_name_pattern, image_is_registry_qualified};
pub(crate) use yaml::YamlValue;

use crate::constant as keys;
use crate::error::{ConfigError, fail};

use serde_json::{Map, Value};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use self::fields::get_optional_array_field;
use self::hosts::{get_instance_networks, parse_hosts, parse_instance};
use self::probes::parse_probes;
use self::references::{validate_host_references, validate_route_references};
use self::routes::parse_routes;
use self::workloads::load_workloads;

/// Validated instance configuration, normalized like the Python engine's.
pub struct Config {
    /// The normalized `instance.yaml` document.
    pub instance: Value,
    /// Normalized host documents in file order.
    pub hosts: Vec<Value>,
    /// Host documents by id.
    pub hosts_by_id: BTreeMap<String, Value>,
    /// The normalized `routes.yaml` document, or `None` when absent.
    pub routes: Option<Value>,
    /// Normalized probe documents.
    pub probes: Vec<Value>,
    /// Normalized workload documents by project.
    pub workloads: BTreeMap<String, Value>,
    /// Resolved blueprint overlay directories, in configured order.
    pub blueprint_directories: Vec<PathBuf>,
}

/// Resolves one configured blueprint overlay directory, or reports it.
fn get_blueprint_directory(
    config_directory: &Path,
    entry_text: &str,
) -> Result<PathBuf, ConfigError> {
    let directory = config_directory.join(entry_text);
    match directory.canonicalize() {
        Ok(canonical) if canonical.is_dir() => Ok(canonical),
        _ => Err(fail(format!(
            "{}: {}: `{entry_text}` is not a directory",
            config_directory.join(keys::INSTANCE_FILE).display(),
            keys::BLUEPRINT_DIRECTORIES_JSON_PATH
        ))),
    }
}

/// Resolves configured blueprint overlay directories relative to the config.
fn resolve_blueprint_directories(
    config_directory: &Path,
    instance: &Value,
) -> Result<Vec<PathBuf>, ConfigError> {
    let mut directories = Vec::new();
    let entries = instance
        .as_object()
        .map(|object| get_optional_array_field(object, keys::BLUEPRINT_DIRECTORIES_KEY).to_vec())
        .unwrap_or_default();
    for entry in entries {
        let entry_text = entry.as_str().unwrap_or_default().to_string();
        directories.push(get_blueprint_directory(config_directory, &entry_text)?);
    }
    Ok(directories)
}

/// Loads and fully validates one config directory.
pub fn load_config(config_directory: &Path) -> Result<Config, ConfigError> {
    if !config_directory.is_dir() {
        return Err(fail(format!(
            "{}: config directory not found",
            config_directory.display()
        )));
    }
    let instance = parse_instance(config_directory)?;
    let blueprint_directories = resolve_blueprint_directories(config_directory, &instance)?;
    let networks = get_instance_networks(&instance);
    let (hosts, hosts_by_id) = parse_hosts(config_directory, &networks)?;
    let workloads = load_workloads(config_directory, &hosts_by_id, &instance)?;
    let routes = parse_routes(config_directory, &instance, &hosts_by_id, &workloads)?;
    let probes = parse_probes(config_directory, &hosts_by_id, routes.as_ref(), &workloads)?;
    validate_host_references(&instance, &hosts, &hosts_by_id)?;
    validate_route_references(&instance, &hosts_by_id, routes.as_ref())?;
    Ok(Config {
        instance,
        hosts,
        hosts_by_id,
        routes,
        probes,
        workloads,
        blueprint_directories,
    })
}
