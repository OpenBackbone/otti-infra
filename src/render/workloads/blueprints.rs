//! Blueprint manifests, `.env` files and workload image resolution.
use super::read_required_text;
use super::references::{
    builtin_env_value, expand_env_template, get_env_key_pattern, get_required_env_reference_pattern,
};
use crate::config::{Config, YamlValue, image_is_registry_qualified};
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::otti_client::convert_json_value_to_text;
use crate::render::value::{get_object_clone_field, get_present_field};
use crate::text::build_templated_text;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Returns the first blueprint directory containing one project.
fn blueprint_directory(config: &Config, repository_root: &Path, project: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = config
        .blueprint_directories
        .iter()
        .map(|directory| directory.join(project))
        .collect();
    candidates.push(
        repository_root
            .join(keys::PLATFORM_BLUEPRINTS_PATH)
            .join(project),
    );
    candidates.into_iter().find(|candidate| candidate.is_dir())
}

/// Parses one `service.yaml` document into JSON, rejecting duplicate mapping keys.
fn parse_manifest_document(text: &str) -> Result<Value, String> {
    let parsed: YamlValue = serde_yaml::from_str(text).map_err(|error| error.to_string())?;
    parsed.convert_to_json()
}

/// Wraps one service manifest read or parse failure.
fn fail_service_manifest_read(path: &Path, error: &str) -> ConfigError {
    fail(build_templated_text(
        keys::SERVICE_MANIFEST_READ_MESSAGE,
        &[("{path}", &path.display().to_string()), ("{error}", error)],
    ))
}

