//! Per-target deployment bundles assembled from sources and rendered outputs.
//!
//! Ported from otti-platform `platform/apply/bundle.py` (Apache-2.0).

use crate::config::{Config, build_python_string_repr};
use crate::constant as keys;
use crate::error::{BundleError, EnvError};
use crate::render_emitters::{RenderedOutputs, build_templated_text};
use crate::render_workloads::{
    ManifestValue, blueprint_service_manifest, get_manifest_map_value, render_workload_env,
};
use crate::topology::Target;
use serde_json::Value;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Files and manifest for one target's deployment directory.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// The target this bundle deploys.
    pub target: Target,
    /// The typed blueprint `service.yaml` document, or an empty mapping.
    pub service: ManifestValue,
    /// Bundle files by relative POSIX path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// File modes by relative POSIX path.
    pub modes: BTreeMap<String, u32>,
}

impl Bundle {
    /// Creates an empty bundle for one target, with an empty service document.
    pub fn new(target: Target) -> Self {
        Self {
            target,
            service: ManifestValue::Map(Vec::new()),
            files: BTreeMap::new(),
            modes: BTreeMap::new(),
        }
    }

    /// Adds one regular file, rejecting unsafe or duplicate paths.
    pub fn add_file(
        &mut self,
        relative_path: &str,
        data: &[u8],
        mode: u32,
    ) -> Result<(), BundleError> {
        let path = validate_relative_path(relative_path)?;
        if self.files.contains_key(&path) {
            return Err(BundleError::new(build_templated_text(
                keys::BUNDLE_DUPLICATE_PATH_MESSAGE,
                &[("{target}", &self.target.name), ("{path}", &path)],
            )));
        }
        self.files.insert(path.clone(), data.to_vec());
        self.modes.insert(path, mode & keys::BUNDLE_MODE_MASK);
        Ok(())
    }

