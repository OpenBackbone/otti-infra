//! Workload render emitters: `.env`, Compose overrides and observability.
//!
//! Ported from otti-platform `platform/render/render_workloads.py`
//! (Apache-2.0): same artifacts, same bytes, same errors.

use crate::config::{Config, YamlValue, get_route_documents, image_is_registry_qualified};
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::otti_client::convert_json_value_to_text;
use crate::render_emitters::{
    RenderedOutputs, build_route_label_key, get_string_field, route_via_chain,
};
use crate::render_ingress::{build_compose_override, build_object};
use crate::text::build_templated_text;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub use crate::render_emitters::yaml_document_text;

/// Returns a required host address, failing with the Python message.
pub fn require_address(
    host: &Value,
    address_key: &str,
    purpose: &str,
) -> Result<String, ConfigError> {
    match host
        .get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .and_then(|addresses| addresses.get(address_key))
    {
        Some(value) => Ok(value.as_str().unwrap_or_default().to_string()),
        None => Err(fail(build_templated_text(
            keys::REQUIRE_ADDRESS_MESSAGE,
            &[
                ("{purpose}", purpose),
                ("{host}", &get_string_field(host, keys::ID_KEY)),
                ("{address}", address_key),
            ],
        ))),
    }
}

/// Returns the host document running one workload project.
pub fn workload_host(config: &Config, project: &str) -> Result<Value, ConfigError> {
    match config.workloads.get(project) {
        None => Err(fail(build_templated_text(
            keys::MISSING_WORKLOAD_MESSAGE,
            &[("{project}", project)],
        ))),
        Some(workload) => {
            Ok(config.hosts_by_id[&get_string_field(workload, keys::HOST_KEY)].clone())
        }
    }
}

/// Returns whether one route matches a name, compose project or workload project.
fn route_matches_key(route: &Value, key: &str) -> bool {
    if get_string_field(route, keys::NAME_KEY) == key {
        return true;
    }
    if let Some(compose) = get_present_field(route, keys::COMPOSE_KEY)
        && get_string_field(compose, keys::PROJECT_KEY) == key
    {
        return true;
    }
    if let Some(workload) = get_present_field(route, keys::WORKLOAD_KEY) {
        return get_string_field(workload, keys::PROJECT_KEY) == key;
    }
    false
}

/// Returns a non-null field of one document, when present.
fn get_present_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|field| !field.is_null())
}

/// Returns the route document named by a workload env reference key.
pub fn find_route(config: &Config, key: &str) -> Result<Value, ConfigError> {
    match &config.routes {
        None => Err(fail(build_templated_text(
            keys::MISSING_ROUTE_NOT_CONFIGURED_MESSAGE,
            &[("{key}", key)],
        ))),
        Some(routes) => {
            for route in get_route_documents(routes) {
                if route_matches_key(route, key) {
                    return Ok(route.clone());
                }
            }
            Err(fail(build_templated_text(
                keys::MISSING_ROUTE_MESSAGE,
                &[("{}", key)],
            )))
        }
    }
}

/// Returns the hostname of the route named by a workload env reference key.
pub fn route_hostname(config: &Config, key: &str) -> Result<String, ConfigError> {
    Ok(get_string_field(
        &find_route(config, key)?,
        keys::HOSTNAME_KEY,
    ))
}

/// Returns the host document running the observability workload.
pub fn observability_host(config: &Config) -> Result<Value, ConfigError> {
    if config.workloads.contains_key(keys::OBSERVABILITY_PROJECT) {
        return workload_host(config, keys::OBSERVABILITY_PROJECT);
    }
    let host_id = config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(|roles| roles.get(keys::OBSERVABILITY_PROJECT))
        .and_then(Value::as_str);
    match host_id {
        Some(host_id) if config.hosts_by_id.contains_key(host_id) => {
            Ok(config.hosts_by_id[host_id].clone())
        }
        _ => Err(fail(keys::OBSERVABILITY_HOST_MESSAGE)),
    }
}

/// Returns the configured zone, failing with the Python message.
pub fn require_zone(config: &Config, purpose: &str) -> Result<String, ConfigError> {
    match config.instance.get(keys::ZONE_KEY).and_then(Value::as_str) {
        Some(zone) => Ok(zone.to_string()),
        None => Err(fail(build_templated_text(
            keys::REQUIRE_ZONE_MESSAGE,
            &[("{purpose}", purpose), ("{zone_key}", keys::ZONE_KEY)],
        ))),
    }
}

/// Returns the host id assigned to one instance role.
pub fn require_role(config: &Config, role_key: &str, purpose: &str) -> Result<String, ConfigError> {
    let host_id = config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(|roles| roles.get(role_key))
        .and_then(Value::as_str);
    match host_id {
        Some(host_id) => Ok(host_id.to_string()),
        None => Err(fail(build_templated_text(
            keys::REQUIRE_ROLE_MESSAGE,
            &[("{purpose}", purpose), ("{role_key}", role_key)],
        ))),
    }
}

