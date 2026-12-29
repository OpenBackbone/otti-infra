//! Per-target deployment bundles assembled from sources and rendered outputs.
//!
//! Ported from otti-platform `platform/apply/bundle.py` (Apache-2.0).

mod tar;

use crate::config::Config;
use crate::constant as keys;
use crate::error::BundleError;
use crate::otti_client::is_json_value_truthy;
use crate::render::output::RenderedOutputs;
use crate::render_workloads::{blueprint_service, render_workload_env};
use crate::text::{build_python_string_repr, build_templated_text};
use crate::topology::Target;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub use crate::env_file::{merge_env, parse_env, validate_env_keys};

/// Files and manifest for one target's deployment directory.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// The target this bundle deploys.
    pub target: Target,
    /// The blueprint `service.yaml` document, or an empty object.
    pub service: Value,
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
            service: Value::Object(Map::new()),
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
        let env_keys_error = || {
            BundleError::new(build_templated_text(
                keys::ENV_KEYS_MESSAGE,
                &[("{target}", &self.target.name)],
            ))
        };
        let items = match self.service.get(keys::ENV_KEYS_KEY) {
            None => Vec::new(),
            Some(value) if !is_json_value_truthy(value) => Vec::new(),
            Some(Value::Array(items)) => items.clone(),
            Some(_) => return Err(env_keys_error()),
        };
        let mut env_keys = Vec::new();
        for item in items {
            match item {
                Value::String(key) if !key.is_empty() => env_keys.push(key),
                _ => return Err(env_keys_error()),
            }
        }
        Ok(env_keys)
    }

    /// Returns a deterministic tar archive including the new manifest.
    pub fn build_tar_bytes(&self) -> Vec<u8> {
        tar::build_tar_bytes(self)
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
    let has_unsafe_part = relative_path.starts_with(keys::PATH_SEPARATOR)
        || relative_path.contains(keys::SINGLE_BACKSLASH)
        || relative_path.split(keys::PATH_SEPARATOR).any(|part| {
            part.is_empty() || part == keys::DOT || part == keys::PARENT_DIRECTORY_SEGMENT
        });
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
        keys::TARGET_KIND_INGRESS => build_ingress_bundle(repository_root, target, outputs),
        _ => Err(BundleError::new(build_templated_text(
            keys::UNKNOWN_TARGET_KIND_MESSAGE,
            &[("{kind}", &target.kind)],
        ))),
    }
}

/// Chooses the Compose file named by `service.yaml` or the conventional one.
pub fn select_compose_file(bundle: &Bundle) -> Result<String, BundleError> {
    match bundle.service.get(keys::COMPOSE_KEY) {
        None | Some(Value::Null) => select_conventional_compose_file(bundle),
        Some(Value::String(configured)) if !configured.is_empty() => {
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
    let configured = match bundle.service.get(keys::HOOKS_KEY) {
        Some(hooks @ Value::Object(_)) => match hooks.get(phase) {
            None | Some(Value::Null) => None,
            Some(Value::String(hook)) if !hook.is_empty() => Some(hook.clone()),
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

/// Loads one workload's blueprint directory and service document.
fn get_workload_blueprint(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<(PathBuf, Value), BundleError> {
    match blueprint_service(config, repository_root, project) {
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
        service: Value::Object(Map::new()),
        files: BTreeMap::new(),
        modes: BTreeMap::new(),
    };
    let source = repository_root
        .join(keys::PLATFORM_INGRESS_PATH)
        .join(component);
    add_source_directory(&mut bundle, &source)?;
    match component.as_str() {
        keys::VIA_TRAEFIK => add_traefik_rendered_files(&mut bundle, outputs)?,
        keys::INGRESS_CADDY_COMPONENT => add_ingress_rendered_pair(
            &mut bundle,
            outputs,
            keys::OUTPUT_INGRESS_CADDYFILE,
            keys::CADDYFILE_FILENAME,
            keys::CADDY_COMPOSE_OVERRIDE_KEY,
        )?,
        // Membership above leaves only the Authelia component.
        _ => add_ingress_rendered_pair(
            &mut bundle,
            outputs,
            keys::OUTPUT_AUTHELIA_CONFIG,
            keys::AUTHELIA_BUNDLE_CONFIG_FILENAME,
            keys::AUTHELIA_COMPOSE_OVERRIDE_KEY,
        )?,
    }
    Ok(bundle)
}

/// Adds one ingress component's primary rendered file and compose override.
fn add_ingress_rendered_pair(
    bundle: &mut Bundle,
    outputs: &RenderedOutputs,
    primary_source: &str,
    primary_dest: &str,
    override_source: &str,
) -> Result<(), BundleError> {
    add_rendered_file(bundle, outputs, primary_source, primary_dest, true)?;
    add_rendered_file(
        bundle,
        outputs,
        override_source,
        keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME,
        false,
    )?;
    Ok(())
}

/// Adds the rendered files of one Traefik ingress bundle.
fn add_traefik_rendered_files(
    bundle: &mut Bundle,
    outputs: &RenderedOutputs,
) -> Result<(), BundleError> {
    add_ingress_rendered_pair(
        bundle,
        outputs,
        keys::OUTPUT_TRAEFIK_ENV,
        keys::ENV_RENDERED_FILENAME,
        keys::OUTPUT_TRAEFIK_COMPOSE_OVERRIDE,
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
        let source_error = |template: &str| {
            BundleError::new(build_templated_text(
                template,
                &[
                    ("{target}", &bundle.target.name),
                    ("{path}", &path.display().to_string()),
                ],
            ))
        };
        if is_symlink {
            return Err(source_error(keys::SOURCE_SYMLINK_MESSAGE));
        }
        if path.is_dir() {
            continue;
        }
        if !path.is_file() {
            return Err(source_error(keys::SOURCE_NON_FILE_MESSAGE));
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