    /// Returns the sorted list of files managed by the deployer.
    pub fn get_managed_paths(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    /// Returns the sorted newline-separated managed file manifest.
    pub fn get_manifest_text(&self) -> String {
        let mut manifest = String::new();
        for path in self.get_managed_paths() {
            manifest.push_str(&path);
            manifest.push_str(keys::LINE_ENDING);
        }
        manifest
    }

    /// Returns rendered `.env` text, or `None` when no rendered env exists.
    pub fn get_env_rendered_text(&self) -> Result<Option<String>, BundleError> {
        match self.files.get(keys::ENV_RENDERED_FILENAME) {
            None => Ok(None),
            Some(data) => match std::str::from_utf8(data) {
                Ok(text) => Ok(Some(text.to_string())),
                Err(error) => Err(BundleError::new(build_templated_text(
                    keys::BUNDLE_FILE_NOT_UTF8_MESSAGE,
                    &[
                        ("{path}", keys::ENV_RENDERED_FILENAME),
                        ("{error}", &error.to_string()),
                    ],
                ))),
            },
        }
    }

    /// Returns the optional host-only env file path for this target.
    pub fn get_host_env_path(&self) -> Option<String> {
        match self.target.kind.as_str() {
            keys::TARGET_KIND_WORKLOAD => Some(format!(
                "{}{}{}{}",
                keys::DATA_DIRECTORY_PREFIX,
                self.target.name,
                keys::PATH_SEPARATOR,
                keys::OUTPUT_WORKLOAD_ENV_FILENAME
            )),
            keys::TARGET_KIND_INGRESS if self.target.name == keys::INGRESS_CADDY_COMPONENT => {
                Some(format!(
                    "{}{}{}{}",
                    keys::DATA_DIRECTORY_PREFIX,
                    keys::INGRESS_CADDY_COMPONENT,
                    keys::PATH_SEPARATOR,
                    keys::OUTPUT_WORKLOAD_ENV_FILENAME
                ))
            }
            _ => None,
        }
    }

    /// Returns the required env key names declared by `service.yaml`.
    pub fn get_env_keys(&self) -> Result<Vec<String>, BundleError> {
        let items = match get_manifest_map_value(&self.service, keys::ENV_KEYS_KEY) {
            None => Vec::new(),
            Some(value) if is_falsy_manifest_value(value) => Vec::new(),
            Some(ManifestValue::Seq(items)) => items.clone(),
            Some(_) => {
                return Err(BundleError::new(build_templated_text(
                    keys::ENV_KEYS_MESSAGE,
                    &[("{target}", &self.target.name)],
                )));
            }
        };
        let mut env_keys = Vec::new();
        for item in items {
            match item {
                ManifestValue::Str(key) if !key.is_empty() => env_keys.push(key),
                _ => {
                    return Err(BundleError::new(build_templated_text(
                        keys::ENV_KEYS_MESSAGE,
                        &[("{target}", &self.target.name)],
                    )));
                }
            }
        }
        Ok(env_keys)
    }

    /// Returns a deterministic tar archive including the new manifest.
    pub fn build_tar_bytes(&self) -> Vec<u8> {
        let manifest_text = self.get_manifest_text();
        let mut entries: Vec<(&str, &[u8], u32)> = self
            .files
            .iter()
            .map(|(path, data)| {
                (
                    path.as_str(),
                    data.as_slice(),
                    self.modes
                        .get(path)
                        .copied()
                        .unwrap_or(keys::BUNDLE_FILE_MODE),
                )
            })
            .collect();
        entries.push((
            keys::MANAGED_MANIFEST_STAGE_NAME,
            manifest_text.as_bytes(),
            keys::BUNDLE_FILE_MODE,
        ));
        entries.sort_by(|left, right| left.0.cmp(right.0));
        let mut archive: Vec<u8> = Vec::new();
        for (path, data, mode) in entries {
            append_tar_entry(&mut archive, path, data, mode);
        }
        archive.resize(archive.len() + 2 * keys::TAR_BLOCK_SIZE, 0);
        let remainder = archive.len() % keys::TAR_RECORD_SIZE;
        if remainder > 0 {
            archive.resize(archive.len() + (keys::TAR_RECORD_SIZE - remainder), 0);
        }
        archive
    }
}

/// Converts one JSON value to the typed manifest representation.
///
/// JSON scalars have no timestamp or binary kind, so those YAML kinds can
/// only arrive through a loaded `service.yaml`, never through this bridge.
pub fn convert_to_manifest_value(value: &Value) -> ManifestValue {
    match value {
        Value::Null => ManifestValue::Null,
        Value::Bool(flag) => ManifestValue::Bool(*flag),
        Value::Number(number) => match number.as_f64() {
            Some(fraction) if !number.is_i64() && !number.is_u64() => {
                ManifestValue::Float(fraction)
            }
            _ => ManifestValue::Int(number.to_string()),
        },
        Value::String(text) => ManifestValue::Str(text.clone()),
        Value::Array(items) => {
            ManifestValue::Seq(items.iter().map(convert_to_manifest_value).collect())
        }
        Value::Object(fields) => ManifestValue::Map(
            fields
                .iter()
                .map(|(field_key, field_value)| {
                    (
                        ManifestValue::Str(field_key.clone()),
                        convert_to_manifest_value(field_value),
                    )
                })
                .collect(),
        ),
    }
}

/// Returns a safe relative POSIX path or fails with a bundle error.
pub fn validate_relative_path(relative_path: &str) -> Result<String, BundleError> {
    if relative_path.is_empty() {
        return Err(BundleError::new(keys::BUNDLE_PATH_EMPTY_MESSAGE));
    }
    if relative_path.contains(keys::LINE_ENDING) || relative_path.contains(keys::CARRIAGE_RETURN) {
        return Err(BundleError::new(build_templated_text(
            keys::BUNDLE_PATH_LINE_BREAK_MESSAGE,
            &[("{path}", &build_python_string_repr(relative_path))],
        )));
    }
    if relative_path.starts_with(keys::PATH_SEPARATOR)
        || relative_path.contains(keys::SINGLE_BACKSLASH)
    {
        return Err(BundleError::new(build_templated_text(
            keys::BUNDLE_PATH_UNSAFE_MESSAGE,
            &[("{path}", relative_path)],
        )));
    }
    let has_unsafe_part = relative_path
        .split(keys::PATH_SEPARATOR)
        .any(|part| part.is_empty() || part == keys::DOT || part == keys::PARENT_DIRECTORY_SEGMENT);
    if has_unsafe_part {
        return Err(BundleError::new(build_templated_text(
            keys::BUNDLE_PATH_UNSAFE_MESSAGE,
            &[("{path}", relative_path)],
        )));
    }
    Ok(relative_path.to_string())
}

/// Builds one target's bundle from platform files and rendered outputs.
pub fn build_bundle(
    config: &Config,
    repository_root: &Path,
    target: &Target,
    outputs: &RenderedOutputs,
) -> Result<Bundle, BundleError> {
    match target.kind.as_str() {
        keys::TARGET_KIND_WORKLOAD => {
            build_workload_bundle(config, repository_root, target, outputs)
        }
        keys::TARGET_KIND_INGRESS => build_ingress_bundle(repository_root, target, outputs),
        _ => Err(BundleError::new(build_templated_text(
            keys::UNKNOWN_TARGET_KIND_MESSAGE,
            &[("{kind}", &target.kind)],
        ))),
    }
}

/// Chooses the Compose file named by `service.yaml` or the conventional one.
pub fn select_compose_file(bundle: &Bundle) -> Result<String, BundleError> {
    match get_manifest_map_value(&bundle.service, keys::COMPOSE_KEY) {
        None => select_conventional_compose_file(bundle),
        Some(ManifestValue::Null) => select_conventional_compose_file(bundle),
        Some(ManifestValue::Str(configured)) if !configured.is_empty() => {
            let mut candidate = configured.as_str();
            while let Some(stripped) = candidate.strip_prefix(keys::CURRENT_DIRECTORY_PREFIX) {
                candidate = stripped;
            }
            if !bundle.files.contains_key(candidate) {
                return Err(BundleError::new(build_templated_text(
                    keys::COMPOSE_NOT_IN_BUNDLE_MESSAGE,
                    &[("{target}", &bundle.target.name), ("{compose}", configured)],
                )));
            }
            Ok(candidate.to_string())
        }
        Some(_) => Err(BundleError::new(build_templated_text(
            keys::SERVICE_COMPOSE_MESSAGE,
            &[("{target}", &bundle.target.name)],
        ))),
    }
}

/// Returns the configured or conventional pre/post hook path, if any.
pub fn get_hook_path(bundle: &Bundle, phase: &str) -> Result<Option<String>, BundleError> {
    let configured = match get_manifest_map_value(&bundle.service, keys::HOOKS_KEY) {
        Some(hooks @ ManifestValue::Map(_)) => match get_manifest_map_value(hooks, phase) {
            None => None,
            Some(ManifestValue::Null) => None,
            Some(ManifestValue::Str(hook)) if !hook.is_empty() => Some(hook.clone()),
            Some(_) => {
                return Err(BundleError::new(build_templated_text(
                    keys::HOOK_CONFIG_MESSAGE,
                    &[("{target}", &bundle.target.name), ("{phase}", phase)],
                )));
            }
        },
        _ => None,
    };
    match configured {
        Some(hook) => {
            if !bundle.files.contains_key(&hook) {
                return Err(BundleError::new(build_templated_text(
                    keys::HOOK_NOT_IN_BUNDLE_MESSAGE,
                    &[("{target}", &bundle.target.name), ("{hook}", &hook)],
                )));
            }
            Ok(Some(hook))
        }
        None => {
            let candidate = build_templated_text(keys::HOOK_PATH_TEMPLATE, &[("{phase}", phase)]);
            if bundle.files.contains_key(&candidate) {
                Ok(Some(candidate))
            } else {
                Ok(None)
            }
        }
    }
}

/// Parses `KEY=VALUE` env text, ignoring blank and comment lines.
pub fn parse_env(text: &str) -> Result<BTreeMap<String, String>, EnvError> {
    let mut values = BTreeMap::new();
    if text.is_empty() {
        return Ok(values);
    }
    let lines = split_env_lines(text);
    let mut index = 0;
    while index < lines.len() {
        let line_number = index + 1;
        let stripped = strip_python_whitespace(&lines[index]);
        index += 1;
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        let Some(equals_index) = stripped.find(keys::ENV_EQUALS_SIGN) else {
            return Err(EnvError::new(build_templated_text(
                keys::ENV_LINE_MESSAGE,
                &[("{line}", &line_number.to_string())],
            )));
        };
        let key = strip_python_whitespace(&stripped[..equals_index]);
        if !is_valid_env_key(key) {
            return Err(EnvError::new(build_templated_text(
                keys::ENV_KEY_MESSAGE,
                &[("{line}", &line_number.to_string())],
            )));
        }
        let mut value =
            strip_python_whitespace(&stripped[equals_index + keys::ENV_EQUALS_SIGN.len()..])
                .to_string();
        if !value.is_empty() && !is_quoted_value_terminated(&value) {
            let mut parts = vec![value];
            while !is_quoted_value_terminated(&parts.join(keys::LINE_ENDING)) {
                if index >= lines.len() {
                    return Err(EnvError::new(build_templated_text(
                        keys::ENV_UNTERMINATED_MESSAGE,
                        &[("{line}", &line_number.to_string())],
                    )));
                }
                parts.push(lines[index].clone());
                index += 1;
            }
            value = strip_python_whitespace(&parts.join(keys::LINE_ENDING)).to_string();
        }
        values.insert(key.to_string(), value);
    }
    Ok(values)
}

/// Merges rendered and host-only env text, with host keys winning.
pub fn merge_env(rendered_text: &str, host_text: &str) -> Result<String, EnvError> {
    let mut merged = parse_env(rendered_text)?;
    merged.extend(parse_env(host_text)?);
    let mut text = String::new();
    for (key, value) in &merged {
        text.push_str(key);
        text.push_str(keys::ENV_EQUALS_SIGN);
        text.push_str(value);
        text.push_str(keys::LINE_ENDING);
    }
    Ok(text)
}

/// Fails when any required key is missing or empty in merged env values.
pub fn validate_env_keys(
    env_values: &BTreeMap<String, String>,
    required_keys: &[String],
) -> Result<(), EnvError> {
    for key in required_keys {
        let is_present = match env_values.get(key) {
            Some(value) => !strip_python_whitespace(&unquote_env_value(value)).is_empty(),
            None => false,
        };
        if !is_present {
            return Err(EnvError::new(build_templated_text(
                keys::ENV_REQUIRED_MESSAGE,
                &[("{key}", key)],
            )));
        }
    }
    Ok(())
}

/// Assembles one workload's blueprint files and rendered artifacts.
fn build_workload_bundle(
    config: &Config,
    repository_root: &Path,
    target: &Target,
    outputs: &RenderedOutputs,
) -> Result<Bundle, BundleError> {
    let project = &target.name;
    if !config.workloads.contains_key(project) {
        return Err(BundleError::new(
            keys::UNKNOWN_WORKLOAD_MESSAGE.replace("{}", project),
        ));
    }
    let (blueprint, service) = get_workload_blueprint(config, repository_root, project)?;
    let mut bundle = Bundle {
        target: target.clone(),
        service,
        files: BTreeMap::new(),
        modes: BTreeMap::new(),
    };
    add_source_directory(&mut bundle, &blueprint)?;
    add_workload_env_file(&mut bundle, config, repository_root, outputs)?;
    add_workload_rendered_files(&mut bundle, outputs)?;
    Ok(bundle)
}

/// Loads one workload's blueprint directory and typed service document.
fn get_workload_blueprint(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<(PathBuf, ManifestValue), BundleError> {
    match blueprint_service_manifest(config, repository_root, project) {
        Ok(Some(found)) => Ok(found),
        Ok(None) => {
            let directory = repository_root
                .join(keys::PLATFORM_BLUEPRINTS_PATH)
                .join(project);
            Err(BundleError::new(build_templated_text(
                keys::SOURCE_DIRECTORY_MISSING_MESSAGE,
                &[
                    ("{target}", project),
                    ("{directory}", &directory.display().to_string()),
                ],
            )))
        }
        Err(error) => Err(BundleError::new(error.to_string())),
    }
}

/// Adds the rendered or blueprint-rendered env file to one workload bundle.
fn add_workload_env_file(
    bundle: &mut Bundle,
    config: &Config,
    repository_root: &Path,
    outputs: &RenderedOutputs,
) -> Result<(), BundleError> {
    let project = &bundle.target.name;
    let env_key = format!(
        "{}{}{}{}",
        keys::OUTPUT_WORKLOAD_PREFIX,
        project,
        keys::PATH_SEPARATOR,
        keys::OUTPUT_WORKLOAD_ENV_FILENAME
    );
    if outputs.contains_key(&env_key) {
        add_rendered_file(bundle, outputs, &env_key, keys::ENV_RENDERED_FILENAME, true)?;
        return Ok(());
    }
    let is_pipeline = match config.workloads.get(project) {
        Some(workload) => match workload.get(keys::MODE_KEY) {
            None => true,
            Some(mode) => mode.as_str() == Some(keys::WORKLOAD_MODE_PIPELINE),
        },
        None => true,
    };
    if is_pipeline {
        return Err(BundleError::new(build_templated_text(
            keys::WORKLOAD_ENV_MISSING_MESSAGE,
            &[("{env_key}", &env_key), ("{project}", project)],
        )));
    }
    match render_workload_env(config, repository_root, project) {
        Ok(rendered_env) => {
            bundle.add_file(
                keys::ENV_RENDERED_FILENAME,
                rendered_env.as_bytes(),
                keys::BUNDLE_FILE_MODE,
            )?;
            Ok(())
        }
        Err(error) => Err(BundleError::new(build_templated_text(
            keys::WORKLOAD_ENV_RENDER_MESSAGE,
            &[("{project}", project), ("{error}", &error.to_string())],
        ))),
    }
}

/// Adds the optional rendered files of one workload bundle.
fn add_workload_rendered_files(
    bundle: &mut Bundle,
    outputs: &RenderedOutputs,
) -> Result<(), BundleError> {
    let project = bundle.target.name.clone();
    let override_key = format!(
        "{}{}{}{}",
        keys::OUTPUT_WORKLOAD_PREFIX,
        project,
        keys::PATH_SEPARATOR,
        keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME
    );
    add_rendered_file(
        bundle,
        outputs,
        &override_key,
        keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME,
        false,
    )?;
    if project == keys::OBSERVABILITY_PROJECT {
        add_rendered_file(
            bundle,
            outputs,
            keys::OUTPUT_OBSERVABILITY_PROMETHEUS,
            keys::PROMETHEUS_BUNDLE_PATH,
            true,
        )?;
        add_rendered_file(
            bundle,
            outputs,
            keys::OUTPUT_TARGETS_YML,
            keys::OUTPUT_TARGETS_YML,
            true,
        )?;
    }
    Ok(())
}

/// Assembles one ingress component's source files and rendered files.
fn build_ingress_bundle(
    repository_root: &Path,
    target: &Target,
    outputs: &RenderedOutputs,
) -> Result<Bundle, BundleError> {
    let component = &target.name;
    if !keys::INGRESS_COMPONENTS.contains(&component.as_str()) {
        return Err(BundleError::new(build_templated_text(
            keys::UNKNOWN_INGRESS_COMPONENT_MESSAGE,
            &[("{component}", component)],
        )));
    }
    let mut bundle = Bundle {
        target: target.clone(),
        service: ManifestValue::Map(Vec::new()),
        files: BTreeMap::new(),
        modes: BTreeMap::new(),
    };
    let source = repository_root
        .join(keys::PLATFORM_INGRESS_PATH)
        .join(component);
    add_source_directory(&mut bundle, &source)?;
    match component.as_str() {
        keys::VIA_TRAEFIK => add_traefik_rendered_files(&mut bundle, outputs)?,
        keys::INGRESS_CADDY_COMPONENT => add_caddy_rendered_files(&mut bundle, outputs)?,
        // Membership above leaves only the Authelia component.
        _ => add_authelia_rendered_files(&mut bundle, outputs)?,
    }
    Ok(bundle)
}

/// Adds the rendered files of one Traefik ingress bundle.
fn add_traefik_rendered_files(
    bundle: &mut Bundle,
    outputs: &RenderedOutputs,
) -> Result<(), BundleError> {
    add_rendered_file(
        bundle,
        outputs,
        keys::OUTPUT_TRAEFIK_ENV,
        keys::ENV_RENDERED_FILENAME,
        true,
    )?;
    add_rendered_file(
        bundle,
        outputs,
        keys::OUTPUT_TRAEFIK_COMPOSE_OVERRIDE,
        keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME,
        false,
    )?;
    for source_key in outputs.keys() {
        let Some(relative) = source_key.strip_prefix(keys::OUTPUT_TRAEFIK_ROUTE_PREFIX) else {
            continue;
        };
        if !relative.ends_with(keys::YAML_SUFFIX) {
            continue;
        }
        if relative == keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME {
            continue;
        }
        let destination = format!("{}{}", keys::DYNAMIC_ROUTES_PREFIX, relative);
        bundle.add_file(
            &destination,
            outputs[source_key].as_bytes(),
            keys::BUNDLE_FILE_MODE,
        )?;
    }
    Ok(())
}

/// Adds the rendered files of one Caddy ingress bundle.
fn add_caddy_rendered_files(
    bundle: &mut Bundle,
    outputs: &RenderedOutputs,
) -> Result<(), BundleError> {
    add_rendered_file(
        bundle,
        outputs,
        keys::OUTPUT_INGRESS_CADDYFILE,
        keys::CADDYFILE_FILENAME,
        true,
    )?;
    add_rendered_file(
        bundle,
        outputs,
        keys::CADDY_COMPOSE_OVERRIDE_KEY,
        keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME,
        false,
    )?;
    Ok(())
}

/// Adds the rendered files of one Authelia ingress bundle.
fn add_authelia_rendered_files(
    bundle: &mut Bundle,
    outputs: &RenderedOutputs,
) -> Result<(), BundleError> {
    add_rendered_file(
        bundle,
        outputs,
        keys::OUTPUT_AUTHELIA_CONFIG,
        keys::AUTHELIA_BUNDLE_CONFIG_FILENAME,
        true,
    )?;
    add_rendered_file(
        bundle,
        outputs,
        keys::AUTHELIA_COMPOSE_OVERRIDE_KEY,
        keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME,
        false,
    )?;
    Ok(())
}

/// Adds every regular file under one blueprint or ingress directory.
fn add_source_directory(bundle: &mut Bundle, directory: &Path) -> Result<(), BundleError> {
    if !directory.is_dir() {
        return Err(BundleError::new(build_templated_text(
            keys::SOURCE_DIRECTORY_MISSING_MESSAGE,
            &[
                ("{target}", &bundle.target.name),
                ("{directory}", &directory.display().to_string()),
            ],
        )));
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    collect_source_paths(directory, &mut paths);
    paths.sort_by_key(|path| path.display().to_string());
    for path in paths {
        let is_symlink = path
            .symlink_metadata()
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(false);
        if is_symlink {
            return Err(BundleError::new(build_templated_text(
                keys::SOURCE_SYMLINK_MESSAGE,
                &[
                    ("{target}", &bundle.target.name),
                    ("{path}", &path.display().to_string()),
                ],
            )));
        }
        if path.is_dir() {
            continue;
        }
        if !path.is_file() {
            return Err(BundleError::new(build_templated_text(
                keys::SOURCE_NON_FILE_MESSAGE,
                &[
                    ("{target}", &bundle.target.name),
                    ("{path}", &path.display().to_string()),
                ],
            )));
        }
        let relative = path
            .strip_prefix(directory)
            .map(|relative| relative.display().to_string())
            .unwrap_or_default();
        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(error) => {
                return Err(BundleError::new(build_templated_text(
                    keys::SOURCE_FILE_READ_MESSAGE,
                    &[
                        ("{target}", &bundle.target.name),
                        ("{path}", &path.display().to_string()),
                        ("{error}", &error.to_string()),
                    ],
                )));
            }
        };
        bundle.add_file(&relative, &data, get_source_file_mode(&path))?;
    }
    Ok(())
}

/// Collects every entry under one directory without following symlinked dirs.
fn collect_source_paths(directory: &Path, paths: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let is_directory = entry
            .file_type()
            .map(|file_type| file_type.is_dir())
            .unwrap_or(false);
        paths.push(path.clone());
        if is_directory {
            collect_source_paths(&path, paths);
        }
    }
}

/// Returns a normalized mode preserving only the executable bit of one source.
fn get_source_file_mode(path: &Path) -> u32 {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.permissions().mode() & keys::SOURCE_ANY_EXECUTABLE_MASK != 0 => {
            keys::BUNDLE_EXECUTABLE_MODE
        }
        _ => keys::BUNDLE_FILE_MODE,
    }
}

