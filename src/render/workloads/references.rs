//! Config reference resolution and env template expansion for workloads.
use crate::config::{Config, get_route_documents};
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::render::value::{get_present_field, get_string_field};
use crate::text::build_templated_text;
use serde_json::Value;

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

/// Parsed `{namespace.name.field}` template reference.
struct TemplateReference<'a> {
    config: &'a Config,
    name: &'a str,
    field: &'a str,
    context: &'a str,
}

/// Resolves an id or address field on one host document.
fn resolve_host_field(host: &Value, field: &str, context: &str) -> Result<String, ConfigError> {
    if field == keys::ID_KEY {
        return Ok(get_string_field(host, keys::ID_KEY));
    }
    resolve_host_address(host, field, context)
}

/// Resolves one `{host...}` template reference.
fn resolve_template_host_reference(
    reference: &TemplateReference<'_>,
) -> Result<String, ConfigError> {
    let host = match reference.config.hosts_by_id.get(reference.name) {
        Some(host) => host,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_HOST_MESSAGE,
                &[("{context}", reference.context), ("{host}", reference.name)],
            )));
        }
    };
    resolve_host_field(host, reference.field, reference.context)
}

/// Resolves one `{workload...}` template reference.
fn resolve_workload_reference(reference: &TemplateReference<'_>) -> Result<String, ConfigError> {
    let workload = match reference.config.workloads.get(reference.name) {
        Some(workload) => workload,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_WORKLOAD_MESSAGE,
                &[
                    ("{context}", reference.context),
                    ("{workload}", reference.name),
                ],
            )));
        }
    };
    if reference.field == keys::HOST_KEY {
        return Ok(get_string_field(workload, keys::HOST_KEY));
    }
    let host_id = get_string_field(workload, keys::HOST_KEY);
    resolve_host_address(
        &reference.config.hosts_by_id[host_id.as_str()],
        reference.field,
        reference.context,
    )
}

/// Resolves one `{role...}` template reference.
fn resolve_role_reference(reference: &TemplateReference<'_>) -> Result<String, ConfigError> {
    let host_id = reference
        .config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(|roles| roles.get(reference.name))
        .and_then(Value::as_str);
    let host_id = match host_id {
        Some(host_id) => host_id,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_ROLE_MESSAGE,
                &[("{context}", reference.context), ("{role}", reference.name)],
            )));
        }
    };
    let host = &reference.config.hosts_by_id[host_id];
    resolve_host_field(host, reference.field, reference.context)
}

/// Resolves one `{route...}` template reference.
fn resolve_route_reference(reference: &TemplateReference<'_>) -> Result<String, ConfigError> {
    if reference.field != keys::HOSTNAME_KEY {
        return Err(fail_unknown_reference(reference.context));
    }
    match find_route(reference.config, reference.name) {
        Ok(route) => Ok(get_string_field(&route, keys::HOSTNAME_KEY)),
        Err(error) => Err(fail(build_templated_text(
            keys::TEMPLATE_ERROR_MESSAGE,
            &[
                ("{context}", reference.context),
                ("{error}", &error.to_string()),
            ],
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
    let reference = TemplateReference {
        config,
        name,
        field,
        context,
    };
    match namespace {
        keys::HOST_KEY => resolve_template_host_reference(&reference),
        keys::WORKLOAD_KEY => resolve_workload_reference(&reference),
        keys::TEMPLATE_ROLE_NAMESPACE => resolve_role_reference(&reference),
        keys::ROUTE_KEY => resolve_route_reference(&reference),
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
pub(super) fn get_env_key_pattern() -> &'static regex::Regex {
    keys::ENV_KEY_CACHE
        .get_or_init(|| regex::Regex::new(keys::ENV_KEY_PATTERN).expect("env key pattern"))
}

/// Returns the compiled required-env-reference pattern.
pub(super) fn get_required_env_reference_pattern() -> &'static regex::Regex {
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