/// Fails with the shared unknown-template-reference message for one context.
fn fail_unknown_reference(context: &str) -> ConfigError {
    fail(build_templated_text(
        keys::TEMPLATE_UNKNOWN_REFERENCE_MESSAGE,
        &[("{context}", context)],
    ))
}

/// Resolves the `forge.git_base` template reference.
fn resolve_forge_git_base(config: &Config, context: &str) -> Result<String, ConfigError> {
    let git_base = config
        .instance
        .get(keys::FORGE_KEY)
        .and_then(|forge| forge.get(keys::GIT_BASE_KEY))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    match git_base {
        Some(value) => Ok(value.to_string()),
        None => Err(fail(build_templated_text(
            keys::TEMPLATE_NO_FORGE_GIT_BASE_MESSAGE,
            &[("{context}", context)],
        ))),
    }
}

/// Resolves one `{host...}` template reference.
fn resolve_host_reference(
    config: &Config,
    name: &str,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let host = match config.hosts_by_id.get(name) {
        Some(host) => host,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_HOST_MESSAGE,
                &[("{context}", context), ("{host}", name)],
            )));
        }
    };
    if field == keys::ID_KEY {
        return Ok(get_string_field(host, keys::ID_KEY));
    }
    resolve_host_address(host, field, context)
}

/// Resolves one `{workload...}` template reference.
fn resolve_workload_reference(
    config: &Config,
    name: &str,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let workload = match config.workloads.get(name) {
        Some(workload) => workload,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_WORKLOAD_MESSAGE,
                &[("{context}", context), ("{workload}", name)],
            )));
        }
    };
    if field == keys::HOST_KEY {
        return Ok(get_string_field(workload, keys::HOST_KEY));
    }
    let host_id = get_string_field(workload, keys::HOST_KEY);
    resolve_host_address(&config.hosts_by_id[host_id.as_str()], field, context)
}

/// Resolves one `{role...}` template reference.
fn resolve_role_reference(
    config: &Config,
    name: &str,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let host_id = config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(|roles| roles.get(name))
        .and_then(Value::as_str);
    let host_id = match host_id {
        Some(host_id) => host_id,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_ROLE_MESSAGE,
                &[("{context}", context), ("{role}", name)],
            )));
        }
    };
    let host = &config.hosts_by_id[host_id];
    if field == keys::ID_KEY {
        return Ok(get_string_field(host, keys::ID_KEY));
    }
    resolve_host_address(host, field, context)
}

/// Resolves one `{route...}` template reference.
fn resolve_route_reference(
    config: &Config,
    name: &str,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    if field != keys::HOSTNAME_KEY {
        return Err(fail_unknown_reference(context));
    }
    match find_route(config, name) {
        Ok(route) => Ok(get_string_field(&route, keys::HOSTNAME_KEY)),
        Err(error) => Err(fail(build_templated_text(
            keys::TEMPLATE_ERROR_MESSAGE,
            &[("{context}", context), ("{error}", &error.to_string())],
        ))),
    }
}

/// Resolves one namespaced template reference after its first dot.
fn resolve_namespaced_reference(
    config: &Config,
    namespace: &str,
    rest: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let (name, field) = match rest.rsplit_once(keys::DOT) {
        Some(pair) => pair,
        None => return Err(fail_unknown_reference(context)),
    };
    match namespace {
        keys::HOST_KEY => resolve_host_reference(config, name, field, context),
        keys::WORKLOAD_KEY => resolve_workload_reference(config, name, field, context),
        keys::TEMPLATE_ROLE_NAMESPACE => resolve_role_reference(config, name, field, context),
        keys::ROUTE_KEY => resolve_route_reference(config, name, field, context),
        _ => Err(fail_unknown_reference(context)),
    }
}

/// Resolves one `{reference}` template expression inside workload env.
pub fn resolve_template_reference(
    config: &Config,
    project: &str,
    key: &str,
    reference: &str,
) -> Result<String, ConfigError> {
    let context = build_templated_text(
        keys::TEMPLATE_REFERENCE_CONTEXT_FORMAT,
        &[
            ("{project}", project),
            ("{key}", key),
            ("{reference}", reference),
        ],
    );
    if reference == keys::ZONE_KEY {
        return require_zone(config, &context);
    }
    if reference == keys::FORGE_GIT_BASE_REFERENCE {
        return resolve_forge_git_base(config, &context);
    }
    match reference.split_once(keys::DOT) {
        Some((namespace, rest)) => resolve_namespaced_reference(config, namespace, rest, &context),
        None => Err(fail_unknown_reference(&context)),
    }
}

/// Resolves one template host address field.
pub fn resolve_host_address(
    host: &Value,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let address_key = match field {
        keys::LAN_KEY => keys::LAN_KEY,
        keys::MESH_KEY => keys::MESH_KEY,
        keys::PUBLIC_KEY => keys::PUBLIC_KEY,
        _ => return Err(fail_unknown_reference(context)),
    };
    require_address(host, address_key, context)
}

/// Returns the compiled template-reference pattern.
fn get_template_reference_pattern() -> &'static regex::Regex {
    keys::TEMPLATE_REFERENCE_CACHE.get_or_init(|| {
        regex::Regex::new(keys::TEMPLATE_REFERENCE_PATTERN).expect("template pattern")
    })
}