/// Copies one rendered output text into the bundle when it exists.
fn add_rendered_file(
    bundle: &mut Bundle,
    outputs: &RenderedOutputs,
    source_key: &str,
    destination: &str,
    required: bool,
) -> Result<bool, BundleError> {
    match outputs.get(source_key) {
        Some(text) => {
            bundle.add_file(destination, text.as_bytes(), keys::BUNDLE_FILE_MODE)?;
            Ok(true)
        }
        None => {
            if required {
                Err(BundleError::new(build_templated_text(
                    keys::RENDERED_OUTPUT_MISSING_MESSAGE,
                    &[
                        ("{source_key}", source_key),
                        ("{target}", &bundle.target.name),
                    ],
                )))
            } else {
                Ok(false)
            }
        }
    }
}

/// Returns the first conventional Compose file present in the bundle.
fn select_conventional_compose_file(bundle: &Bundle) -> Result<String, BundleError> {
    for name in keys::BLUEPRINT_COMPOSE_FILENAMES {
        if bundle.files.contains_key(name) {
            return Ok(name.to_string());
        }
    }
    Err(BundleError::new(build_templated_text(
        keys::COMPOSE_MISSING_MESSAGE,
        &[("{target}", &bundle.target.name)],
    )))
}

/// Returns whether one manifest value is falsy under Python truthiness.
fn is_falsy_manifest_value(value: &ManifestValue) -> bool {
    match value {
        ManifestValue::Null => true,
        ManifestValue::Bool(flag) => !*flag,
        ManifestValue::Int(text) => text.parse::<i128>().is_ok_and(|number| number == 0),
        ManifestValue::Float(number) => *number == 0.0,
        ManifestValue::Timestamp(_) => false,
        ManifestValue::Str(text) => text.is_empty(),
        ManifestValue::Bytes(data) => data.is_empty(),
        ManifestValue::Seq(items) => items.is_empty(),
        ManifestValue::Map(entries) => entries.is_empty(),
    }
}

