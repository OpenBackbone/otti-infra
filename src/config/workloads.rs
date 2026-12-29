//! Workload manifest loading, image validation and naming patterns.

use super::fields::{
    get_field, get_object, get_object_mut, get_optional_string_field, get_required_string_field,
    load_checked_document,
};
use super::hosts::get_labels_object_value;
use super::yaml::format_os_error;
use super::{BTreeMap, ConfigError, Map, Value, fail, keys};
use std::path::{Path, PathBuf};

/// Returns true when a reference's first segment names a registry host.
fn first_segment_is_registry(first: &str) -> bool {
    first.contains('.') || first.contains(':') || first == keys::LOCALHOST
}

/// Returns true when an image reference names an explicit registry host.
pub(crate) fn image_is_registry_qualified(image: &str) -> bool {
    match image.split_once('/') {
        Some((first, _)) => first_segment_is_registry(first),
        None => false,
    }
}

/// Returns one compiled image pattern by name.
fn image_pattern(pattern: &'static str) -> &'static regex::Regex {
    let cell = match pattern {
        keys::IMAGE_REGISTRY_PATTERN => &keys::IMAGE_REGISTRY_CACHE,
        keys::IMAGE_REPOSITORY_COMPONENT_PATTERN => &keys::IMAGE_REPOSITORY_COMPONENT_CACHE,
        keys::IMAGE_TAG_PATTERN => &keys::IMAGE_TAG_CACHE,
        _ => &keys::IMAGE_DIGEST_CACHE,
    };
    cell.get_or_init(|| regex::Regex::new(pattern).expect("image pattern compiles"))
}

/// Returns the compiled project name pattern.
pub(crate) fn get_project_name_pattern() -> &'static regex::Regex {
    &keys::PROJECT_NAME_CACHE
}

/// Returns the compiled hostname label pattern.
pub(super) fn get_hostname_label_pattern() -> &'static regex::Regex {
    &keys::HOSTNAME_LABEL_CACHE
}

/// Splits the sha256 digest off an image reference, validating its shape.
fn split_image_digest(
    reference: &str,
    label: &str,
) -> Result<(String, Option<String>), ConfigError> {
    if !reference.contains('@') {
        return Ok((reference.to_string(), None));
    }
    if reference.matches('@').count() != 1 {
        return Err(fail(format!("{label} has a malformed digest")));
    }
    let (name_part, digest_part) = reference.split_once('@').expect("one @");
    if !image_pattern(keys::IMAGE_DIGEST_PATTERN).is_match(digest_part) {
        return Err(fail(format!(
            "{label} must use a sha256 digest like `{}`",
            keys::SHA256_DIGEST_EXAMPLE
        )));
    }
    Ok((name_part.to_string(), Some(digest_part.to_string())))
}

/// Splits the tag off an image reference, rejecting unpinned tags.
fn split_image_tag(reference: &str, label: &str) -> Result<(String, Option<String>), ConfigError> {
    let last_slash = reference.rfind('/');
    let colon = reference.rfind(':');
    match colon {
        Some(colon_index) if last_slash.is_none_or(|slash| colon_index > slash) => {
            let name = reference[..colon_index].to_string();
            let tag_text = &reference[colon_index + 1..];
            if tag_text.is_empty() {
                return Err(fail(format!(
                    "{label} must include an explicit tag; \
                     untagged images are not allowed"
                )));
            }
            if tag_text == keys::LOCAL_IMAGE_TAG {
                return Err(fail(format!(
                    "{label} must not use the `:{}` tag; pin a registry image tag",
                    keys::LOCAL_IMAGE_TAG
                )));
            }
            if tag_text == keys::LATEST_IMAGE_TAG {
                return Err(fail(format!(
                    "{label} must not use the `:{}` tag; pin a registry image tag",
                    keys::LATEST_IMAGE_TAG
                )));
            }
            if !image_pattern(keys::IMAGE_TAG_PATTERN).is_match(tag_text) {
                return Err(fail(format!("{label} has invalid tag `{tag_text}`")));
            }
            Ok((name, Some(tag_text.to_string())))
        }
        _ => Ok((reference.to_string(), None)),
    }
}