/// Returns the compiled env-key pattern.
fn get_env_key_pattern() -> &'static regex::Regex {
    keys::ENV_KEY_CACHE
        .get_or_init(|| regex::Regex::new(keys::ENV_KEY_PATTERN).expect("env key pattern"))
}

/// Returns the compiled required-env-reference pattern.
fn get_required_env_reference_pattern() -> &'static regex::Regex {
    keys::REQUIRED_ENV_REFERENCE_CACHE.get_or_init(|| {
        regex::Regex::new(keys::REQUIRED_ENV_REFERENCE_PATTERN).expect("required env pattern")
    })
}

/// Expands template references in one configured env value.
pub fn expand_env_template(
    config: &Config,
    project: &str,
    key: &str,
    template: &str,
) -> Result<String, ConfigError> {
    if !template.contains('{') && !template.contains('}') {
        return Ok(template.to_string());
    }
    let pattern = get_template_reference_pattern();
    let mut expanded = String::new();
    let mut last_end = 0;
    for captures in pattern.captures_iter(template) {
        let whole = captures.get(0).expect("template reference match");
        expanded.push_str(&template[last_end..whole.start()]);
        let reference = captures.get(1).expect("template reference group").as_str();
        expanded.push_str(&resolve_template_reference(
            config, project, key, reference,
        )?);
        last_end = whole.end();
    }
    expanded.push_str(&template[last_end..]);
    if expanded.contains('{') || expanded.contains('}') {
        return Err(fail(build_templated_text(
            keys::MALFORMED_TEMPLATE_MESSAGE,
            &[
                ("{project}", project),
                ("{key}", key),
                ("{template}", template),
            ],
        )));
    }
    Ok(expanded)
}

/// Resolves the ingress edge host's mesh address for one env key.
fn resolve_ingress_edge_ip(config: &Config, key: &str) -> Result<String, ConfigError> {
    let edge_host_id = require_role(config, keys::ROLE_INGRESS_EDGE, key)?;
    let edge_host = &config.hosts_by_id[edge_host_id.as_str()];
    require_address(edge_host, keys::MESH_KEY, key)
}

/// Resolves the Gitea workload's host id for one env key.
fn resolve_gitea_host(config: &Config, key: &str) -> Result<String, ConfigError> {
    match config.workloads.get(keys::GITEA_PROJECT) {
        Some(workload) => Ok(get_string_field(workload, keys::HOST_KEY)),
        None => Err(fail(build_templated_text(
            keys::MISSING_WORKLOAD_FOR_KEY_MESSAGE,
            &[("{key}", key), ("{project}", keys::GITEA_PROJECT)],
        ))),
    }
}

/// Resolves one observability base URL env value from its URL template.
fn resolve_observability_url(
    config: &Config,
    key: &str,
    url_format: &str,
) -> Result<String, ConfigError> {
    let observability = observability_host(config)?;
    let ip = require_address(&observability, keys::LAN_KEY, key)?;
    Ok(build_templated_text(url_format, &[("{ip}", &ip)]))
}

/// Derives one generic built-in workload environment value.
pub fn builtin_env_value(
    config: &Config,
    project: &str,
    key: &str,
) -> Result<Option<String>, ConfigError> {
    let host = workload_host(config, project)?;
    match key {
        keys::ENV_HOST_LAN_IP => Ok(Some(require_address(&host, keys::LAN_KEY, key)?)),
        keys::ENV_HOST_MESH_IP => Ok(Some(require_address(&host, keys::MESH_KEY, key)?)),
        keys::ENV_ZONE => Ok(Some(require_zone(config, key)?)),
        keys::ENV_PORTAL_HOST => Ok(Some(build_templated_text(
            keys::PORTAL_HOST_FORMAT,
            &[("{zone}", &require_zone(config, key)?)],
        ))),
        keys::ENV_INGRESS_EDGE_HOST => {
            Ok(Some(require_role(config, keys::ROLE_INGRESS_EDGE, key)?))
        }
        keys::ENV_INGRESS_EDGE_IP => Ok(Some(resolve_ingress_edge_ip(config, key)?)),
        keys::ENV_OTTI_SERVER_HOST => Ok(Some(require_role(config, keys::ROLE_OTTI_SERVER, key)?)),
        keys::ENV_OBSERVABILITY_HOST => Ok(Some(get_string_field(
            &observability_host(config)?,
            keys::ID_KEY,
        ))),
        keys::ENV_GITEA_HOST => Ok(Some(resolve_gitea_host(config, key)?)),
        keys::ENV_PROMETHEUS_URL => Ok(Some(resolve_observability_url(
            config,
            key,
            keys::PROMETHEUS_URL_FORMAT,
        )?)),
        keys::ENV_LOKI_URL => Ok(Some(resolve_observability_url(
            config,
            key,
            keys::LOKI_URL_FORMAT,
        )?)),
        keys::ENV_GITEA_ROOT_URL => Ok(Some(build_templated_text(
            keys::GITEA_ROOT_URL_FORMAT,
            &[("{host}", &route_hostname(config, keys::GITEA_PROJECT)?)],
        ))),
        keys::ENV_GITEA_DOMAIN => Ok(Some(route_hostname(config, keys::GITEA_PROJECT)?)),
        keys::ENV_VAULT_DOMAIN => Ok(Some(route_hostname(config, keys::VAULTWARDEN_PROJECT)?)),
        keys::ENV_GRAFANA_URL | keys::ENV_GRAFANA_ROOT_URL => Ok(Some(build_templated_text(
            keys::GRAFANA_URL_FORMAT,
            &[("{host}", &route_hostname(config, keys::GRAFANA_KEY)?)],
        ))),
        keys::ENV_GRAFANA_DOMAIN => Ok(Some(route_hostname(config, keys::GRAFANA_KEY)?)),
        _ => Ok(None),
    }
}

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