/// Returns whether one character is whitespace under Python `str.isspace`.
fn is_python_whitespace(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// Strips Python-whitespace characters from both ends of one text.
fn strip_python_whitespace(value: &str) -> &str {
    value.trim_matches(is_python_whitespace)
}

/// Strips Python-whitespace characters from the start of one text.
fn trim_start_python_whitespace(value: &str) -> &str {
    value.trim_start_matches(is_python_whitespace)
}

/// Strips Python-whitespace characters from the end of one text.
fn trim_end_python_whitespace(value: &str) -> &str {
    value.trim_end_matches(is_python_whitespace)
}

/// Splits env text into lines on Python `splitlines` boundaries.
fn split_env_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\r' {
            if characters.peek() == Some(&'\n') {
                characters.next();
            }
            lines.push(std::mem::take(&mut current));
        } else if keys::CHANGED_PATH_LINE_BREAKS.contains(&character) {
            lines.push(std::mem::take(&mut current));
        } else {
            current.push(character);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Returns whether one env key matches the `KEY` pattern.
fn is_valid_env_key(key: &str) -> bool {
    let mut characters = key.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Returns whether a quoted value beginning with its quote is closed.
fn is_quoted_value_terminated(value: &str) -> bool {
    let mut characters = value.chars();
    let Some(quote) = characters.next() else {
        return true;
    };
    if quote != '\'' && quote != '"' {
        return true;
    }
    let mut escaped = false;
    for character in characters {
        if quote == '"' && escaped {
            escaped = false;
            continue;
        }
        if quote == '"' && character == '\\' {
            escaped = true;
            continue;
        }
        if character == quote {
            return true;
        }
    }
    false
}

/// Returns an env value with quotes and inline comments stripped.
fn unquote_env_value(value: &str) -> String {
    let text = strip_python_whitespace(value);
    let mut quoted_indices = text.char_indices();
    if let Some((_, quote)) = quoted_indices.next()
        && (quote == '\'' || quote == '"')
    {
        let mut escaped = false;
        for (index, character) in text.char_indices().skip(1) {
            if quote == '"' && escaped {
                escaped = false;
                continue;
            }
            if quote == '"' && character == '\\' {
                escaped = true;
                continue;
            }
            if character == quote {
                let trailing = trim_start_python_whitespace(&text[index + character.len_utf8()..]);
                if trailing.is_empty() || trailing.starts_with('#') {
                    return text[quote.len_utf8()..index].to_string();
                }
                break;
            }
        }
        return text.to_string();
    }
    let mut previous: Option<char> = None;
    for (index, character) in text.char_indices() {
        if character == '#' && (index == 0 || previous.is_some_and(is_python_whitespace)) {
            return trim_end_python_whitespace(&text[..index]).to_string();
        }
        previous = Some(character);
    }
    text.to_string()
}

/// Appends one file entry, with any PAX extended header, to a tar archive.
fn append_tar_entry(archive: &mut Vec<u8>, path: &str, data: &[u8], mode: u32) {
    let pax_data = build_pax_data(path, data.len());
    if let Some(pax_data) = &pax_data {
        archive.extend(build_tar_header(
            keys::TAR_PAX_HEADER_NAME,
            0,
            pax_data.len(),
            keys::TAR_TYPE_PAX,
        ));
        append_tar_data(archive, pax_data);
    }
    let header_size = if data.len() >= keys::TAR_PAX_SIZE_THRESHOLD {
        0
    } else {
        data.len()
    };
    archive.extend(build_tar_header(
        path,
        mode,
        header_size,
        keys::TAR_TYPE_REGULAR,
    ));
    append_tar_data(archive, data);
}

/// Appends file data padded with zero bytes to a whole tar block.
fn append_tar_data(archive: &mut Vec<u8>, data: &[u8]) {
    archive.extend_from_slice(data);
    let remainder = data.len() % keys::TAR_BLOCK_SIZE;
    if remainder > 0 {
        archive.resize(archive.len() + (keys::TAR_BLOCK_SIZE - remainder), 0);
    }
}

/// Builds one 512-byte ustar header block for a tar entry.
fn build_tar_header(name: &str, mode: u32, size: usize, typeflag: u8) -> Vec<u8> {
    let mut block = vec![0u8; keys::TAR_BLOCK_SIZE];
    let header_name = convert_to_tar_name(name);
    let name_bytes = header_name.as_bytes();
    let copied = name_bytes.len().min(keys::TAR_NAME_FIELD_SIZE);
    block[..copied].copy_from_slice(&name_bytes[..copied]);
    write_octal_field(&mut block, keys::TAR_MODE_OFFSET, &format!("{:07o}", mode));
    write_octal_field(&mut block, keys::TAR_UID_OFFSET, &format!("{:07o}", 0));
    write_octal_field(&mut block, keys::TAR_GID_OFFSET, &format!("{:07o}", 0));
    write_octal_field(&mut block, keys::TAR_SIZE_OFFSET, &format!("{:011o}", size));
    write_octal_field(&mut block, keys::TAR_MTIME_OFFSET, &format!("{:011o}", 0));
    block[keys::TAR_TYPE_OFFSET] = typeflag;
    let magic_start = keys::TAR_MAGIC_OFFSET;
    block[magic_start..magic_start + keys::TAR_MAGIC.len()].copy_from_slice(keys::TAR_MAGIC);
    let checksum_start = keys::TAR_CHECKSUM_OFFSET;
    let checksum_end = checksum_start + keys::TAR_SHORT_FIELD_SIZE;
    for byte in &mut block[checksum_start..checksum_end] {
        *byte = b' ';
    }
    let checksum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    let checksum_text = format!("{:06o}", checksum);
    block[checksum_start..checksum_start + checksum_text.len()]
        .copy_from_slice(checksum_text.as_bytes());
    block[checksum_start + checksum_text.len()] = 0;
    block[checksum_start + checksum_text.len() + 1] = b' ';
    block
}

/// Writes one formatted octal field into a tar header block.
fn write_octal_field(block: &mut [u8], offset: usize, text: &str) {
    block[offset..offset + text.len()].copy_from_slice(text.as_bytes());
}

/// Converts one entry name to the ASCII form stored in a ustar name field.
fn convert_to_tar_name(name: &str) -> String {
    name.chars()
        .map(
            |character| {
                if character.is_ascii() { character } else { '?' }
            },
        )
        .collect()
}

/// Builds PAX extended header data for one entry, when it cannot fit ustar.
fn build_pax_data(path: &str, size: usize) -> Option<Vec<u8>> {
    let path_needs_pax = path.chars().count() > keys::TAR_NAME_FIELD_SIZE || !path.is_ascii();
    let size_needs_pax = size >= keys::TAR_PAX_SIZE_THRESHOLD;
    if !path_needs_pax && !size_needs_pax {
        return None;
    }
    let mut records: Vec<u8> = Vec::new();
    if path_needs_pax {
        append_pax_record(&mut records, keys::PATH_KEY.as_bytes(), path.as_bytes());
    }
    if size_needs_pax {
        append_pax_record(
            &mut records,
            keys::TAR_PAX_SIZE_KEYWORD,
            size.to_string().as_bytes(),
        );
    }
    Some(records)
}

/// Appends one `len keyword=value` PAX record to extended header data.
fn append_pax_record(records: &mut Vec<u8>, keyword: &[u8], value: &[u8]) {
    let base_length = 1 + keyword.len() + 1 + value.len() + 1;
    let mut digits = 1;
    loop {
        let total = base_length + digits;
        let total_digits = total.to_string().len();
        if total_digits == digits {
            break;
        }
        digits = total_digits;
    }
    records.extend_from_slice((base_length + digits).to_string().as_bytes());
    records.push(b' ');
    records.extend_from_slice(keyword);
    records.push(b'=');
    records.extend_from_slice(value);
    records.push(b'\n');
}