/// Returns the repository path of an image name, validating every component.
fn get_image_repository(name: &str, label: &str) -> Result<String, ConfigError> {
    let repository: String = match name.split_once('/') {
        Some((first, rest)) if first_segment_is_registry(first) => {
            if !image_pattern(keys::IMAGE_REGISTRY_PATTERN).is_match(first) {
                return Err(fail(format!("{label} has invalid registry `{first}`")));
            }
            rest.to_string()
        }
        _ => name.to_string(),
    };
    if repository.is_empty() {
        return Err(fail(format!("{label} has an empty repository path")));
    }
    for component in repository.split('/') {
        if !image_pattern(keys::IMAGE_REPOSITORY_COMPONENT_PATTERN).is_match(component) {
            return Err(fail(format!(
                "{label} has invalid repository path `{repository}`"
            )));
        }
    }
    Ok(repository)
}

/// Returns true when the instance declares a forge registry.
fn instance_has_forge_registry(instance: &Value) -> bool {
    instance
        .get(keys::FORGE_KEY)
        .and_then(Value::as_object)
        .and_then(|forge| forge.get(keys::REGISTRY_KEY))
        .is_some_and(|value| !value.is_null())
}

/// Rejects malformed, unpinned or unresolved workload image references.
fn validate_workload_image(
    instance: &Value,
    image: &str,
    path: &Path,
    project: &str,
) -> Result<(), ConfigError> {
    let label = format!(
        "{}: {}: workload `{project}` image `{image}`",
        path.display(),
        keys::IMAGE_JSON_PATH
    );
    let (reference, digest) = split_image_digest(image, &label)?;
    let (name, tag) = split_image_tag(&reference, &label)?;
    if digest.is_none() && tag.is_none() {
        return Err(fail(format!(
            "{label} must include an explicit tag; untagged images are not allowed"
        )));
    }
    if name.is_empty() {
        return Err(fail(format!("{label} has an empty repository path")));
    }
    get_image_repository(&name, &label)?;
    if !image_is_registry_qualified(image) && !instance_has_forge_registry(instance) {
        return Err(fail(format!(
            "{label} is not registry-qualified and instance.yaml has no forge.registry"
        )));
    }
    Ok(())
}

/// Lists the workload files of the workloads directory in file name order.
fn get_workload_paths(directory: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    match directory.is_dir() {
        false => Err(fail(format!(
            "{}: missing workloads directory",
            directory.display()
        ))),
        true => get_workload_yaml_paths(directory),
    }
}

/// Lists the `*.yaml` entries of the workloads directory in file name order.
///
/// Entries are attempted as workloads even when they are not plain files,
/// matching Python's `Path.glob` enumeration.
fn get_workload_yaml_paths(directory: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    let entries =
        std::fs::read_dir(directory).map_err(|error| fail(format_os_error(directory, &error)))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| fail(format_os_error(directory, &error)))?;
        let path = entry.path();
        if is_yaml_path(&path) {
            paths.push(path);
        }
    }
    paths.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_default()
    });
    match paths.is_empty() {
        true => Err(fail(format!(
            "{}: no workload files found",
            directory.display()
        ))),
        false => Ok(paths),
    }
}

/// Returns true when a path names a `.yaml` entry.
fn is_yaml_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == keys::YAML_EXTENSION)
}

/// Rejects a workload whose env sets IMAGE instead of the top-level field.
fn validate_workload_env(
    env_value: &Value,
    context: &str,
    project: &str,
) -> Result<(), ConfigError> {
    if let Some(env_object) = env_value.as_object()
        && env_object.contains_key(keys::IMAGE_ENVIRONMENT_KEY)
    {
        return Err(fail(format!(
            "{context}: {}: workload `{project}` must not set \
             IMAGE in env; set the top-level `image:` field instead",
            keys::ENV_IMAGE_JSON_PATH
        )));
    }
    Ok(())
}

/// Rejects workload host and build_on references to unknown or undeployable hosts.
fn validate_workload_hosts(
    document_object: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
    context: &str,
    project: &str,
) -> Result<(String, Option<String>), ConfigError> {
    let build_on = get_optional_string_field(document_object, keys::BUILD_ON_KEY);
    let host_field = get_required_string_field(document_object, keys::HOST_KEY, context)?;
    for (field, host_id) in [
        (keys::HOST_KEY, Some(host_field.as_str())),
        (keys::BUILD_ON_KEY, build_on.as_deref()),
    ] {
        let Some(host_id) = host_id else {
            continue;
        };
        let Some(host) = hosts_by_id.get(host_id) else {
            return Err(fail(format!(
                "{context}: $.{field}: workload `{project}`.{field} \
                 references unknown host `{host_id}`"
            )));
        };
        if host.get(keys::DEPLOY_KEY).is_none_or(Value::is_null) {
            let kind = match field {
                keys::HOST_KEY => keys::HOST_KEY,
                _ => keys::BUILD_ON_HOST_LABEL,
            };
            return Err(fail(format!(
                "{context}: $.{field}: workload `{project}` {kind} \
                 `{host_id}` has no deploy configuration"
            )));
        }
    }
    Ok((host_field, build_on))
}