/// Loads a workload's blueprint directory and optional `service.yaml`.
///
/// Generic blueprints resolve from `<repository_root>/platform/blueprints`
/// after the configured blueprint overlay directories.
pub fn blueprint_service(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Option<(PathBuf, Value)>, ConfigError> {
    let Some(directory) = blueprint_directory(config, repository_root, project) else {
        return Ok(None);
    };
    let path = directory.join(keys::SERVICE_MANIFEST_FILENAME);
    if !path.is_file() {
        return Ok(Some((directory, Value::Object(Map::new()))));
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => return Err(fail_service_manifest_read(&path, &error.to_string())),
    };
    let document = match parse_manifest_document(&text) {
        Ok(document) => document,
        Err(error) => return Err(fail_service_manifest_read(&path, &error)),
    };
    if document.is_null() {
        return Ok(Some((directory, Value::Object(Map::new()))));
    }
    if !document.is_object() {
        return Err(fail(build_templated_text(
            keys::SERVICE_MANIFEST_MAPPING_MESSAGE,
            &[("{path}", &path.display().to_string())],
        )));
    }
    Ok(Some((directory, document)))
}

/// Returns and validates optional `service.yaml` env templates.
pub fn blueprint_env_values(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Map<String, Value>, ConfigError> {
    let Some((directory, document)) = blueprint_service(config, repository_root, project)? else {
        return Ok(Map::new());
    };
    let Some(env) = document.get(keys::ENV_KEY).filter(|value| !value.is_null()) else {
        return Ok(Map::new());
    };
    let path_text = directory
        .join(keys::SERVICE_MANIFEST_FILENAME)
        .display()
        .to_string();
    let Some(env_entries) = env.as_object() else {
        return Err(fail(build_templated_text(
            keys::BLUEPRINT_ENV_MAPPING_MESSAGE,
            &[("{path}", &path_text)],
        )));
    };
    let mut values = Map::new();
    for (key, value) in env_entries {
        if !get_env_key_pattern().is_match(key) {
            return Err(fail(build_templated_text(
                keys::BLUEPRINT_ENV_KEY_MESSAGE,
                &[
                    ("{path}", &path_text),
                    (
                        "{key}",
                        &convert_json_value_to_text(&Value::String(key.clone())),
                    ),
                ],
            )));
        }
        match value {
            Value::String(text) => {
                values.insert(key.clone(), Value::String(text.clone()));
            }
            _ => {
                return Err(fail(build_templated_text(
                    keys::BLUEPRINT_ENV_VALUE_MESSAGE,
                    &[("{path}", &path_text), ("{key}", key)],
                )));
            }
        }
    }
    Ok(values)
}

/// Locates a workload blueprint's Compose file, when one exists.
pub fn blueprint_compose_path(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Option<PathBuf>, ConfigError> {
    let Some((directory, document)) = blueprint_service(config, repository_root, project)? else {
        return Ok(None);
    };
    if let Some(compose) = document.get(keys::COMPOSE_KEY).and_then(Value::as_str) {
        let candidate = directory.join(compose);
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
    }
    for name in keys::BLUEPRINT_COMPOSE_FILENAMES {
        let candidate = directory.join(name);
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

/// Returns the full registry image reference for one workload.
pub fn resolve_workload_image(config: &Config, workload: &Value) -> Result<String, ConfigError> {
    let image = match workload.get(keys::IMAGE_KEY).and_then(Value::as_str) {
        Some(image) => image.to_string(),
        None => return Err(fail(keys::WORKLOAD_NO_IMAGE_MESSAGE)),
    };
    if image_is_registry_qualified(&image) {
        return Ok(image);
    }
    let registry = config
        .instance
        .get(keys::FORGE_KEY)
        .and_then(|forge| forge.get(keys::REGISTRY_KEY))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    match registry {
        Some(registry) => Ok(build_templated_text(
            keys::REGISTRY_IMAGE_FORMAT,
            &[("{registry}", registry), ("{image}", &image)],
        )),
        None => Err(fail(build_templated_text(
            keys::IMAGE_NOT_REGISTRY_QUALIFIED_MESSAGE,
            &[("{image}", &image)],
        ))),
    }
}

/// Returns the env keys one blueprint Compose file requires.
fn get_required_env_keys(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<BTreeSet<String>, ConfigError> {
    let compose_path = match blueprint_compose_path(config, repository_root, project)? {
        Some(path) => path,
        None => return Ok(BTreeSet::new()),
    };
    let text = read_required_text(&compose_path)?;
    let pattern = get_required_env_reference_pattern();
    let mut required_keys = BTreeSet::new();
    for captures in pattern.captures_iter(&text) {
        if let Some(key) = captures.get(1) {
            required_keys.insert(key.as_str().to_string());
        }
    }
    Ok(required_keys)
}

/// Expands one workload env template value.
fn expand_env_value(
    config: &Config,
    project: &str,
    key: &str,
    value: &Value,
) -> Result<String, ConfigError> {
    expand_env_template(config, project, key, value.as_str().unwrap_or_default())
}

/// Resolves one env key from workload env, blueprint env or builtins and stores it.
fn insert_resolved_env_value(
    config: &Config,
    project: &str,
    key: &str,
    blueprint_env: &Map<String, Value>,
    workload_env: &Map<String, Value>,
    values: &mut BTreeMap<String, String>,
) -> Result<(), ConfigError> {
    let value = if let Some(value) = workload_env.get(key).or_else(|| blueprint_env.get(key)) {
        Some(expand_env_value(config, project, key, value)?)
    } else {
        builtin_env_value(config, project, key)?
    };
    if let Some(value) = value {
        values.insert(key.to_string(), value);
    }
    Ok(())
}

/// Collects one workload's resolved env values in Python resolution order.
fn collect_workload_env_values(
    config: &Config,
    project: &str,
    required_keys: &BTreeSet<String>,
    blueprint_env: &Map<String, Value>,
    workload_env: &Map<String, Value>,
) -> Result<BTreeMap<String, String>, ConfigError> {
    let mut values = BTreeMap::new();
    for key in required_keys {
        insert_resolved_env_value(
            config,
            project,
            key,
            blueprint_env,
            workload_env,
            &mut values,
        )?;
    }
    for key in blueprint_env.keys() {
        if !values.contains_key(key) {
            insert_resolved_env_value(
                config,
                project,
                key,
                blueprint_env,
                workload_env,
                &mut values,
            )?;
        }
    }
    for key in workload_env.keys() {
        insert_resolved_env_value(
            config,
            project,
            key,
            blueprint_env,
            workload_env,
            &mut values,
        )?;
    }
    Ok(values)
}

/// Adds the resolved `IMAGE` env value when the workload declares or requires one.
fn append_workload_image(
    config: &Config,
    project: &str,
    workload: &Value,
    required_keys: &BTreeSet<String>,
    values: &mut BTreeMap<String, String>,
) -> Result<(), ConfigError> {
    let has_image = get_present_field(workload, keys::IMAGE_KEY).is_some();
    if !has_image && !required_keys.contains(keys::IMAGE_ENVIRONMENT_KEY) {
        return Ok(());
    }
    if !has_image {
        return Err(fail(build_templated_text(
            keys::IMAGE_REFERENCED_MESSAGE,
            &[("{project}", project)],
        )));
    }
    values.insert(
        keys::IMAGE_ENVIRONMENT_KEY.to_string(),
        resolve_workload_image(config, workload)?,
    );
    Ok(())
}

/// Builds the plain sorted `KEY=VALUE` file for one pipeline workload.
pub fn render_workload_env(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<String, ConfigError> {
    let required_keys = get_required_env_keys(config, repository_root, project)?;
    let workload = match config.workloads.get(project) {
        Some(workload) => workload.clone(),
        None => {
            return Err(fail(build_templated_text(
                keys::MISSING_WORKLOAD_MESSAGE,
                &[("{project}", project)],
            )));
        }
    };
    let blueprint_env = blueprint_env_values(config, repository_root, project)?;
    let workload_env = get_object_clone_field(&workload, keys::ENV_KEY);
    let mut values = collect_workload_env_values(
        config,
        project,
        &required_keys,
        &blueprint_env,
        &workload_env,
    )?;
    append_workload_image(config, project, &workload, &required_keys, &mut values)?;
    let lines: Vec<String> = values
        .iter()
        .map(|(key, value)| {
            format!(
                "{}{}",
                build_templated_text(
                    keys::WORKLOAD_ENV_LINE_FORMAT,
                    &[("{key}", key), ("{value}", value)],
                ),
                keys::LINE_ENDING
            )
        })
        .collect();
    Ok(lines.concat())
}