/// Loads one workload's blueprint directory and manifest JSON object.
fn load_manifest_tree(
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

/// Loads a workload's blueprint directory and optional `service.yaml`.
///
/// Generic blueprints resolve from `<repository_root>/platform/blueprints`
/// after the configured blueprint overlay directories.
pub fn blueprint_service(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Option<(PathBuf, Value)>, ConfigError> {
    load_manifest_tree(config, repository_root, project)
}

/// Returns and validates optional `service.yaml` env templates.
pub fn blueprint_env_values(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Map<String, Value>, ConfigError> {
    let Some((directory, document)) = load_manifest_tree(config, repository_root, project)? else {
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
    let Some((directory, document)) = load_manifest_tree(config, repository_root, project)? else {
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

/// Returns one mapping field cloned, empty when absent or not a mapping.
fn get_mapping_clone(value: &Value, key: &str) -> Map<String, Value> {
    value
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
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
    let text = match std::fs::read_to_string(&compose_path) {
        Ok(text) => text,
        Err(error) => {
            return Err(fail(build_templated_text(
                keys::PATH_ERROR_MESSAGE,
                &[
                    ("{path}", &compose_path.display().to_string()),
                    ("{error}", &error.to_string()),
                ],
            )));
        }
    };
    let pattern = get_required_env_reference_pattern();
    let mut required_keys = BTreeSet::new();
    for captures in pattern.captures_iter(&text) {
        if let Some(key) = captures.get(1) {
            required_keys.insert(key.as_str().to_string());
        }
    }
    Ok(required_keys)
}

/// Resolves one workload env key from workload env, blueprint env or builtins.
fn resolve_workload_env_key(
    config: &Config,
    project: &str,
    key: &str,
    blueprint_env: &Map<String, Value>,
    workload_env: &Map<String, Value>,
) -> Result<Option<String>, ConfigError> {
    if let Some(value) = workload_env.get(key) {
        return Ok(Some(expand_env_template(
            config,
            project,
            key,
            value.as_str().unwrap_or_default(),
        )?));
    }
    if let Some(value) = blueprint_env.get(key) {
        return Ok(Some(expand_env_template(
            config,
            project,
            key,
            value.as_str().unwrap_or_default(),
        )?));
    }
    builtin_env_value(config, project, key)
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
        if let Some(value) =
            resolve_workload_env_key(config, project, key, blueprint_env, workload_env)?
        {
            values.insert(key.clone(), value);
        }
    }
    for key in blueprint_env.keys() {
        if values.contains_key(key) {
            continue;
        }
        if let Some(value) =
            resolve_workload_env_key(config, project, key, blueprint_env, workload_env)?
        {
            values.insert(key.clone(), value);
        }
    }
    for key in workload_env.keys() {
        if let Some(value) =
            resolve_workload_env_key(config, project, key, blueprint_env, workload_env)?
        {
            values.insert(key.clone(), value);
        }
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
    let workload_env = get_mapping_clone(&workload, keys::ENV_KEY);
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

/// Chooses the Otti route label alias for one route.
pub fn route_label_alias(route: &Value) -> Result<String, ConfigError> {
    if get_present_field(route, keys::LABEL_KEY).is_some() {
        return Ok(get_string_field(route, keys::LABEL_KEY));
    }
    if get_present_field(route, keys::NAME_KEY).is_some() {
        return Ok(get_string_field(route, keys::NAME_KEY));
    }
    if get_present_field(route, keys::COMPOSE_KEY).is_some() {
        let hostname = get_string_field(route, keys::HOSTNAME_KEY);
        return Ok(hostname
            .split(keys::DOT)
            .next()
            .unwrap_or_default()
            .to_string());
    }
    Err(fail(build_templated_text(
        keys::ROUTE_NO_LABEL_ALIAS_MESSAGE,
        &[("{hostname}", &get_string_field(route, keys::HOSTNAME_KEY))],
    )))
}

/// Returns the Otti route note for one route.
pub fn route_note(route: &Value) -> String {
    if get_present_field(route, keys::NOTE_KEY).is_some() {
        return get_string_field(route, keys::NOTE_KEY);
    }
    if get_string_field(route, keys::ACCESS_KEY) == keys::ACCESS_NATIVE {
        return format!(
            "{}{}",
            keys::ROUTE_NOTE_PREFIX,
            get_string_field(route, keys::NATIVE_REASON_KEY)
        );
    }
    keys::ROUTE_NOTE_BROWSER_MFA.to_string()
}

/// Returns the Compose project and service a route targets, when any.
pub fn route_workload_target(route: &Value) -> Option<(String, String)> {
    if let Some(compose) = get_present_field(route, keys::COMPOSE_KEY) {
        return Some((
            get_string_field(compose, keys::PROJECT_KEY),
            get_string_field(compose, keys::SERVICE_KEY),
        ));
    }
    if let Some(workload) = get_present_field(route, keys::WORKLOAD_KEY) {
        return Some((
            get_string_field(workload, keys::PROJECT_KEY),
            get_string_field(workload, keys::SERVICE_KEY),
        ));
    }
    None
}

/// Merges labels for one service in a workload Compose override.
pub fn add_label_group(
    services: &mut Map<String, Value>,
    service_name: &str,
    labels: &Map<String, Value>,
) {
    let target = services
        .entry(service_name.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(target_object) = target.as_object_mut() {
        for (key, value) in labels {
            target_object.insert(key.clone(), value.clone());
        }
    }
}

/// Returns every configured route document, empty when routes are absent.
fn get_configured_routes(config: &Config) -> Vec<Value> {
    match &config.routes {
        Some(routes) => get_route_documents(routes).to_vec(),
        None => Vec::new(),
    }
}

/// Appends one route's Otti labels to its target service override.
fn append_route_override_labels(
    config: &Config,
    route: &Value,
    project: &str,
    services: &mut Map<String, Value>,
    compose_route_project: &mut bool,
) -> Result<(), ConfigError> {
    let target = match route_workload_target(route) {
        Some(target) => target,
        None => return Ok(()),
    };
    if target.0 != project {
        return Ok(());
    }
    let alias = route_label_alias(route)?;
    let mut labels = Map::new();
    labels.insert(
        build_route_label_key(&alias, keys::HOST_KEY),
        Value::String(get_string_field(route, keys::HOSTNAME_KEY)),
    );
    labels.insert(
        build_route_label_key(&alias, keys::VIA_KEY),
        Value::String(route_via_chain(config, route)),
    );
    labels.insert(
        build_route_label_key(&alias, keys::NOTE_KEY),
        Value::String(route_note(route)),
    );
    add_label_group(services, &target.1, &labels);
    if let Some(compose) = get_present_field(route, keys::COMPOSE_KEY)
        && get_string_field(compose, keys::PROJECT_KEY) == project
    {
        *compose_route_project = true;
    }
    Ok(())
}

/// Appends the Traefik Compose override labels of one project.
fn append_traefik_override_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
) -> Result<(), ConfigError> {
    let document = build_compose_override(config, project)?;
    let traefik_services = match document.get(keys::SERVICES_KEY).and_then(Value::as_object) {
        Some(services) => services.clone(),
        None => return Ok(()),
    };
    for (service_name, service_spec) in &traefik_services {
        if let Some(labels) = service_spec
            .get(keys::LABELS_KEY)
            .and_then(Value::as_object)
        {
            add_label_group(services, service_name, labels);
        }
    }
    Ok(())
}

/// Appends the Otti server mesh URL label and port mapping of its project.
fn append_otti_server_mesh_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
    service_ports: &mut BTreeMap<String, Vec<String>>,
) -> Result<(), ConfigError> {
    if project != keys::OTTI_SERVER_PROJECT {
        return Ok(());
    }
    let host = workload_host(config, project)?;
    let mesh_ip = match host
        .get(keys::ADDRESSES_KEY)
        .and_then(|addresses| addresses.get(keys::MESH_KEY))
        .and_then(Value::as_str)
    {
        Some(mesh_ip) => mesh_ip.to_string(),
        None => return Ok(()),
    };
    let port = keys::OTTI_SERVER_PORT.to_string();
    let mut labels = Map::new();
    labels.insert(
        keys::OTTI_SERVER_MESH_URL_LABEL.to_string(),
        Value::String(build_templated_text(
            keys::OTTI_SERVER_MESH_URL_FORMAT,
            &[("{mesh_ip}", &mesh_ip), ("{port}", &port)],
        )),
    );
    add_label_group(services, keys::OTTI_SERVER_PROJECT, &labels);
    service_ports.insert(
        keys::OTTI_SERVER_PROJECT.to_string(),
        vec![build_templated_text(
            keys::OTTI_SERVER_PORT_MAPPING_FORMAT,
            &[("{mesh_ip}", &mesh_ip), ("{port}", &port)],
        )],
    );
    Ok(())
}

/// Returns whether one host runs the Docker Alloy collector.
fn is_docker_alloy_host(host: &Value) -> bool {
    match get_present_field(host, keys::MONITORING_KEY) {
        Some(monitoring) => {
            monitoring
                .get(keys::MONITORING_ALLOY_KEY)
                .and_then(Value::as_str)
                == Some(keys::ALLOY_DOCKER)
        }
        None => false,
    }
}

/// Appends one service's Alloy dependency labels for every Docker host.
fn append_alloy_dependency_labels(
    services: &mut Map<String, Value>,
    docker_hosts: &[String],
    service_name: &str,
    note: &str,
) {
    let mut labels = Map::new();
    for host_id in docker_hosts {
        labels.insert(
            build_templated_text(
                keys::ALLOY_DEPENDENCY_KEY_FORMAT,
                &[("{host}", host_id), ("{part}", keys::TARGET_KEY)],
            ),
            Value::String(build_templated_text(
                keys::ALLOY_TARGET_FORMAT,
                &[("{host}", host_id)],
            )),
        );
        labels.insert(
            build_templated_text(
                keys::ALLOY_DEPENDENCY_KEY_FORMAT,
                &[("{host}", host_id), ("{part}", keys::NOTE_KEY)],
            ),
            Value::String(note.to_string()),
        );
    }
    add_label_group(services, service_name, &labels);
}

/// Appends the Alloy dependency labels of the observability project.
fn append_observability_alloy_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
) {
    if project != keys::OBSERVABILITY_PROJECT {
        return;
    }
    let docker_hosts: Vec<String> = config
        .hosts
        .iter()
        .filter(|host| is_docker_alloy_host(host))
        .map(|host| get_string_field(host, keys::ID_KEY))
        .collect();
    if docker_hosts.is_empty() {
        return;
    }
    append_alloy_dependency_labels(
        services,
        &docker_hosts,
        keys::LOKI_JOB_NAME,
        keys::ALLOY_LOKI_NOTE,
    );
    append_alloy_dependency_labels(
        services,
        &docker_hosts,
        keys::PROMETHEUS_JOB_NAME,
        keys::ALLOY_PROMETHEUS_NOTE,
    );
}

/// Builds the final Compose override document from merged service specs.
fn build_override_document(
    services: &Map<String, Value>,
    service_ports: &BTreeMap<String, Vec<String>>,
) -> Option<Value> {
    let service_names: BTreeSet<&String> = services.keys().chain(service_ports.keys()).collect();
    if service_names.is_empty() {
        return None;
    }
    let mut override_services = Map::new();
    for service_name in service_names {
        let mut spec = Map::new();
        if let Some(labels) = services.get(service_name) {
            spec.insert(keys::LABELS_KEY.to_string(), labels.clone());
        }
        if let Some(ports) = service_ports.get(service_name) {
            spec.insert(
                keys::PORTS_KEY.to_string(),
                Value::Array(
                    ports
                        .iter()
                        .map(|port| Value::String(port.clone()))
                        .collect(),
                ),
            );
        }
        override_services.insert(service_name.clone(), Value::Object(spec));
    }
    Some(build_object(vec![(
        keys::SERVICES_KEY,
        Value::Object(override_services),
    )]))
}

/// Builds one workload's dynamic Otti route, alloy and optional mesh override.
pub fn build_workload_override_dict(
    config: &Config,
    project: &str,
) -> Result<Option<Value>, ConfigError> {
    let mut services = Map::new();
    let mut service_ports = BTreeMap::new();
    let mut compose_route_project = false;
    for route in get_configured_routes(config) {
        append_route_override_labels(
            config,
            &route,
            project,
            &mut services,
            &mut compose_route_project,
        )?;
    }
    if compose_route_project {
        append_traefik_override_labels(config, project, &mut services)?;
    }
    append_otti_server_mesh_labels(config, project, &mut services, &mut service_ports)?;
    append_observability_alloy_labels(config, project, &mut services);
    Ok(build_override_document(&services, &service_ports))
}

/// Builds one blackbox relabel rule in Python document order.
fn build_relabel_rule(
    source_labels: Option<&[&str]>,
    target_label: &str,
    replacement: Option<&str>,
) -> Value {
    let mut entries: Vec<(&str, Value)> = Vec::new();
    if let Some(source_labels) = source_labels {
        entries.push((
            keys::SOURCE_LABELS_KEY,
            Value::Array(
                source_labels
                    .iter()
                    .map(|label| Value::String(label.to_string()))
                    .collect(),
            ),
        ));
    }
    entries.push((
        keys::TARGET_LABEL_KEY,
        Value::String(target_label.to_string()),
    ));
    if let Some(replacement) = replacement {
        entries.push((
            keys::REPLACEMENT_KEY,
            Value::String(replacement.to_string()),
        ));
    }
    build_object(entries)
}

/// Builds the blackbox exporter's relabel rules.
fn build_blackbox_relabel_configs() -> Vec<Value> {
    vec![
        build_relabel_rule(
            Some(&[keys::BLACKBOX_ADDRESS_LABEL]),
            keys::PARAM_TARGET_LABEL,
            None,
        ),
        build_relabel_rule(Some(&[keys::MODULE_KEY]), keys::PARAM_MODULE_LABEL, None),
        build_relabel_rule(
            Some(&[keys::PARAM_TARGET_LABEL]),
            keys::SCHEMA_INSTANCE,
            None,
        ),
        build_relabel_rule(
            None,
            keys::BLACKBOX_ADDRESS_LABEL,
            Some(keys::BLACKBOX_REPLACEMENT),
        ),
    ]
}

/// Builds the blackbox scrape job.
fn build_blackbox_job() -> Value {
    build_object(vec![
        (
            keys::JOB_NAME_KEY,
            Value::String(keys::BLACKBOX_JOB_NAME.to_string()),
        ),
        (
            keys::METRICS_PATH_KEY,
            Value::String(keys::PROBE_METRICS_PATH.to_string()),
        ),
        (
            keys::SCRAPE_INTERVAL_KEY,
            Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
        ),
        (
            keys::FILE_SD_CONFIGS_KEY,
            Value::Array(vec![build_object(vec![(
                keys::FILES_KEY,
                Value::Array(vec![Value::String(
                    keys::PROMETHEUS_TARGETS_FILE.to_string(),
                )]),
            )])]),
        ),
        (
            keys::RELABEL_CONFIGS_KEY,
            Value::Array(build_blackbox_relabel_configs()),
        ),
    ])
}

/// Builds one Prometheus job with a single static target.
fn build_static_config_job(job_name: &str, target: &str) -> Value {
    build_object(vec![
        (keys::JOB_NAME_KEY, Value::String(job_name.to_string())),
        (
            keys::STATIC_CONFIGS_KEY,
            Value::Array(vec![build_object(vec![(
                keys::TARGETS_KEY,
                Value::Array(vec![Value::String(target.to_string())]),
            )])]),
        ),
    ])
}

/// Appends the node-exporter job when any host publishes one.
fn append_unix_job(config: &Config, jobs: &mut Vec<Value>) -> Result<(), ConfigError> {
    let mut unix_targets = Vec::new();
    for host in &config.hosts {
        let monitoring = match get_present_field(host, keys::MONITORING_KEY) {
            Some(monitoring) => monitoring,
            None => continue,
        };
        let job_host = match monitoring
            .get(keys::NODE_EXPORTER_JOB_HOST_KEY)
            .and_then(Value::as_str)
        {
            Some(job_host) => job_host.to_string(),
            None => continue,
        };
        let ip = require_address(host, keys::LAN_KEY, keys::NODE_EXPORTER_JOB_HOST_KEY)?;
        unix_targets.push(build_object(vec![
            (
                keys::TARGETS_KEY,
                Value::Array(vec![Value::String(build_templated_text(
                    keys::NODE_EXPORTER_TARGET_FORMAT,
                    &[("{ip}", &ip)],
                ))]),
            ),
            (
                keys::LABELS_KEY,
                build_object(vec![(keys::HOST_KEY, Value::String(job_host))]),
            ),
        ]));
    }
    if !unix_targets.is_empty() {
        jobs.push(build_object(vec![
            (
                keys::JOB_NAME_KEY,
                Value::String(keys::UNIX_JOB_NAME.to_string()),
            ),
            (keys::STATIC_CONFIGS_KEY, Value::Array(unix_targets)),
        ]));
    }
    Ok(())
}

/// Returns one scrape port as plain text.
fn get_port_text(scrape: &Value) -> String {
    match scrape.get(keys::PORT_KEY) {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

/// Builds one workload scrape job.
fn build_workload_scrape_job(
    config: &Config,
    project: &str,
    scrape: &Value,
) -> Result<Value, ConfigError> {
    let scrape_host = workload_host(config, project)?;
    let purpose = build_templated_text(keys::SCRAPE_PURPOSE_FORMAT, &[("{project}", project)]);
    let ip = require_address(&scrape_host, keys::LAN_KEY, &purpose)?;
    let target = build_templated_text(
        keys::SCRAPE_TARGET_FORMAT,
        &[("{ip}", &ip), ("{port}", &get_port_text(scrape))],
    );
    let mut static_config = Map::new();
    static_config.insert(
        keys::TARGETS_KEY.to_string(),
        Value::Array(vec![Value::String(target)]),
    );
    if let Some(labels) = scrape.get(keys::LABELS_KEY).and_then(Value::as_object)
        && !labels.is_empty()
    {
        static_config.insert(keys::LABELS_KEY.to_string(), Value::Object(labels.clone()));
    }
    Ok(build_object(vec![
        (
            keys::JOB_NAME_KEY,
            Value::String(get_string_field(scrape, keys::JOB_KEY)),
        ),
        (
            keys::STATIC_CONFIGS_KEY,
            Value::Array(vec![Value::Object(static_config)]),
        ),
    ]))
}

/// Appends one scrape job per pipeline workload declaring one.
fn append_workload_scrape_jobs(config: &Config, jobs: &mut Vec<Value>) -> Result<(), ConfigError> {
    for (project, workload) in &config.workloads {
        let scrape = match get_present_field(workload, keys::SCRAPE_KEY) {
            Some(scrape) => scrape.clone(),
            None => continue,
        };
        let mode = workload
            .get(keys::MODE_KEY)
            .and_then(Value::as_str)
            .unwrap_or(keys::WORKLOAD_MODE_PIPELINE);
        if mode != keys::WORKLOAD_MODE_PIPELINE {
            continue;
        }
        jobs.push(build_workload_scrape_job(config, project, &scrape)?);
    }
    Ok(())
}

/// Builds the Prometheus configuration document from its scrape jobs.
fn build_prometheus_document(jobs: Vec<Value>) -> Value {
    build_object(vec![
        (
            keys::GLOBAL_KEY,
            build_object(vec![
                (
                    keys::SCRAPE_INTERVAL_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
                ),
                (
                    keys::SCRAPE_TIMEOUT_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_TIMEOUT.to_string()),
                ),
                (
                    keys::EVALUATION_INTERVAL_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
                ),
            ]),
        ),
        (
            keys::RULE_FILES_KEY,
            Value::Array(vec![Value::String(keys::PROMETHEUS_RULES_FILE.to_string())]),
        ),
        (keys::SCRAPE_CONFIGS_KEY, Value::Array(jobs)),
    ])
}

/// Renders the clean Prometheus configuration for the observability project.
pub fn render_observability_prometheus(config: &Config) -> Result<String, ConfigError> {
    let mut jobs = vec![
        build_blackbox_job(),
        build_static_config_job(keys::PROMETHEUS_JOB_NAME, keys::LOCALHOST_PROMETHEUS_TARGET),
        build_static_config_job(keys::LOKI_JOB_NAME, keys::LOKI_PROMETHEUS_TARGET),
        build_static_config_job(keys::GRAFANA_KEY, keys::GRAFANA_PROMETHEUS_TARGET),
    ];
    append_unix_job(config, &mut jobs)?;
    append_workload_scrape_jobs(config, &mut jobs)?;
    yaml_document_text(&build_prometheus_document(jobs))
}

/// Renders the edge `public.alloy` scrape config from its template.
pub fn render_public_alloy(config: &Config, repository_root: &Path) -> Result<String, ConfigError> {
    let template_path = repository_root.join(keys::OBSERVABILITY_TEMPLATE_PATH);
    let template = match std::fs::read_to_string(&template_path) {
        Ok(template) => template,
        Err(error) => {
            return Err(fail(build_templated_text(
                keys::PATH_ERROR_MESSAGE,
                &[
                    ("{path}", &template_path.display().to_string()),
                    ("{error}", &error.to_string()),
                ],
            )));
        }
    };
    let domain = match config
        .instance
        .get(keys::PUBLIC_DOMAIN_KEY)
        .and_then(Value::as_str)
    {
        Some(domain) => domain.to_string(),
        None => require_zone(config, keys::OUTPUT_AGENT_PUBLIC_ALLOY)?,
    };
    let escaped_domain = domain.replace(keys::DOT, keys::ESCAPED_DOT);
    Ok(template.replace(keys::ZONE_REGEX_PLACEHOLDER, &escaped_domain))
}

/// Returns whether one instance key is present, even when null.
fn instance_has_key(config: &Config, key: &str) -> bool {
    config
        .instance
        .as_object()
        .map(|instance| instance.contains_key(key))
        .unwrap_or(false)
}

/// Renders every workload and observability-agent output.
pub fn render_workload_outputs(
    config: &Config,
    repository_root: &Path,
) -> Result<RenderedOutputs, ConfigError> {
    let mut outputs = RenderedOutputs::new();
    for (project, workload) in &config.workloads {
        if get_string_field(workload, keys::MODE_KEY) != keys::WORKLOAD_MODE_PIPELINE {
            continue;
        }
        let env_path = build_templated_text(
            keys::WORKLOAD_OUTPUT_PATH_FORMAT,
            &[
                ("{prefix}", keys::OUTPUT_WORKLOAD_PREFIX),
                ("{project}", project),
                ("{filename}", keys::OUTPUT_WORKLOAD_ENV_FILENAME),
            ],
        );
        outputs.insert(
            env_path,
            render_workload_env(config, repository_root, project)?,
        );
        if let Some(override_document) = build_workload_override_dict(config, project)? {
            let override_path = build_templated_text(
                keys::WORKLOAD_OUTPUT_PATH_FORMAT,
                &[
                    ("{prefix}", keys::OUTPUT_WORKLOAD_PREFIX),
                    ("{project}", project),
                    ("{filename}", keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME),
                ],
            );
            outputs.insert(override_path, yaml_document_text(&override_document)?);
        }
    }
    if instance_has_key(config, keys::PUBLIC_DOMAIN_KEY) || instance_has_key(config, keys::ZONE_KEY)
    {
        outputs.insert(
            keys::OUTPUT_AGENT_PUBLIC_ALLOY.to_string(),
            render_public_alloy(config, repository_root)?,
        );
    }
    if config.workloads.contains_key(keys::OBSERVABILITY_PROJECT) {
        outputs.insert(
            keys::OUTPUT_OBSERVABILITY_PROMETHEUS.to_string(),
            render_observability_prometheus(config)?,
        );
    }
    Ok(outputs)
}