/// Normalizes the scrape block of one workload, when it has one.
fn parse_workload_scrape(
    document_object: &Map<String, Value>,
    context: &str,
) -> Result<Value, ConfigError> {
    match document_object.get(keys::SCRAPE_KEY) {
        Some(scrape) if !scrape.is_null() => {
            let scrape_object = get_object(scrape, context)?;
            let mut normalized = Map::new();
            normalized.insert(
                keys::JOB_KEY.to_string(),
                get_field(scrape_object, keys::JOB_KEY, context)?.clone(),
            );
            normalized.insert(
                keys::PORT_KEY.to_string(),
                get_field(scrape_object, keys::PORT_KEY, context)?.clone(),
            );
            normalized.insert(
                keys::LABELS_KEY.to_string(),
                get_labels_object_value(scrape_object),
            );
            Ok(Value::Object(normalized))
        }
        _ => Ok(Value::Null),
    }
}

/// The normalized field values written back into one workload document.
struct WorkloadFieldValues {
    env_value: Value,
    image: Option<String>,
    build_on: Option<String>,
    scrape_value: Value,
}

/// Writes the normalized fields back into one workload document.
fn normalize_workload_document(
    document: &mut Value,
    document_object: &Map<String, Value>,
    context: &str,
    values: WorkloadFieldValues,
) -> Result<(), ConfigError> {
    let object = get_object_mut(document, context)?;
    object.remove(keys::FORMAT_KEY);
    object.insert(
        keys::BUILD_ON_KEY.to_string(),
        values.build_on.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        keys::IMAGE_KEY.to_string(),
        values.image.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        keys::MODE_KEY.to_string(),
        document_object
            .get(keys::MODE_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::WORKLOAD_MODE_PIPELINE.to_string())),
    );
    object.insert(
        keys::REASON_KEY.to_string(),
        document_object
            .get(keys::REASON_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    object.insert(
        keys::WORKFLOW_KEY.to_string(),
        document_object
            .get(keys::WORKFLOW_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    object.insert(keys::ENV_KEY.to_string(), values.env_value);
    object.insert(keys::SCRAPE_KEY.to_string(), values.scrape_value);
    Ok(())
}

/// Loads and normalizes one workload file under its project name.
fn load_workload(
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    instance: &Value,
    project_pattern: &regex::Regex,
) -> Result<(String, Value), ConfigError> {
    let project = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !project_pattern.is_match(&project) {
        return Err(fail(format!(
            "{}: workload file `{}` must be a lowercase identifier",
            path.display(),
            path.file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default()
        )));
    }
    let mut document = load_checked_document(path, keys::SCHEMA_WORKLOAD)?;
    let context = path.display().to_string();
    let env_value = document
        .get(keys::ENV_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    validate_workload_env(&env_value, &context, &project)?;
    let image = get_optional_string_field(get_object(&document, &context)?, keys::IMAGE_KEY);
    if let Some(image_text) = &image {
        validate_workload_image(instance, image_text, path, &project)?;
    }
    let document_object = get_object(&document.clone(), &context)?.clone();
    let (_host_field, build_on) =
        validate_workload_hosts(&document_object, hosts_by_id, &context, &project)?;
    let scrape_value = parse_workload_scrape(&document_object, &context)?;
    normalize_workload_document(
        &mut document,
        &document_object,
        &context,
        WorkloadFieldValues {
            env_value,
            image,
            build_on,
            scrape_value,
        },
    )?;
    Ok((project, document))
}

/// Loads, validates and normalizes `config/workloads/*.yaml`.
pub(super) fn load_workloads(
    config_directory: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    instance: &Value,
) -> Result<BTreeMap<String, Value>, ConfigError> {
    let directory = config_directory.join(keys::WORKLOADS_DIRECTORY);
    let paths = get_workload_paths(&directory)?;
    let project_pattern = get_project_name_pattern();
    let mut workloads = BTreeMap::new();
    for path in paths {
        let (project, document) = load_workload(&path, hosts_by_id, instance, project_pattern)?;
        workloads.insert(project, document);
    }
    Ok(workloads)
}
