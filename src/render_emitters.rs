//! Core render emitters: SSH, deploy, routes, probes and the Otti agents.
//!
//! Ported from otti-platform `platform/render/render_emitters.py`
//! (Apache-2.0): same artifacts, same bytes, same errors.

use crate::config::{Config, get_optional_string_field, local_probe_target};
use crate::constant as keys;
use crate::error::{ConfigError, OutputError, RenderError, fail};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

/// Rendered artifacts keyed by repository-relative output path.
pub type RenderedOutputs = BTreeMap<String, String>;

/// Returns the selected IPv4 address of a host.
pub fn address_value(host: &Value, address_key: &str) -> String {
    get_nested_string_field(host, keys::ADDRESSES_KEY, address_key)
}

/// Returns a deploy host's `user@address` SSH target.
pub fn deploy_target(host: &Value) -> String {
    let user = get_nested_string_field(host, keys::DEPLOY_KEY, keys::USER_KEY);
    let address_key = get_nested_string_field(host, keys::DEPLOY_KEY, keys::ADDRESS_KEY);
    format!("{user}@{}", address_value(host, &address_key))
}

/// Derives a workload's sync host aliases as `[build_on, host]`, deduplicated.
pub fn sync_aliases(config: &Config, project: &str) -> Vec<String> {
    let workload = &config.workloads[project];
    let mut aliases = Vec::new();
    if let Some(build_on) = get_optional_string_field_value(workload, keys::BUILD_ON_KEY) {
        aliases.push(get_host_alias(&config.hosts_by_id[&build_on]));
    }
    let host_alias =
        get_host_alias(&config.hosts_by_id[&get_string_field(workload, keys::HOST_KEY)]);
    if !aliases.contains(&host_alias) {
        aliases.push(host_alias);
    }
    aliases
}

/// Renders the SSH client config include.
pub fn render_ssh_config(config: &Config) -> Result<String, ConfigError> {
    let mut lines = vec![keys::RENDERED_COMMENT.to_string()];
    lines.extend(
        keys::SSH_INCLUDE_COMMENT
            .iter()
            .map(|line| line.to_string()),
    );
    for host in &config.hosts {
        let Some(ssh) = get_object_field(host, keys::SSH_KEY) else {
            continue;
        };
        if ssh.is_null() {
            continue;
        }
        let ssh_object = ssh.as_object().cloned().unwrap_or_default();
        let mut names = get_string_field(host, keys::ID_KEY);
        if let Some(alias) = get_optional_string_field(&ssh_object, keys::ALIAS_KEY) {
            names = format!("{names} {alias}");
        }
        lines.push(String::new());
        lines.push(format!("{}{names}", keys::HOST_DIRECTIVE_PREFIX));
        let address_key = get_string_field(&Value::Object(ssh_object.clone()), keys::ADDRESS_KEY);
        lines.push(format!(
            "{}{}",
            keys::HOSTNAME_DIRECTIVE_PREFIX,
            address_value(host, &address_key)
        ));
        lines.push(format!(
            "{}{}",
            keys::USER_DIRECTIVE_PREFIX,
            get_string_field(&Value::Object(ssh_object.clone()), keys::USER_KEY)
        ));
        append_ssh_identity_lines(&mut lines, &ssh_object);
    }
    Ok(join_lines(&lines))
}

/// Appends the identity-file lines of one SSH host block, when configured.
fn append_ssh_identity_lines(lines: &mut Vec<String>, ssh: &Map<String, Value>) {
    if let Some(identity_file) = get_optional_string_field(ssh, keys::IDENTITY_FILE_KEY) {
        lines.push(format!(
            "{}{identity_file}",
            keys::IDENTITY_FILE_DIRECTIVE_PREFIX
        ));
        lines.push(keys::IDENTITIES_ONLY_DIRECTIVE.to_string());
    }
}

/// Renders `deploy/hosts.json`.
pub fn render_deploy_hosts_json(config: &Config) -> Result<String, ConfigError> {
    let mut entries = Map::new();
    for project in config.workloads.keys() {
        let workload = &config.workloads[project];
        let host = &config.hosts_by_id[&get_string_field(workload, keys::HOST_KEY)];
        let mut entry = Map::new();
        entry.insert(
            keys::HOSTS_KEY.to_string(),
            Value::String(sync_aliases(config, project).join(" ")),
        );
        entry.insert(
            keys::TARGET_KEY.to_string(),
            Value::String(deploy_target(host)),
        );
        entry.insert(
            keys::CHECKOUT_FIELD_KEY.to_string(),
            Value::String(get_nested_string_field(
                host,
                keys::DEPLOY_KEY,
                keys::CHECKOUT_FIELD_KEY,
            )),
        );
        entry.insert(
            keys::MODE_KEY.to_string(),
            Value::String(get_string_field(workload, keys::MODE_KEY)),
        );
        append_deploy_host_optionals(config, workload, &mut entry);
        entries.insert(project.clone(), Value::Object(entry));
    }
    Ok(format_json_document(&Value::Object(entries)))
}

/// Appends the optional build-on, reason and workflow fields of one entry.
fn append_deploy_host_optionals(config: &Config, workload: &Value, entry: &mut Map<String, Value>) {
    if let Some(build_on) = get_optional_string_field_value(workload, keys::BUILD_ON_KEY) {
        entry.insert(
            keys::BUILD_ON_KEY.to_string(),
            Value::String(get_host_alias(&config.hosts_by_id[&build_on])),
        );
    }
    insert_optional_string(workload, entry, keys::REASON_KEY);
    insert_optional_string(workload, entry, keys::WORKFLOW_KEY);
}

/// Renders `deploy/sync-hosts.tsv`.
pub fn render_deploy_sync_hosts_tsv(config: &Config) -> Result<String, ConfigError> {
    let mut lines = vec![keys::RENDERED_COMMENT.to_string()];
    for host in &config.hosts {
        if get_object_field(host, keys::DEPLOY_KEY).is_none_or(Value::is_null) {
            continue;
        }
        lines.push(
            [
                get_string_field(host, keys::ALIAS_KEY),
                deploy_target(host),
                get_nested_string_field(host, keys::DEPLOY_KEY, keys::CHECKOUT_FIELD_KEY),
            ]
            .join(keys::TSV_SEPARATOR),
        );
    }
    Ok(join_lines(&lines))
}

/// Renders `ingress/hosts.tsv`.
pub fn render_ingress_hosts_tsv(config: &Config) -> Result<String, ConfigError> {
    let mut lines = vec![keys::RENDERED_COMMENT.to_string()];
    for host in &config.hosts {
        if get_object_field(host, keys::DEPLOY_KEY).is_none_or(Value::is_null) {
            continue;
        }
        lines.push(
            [get_string_field(host, keys::ALIAS_KEY), deploy_target(host)]
                .join(keys::TSV_SEPARATOR),
        );
    }
    Ok(join_lines(&lines))
}

/// Returns the mesh address of the ingress routing host and a port.
pub fn traefik_upstream(config: &Config, port: i64) -> String {
    let routing_host = get_role_host(config, keys::ROLE_INGRESS_ROUTING);
    format!("{}:{port}", address_value(routing_host, keys::MESH_KEY))
}

/// Derives one route's upstream from its via kind and target.
pub fn route_upstream(config: &Config, route: &Value) -> Result<String, ConfigError> {
    let via = get_string_field(route, keys::VIA_KEY);
    match (
        get_optional_object_field(route, keys::COMPOSE_KEY).is_some(),
        via.as_str(),
    ) {
        (true, _) | (_, keys::VIA_TRAEFIK) => {
            return Ok(traefik_upstream(config, keys::TRAEFIK_LISTENER_PORT));
        }
        (_, keys::VIA_TRAEFIK_MANAGEMENT) => {
            return Ok(traefik_upstream(config, keys::TRAEFIK_MANAGEMENT_PORT));
        }
        _ => {}
    }
    let target = get_object_field(route, keys::TARGET_KEY)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let target_value = Value::Object(target);
    let target_host = &config.hosts_by_id[&get_string_field(&target_value, keys::HOST_KEY)];
    let port = target_value
        .get(keys::PORT_KEY)
        .cloned()
        .unwrap_or(Value::Null);
    Ok(format!(
        "{}:{port}",
        address_value(target_host, keys::MESH_KEY)
    ))
}

/// Builds a Traefik route's target URL from its target host and port.
pub fn route_target_url(config: &Config, route: &Value) -> Result<String, ConfigError> {
    let target = get_object_field(route, keys::TARGET_KEY)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let target_value = Value::Object(target);
    let target_host = &config.hosts_by_id[&get_string_field(&target_value, keys::HOST_KEY)];
    let path = get_optional_string_field_value(&target_value, keys::PATH_KEY).unwrap_or_default();
    let scheme = get_string_field(&target_value, keys::SCHEME_KEY);
    let port = target_value
        .get(keys::PORT_KEY)
        .cloned()
        .unwrap_or(Value::Null);
    Ok(format!(
        "{scheme}://{}:{port}{path}",
        address_value(target_host, keys::MESH_KEY)
    ))
}

/// Renders `ingress/routes.json`.
pub fn render_routes_json(config: &Config) -> Result<String, ConfigError> {
    let routes_document = config.routes.as_ref().cloned().unwrap_or(Value::Null);
    let mut manifest_routes = Vec::new();
    for route in crate::config::get_route_documents(&routes_document) {
        manifest_routes.push(build_manifest_route(config, route)?);
    }
    let mut document = Map::new();
    document.insert(
        keys::PORTAL_KEY.to_string(),
        get_field_value(&routes_document, keys::PORTAL_KEY),
    );
    document.insert(
        keys::METRICS_KEY.to_string(),
        get_field_value(&routes_document, keys::METRICS_KEY),
    );
    document.insert(keys::ROUTES_KEY.to_string(), Value::Array(manifest_routes));
    Ok(format_json_document(&Value::Object(document)))
}

/// Builds one routes-manifest entry.
fn build_manifest_route(config: &Config, route: &Value) -> Result<Value, ConfigError> {
    let upstream = route_upstream(config, route)?;
    let mut manifest_route = build_manifest_route_head(route);
    append_manifest_mfa_bypass(route, &mut manifest_route);
    manifest_route.insert(keys::UPSTREAM_KEY.to_string(), Value::String(upstream));
    if get_optional_object_field(route, keys::COMPOSE_KEY).is_none()
        && get_string_field(route, keys::VIA_KEY) == keys::VIA_TRAEFIK
    {
        manifest_route.insert(
            keys::TARGET_KEY.to_string(),
            Value::String(route_target_url(config, route)?),
        );
    }
    Ok(Value::Object(manifest_route))
}

/// Builds the head fields of one routes-manifest entry.
fn build_manifest_route_head(route: &Value) -> Map<String, Value> {
    let mut manifest_route = Map::new();
    match get_optional_object_field(route, keys::COMPOSE_KEY) {
        Some(compose) => {
            manifest_route.insert(
                keys::PROJECT_KEY.to_string(),
                get_field_value(compose, keys::PROJECT_KEY),
            );
            manifest_route.insert(
                keys::SERVICE_KEY.to_string(),
                get_field_value(compose, keys::SERVICE_KEY),
            );
            manifest_route.insert(
                keys::HOSTNAME_KEY.to_string(),
                Value::String(get_string_field(route, keys::HOSTNAME_KEY)),
            );
            manifest_route.insert(
                keys::PORT_KEY.to_string(),
                get_field_value(compose, keys::PORT_KEY),
            );
        }
        None => {
            manifest_route.insert(
                keys::NAME_KEY.to_string(),
                get_field_value(route, keys::NAME_KEY),
            );
            manifest_route.insert(
                keys::HOSTNAME_KEY.to_string(),
                Value::String(get_string_field(route, keys::HOSTNAME_KEY)),
            );
        }
    }
    manifest_route.insert(
        keys::ACCESS_KEY.to_string(),
        Value::String(get_string_field(route, keys::ACCESS_KEY)),
    );
    manifest_route
}

/// Appends the MFA bypass paths of one manifest entry, when configured.
fn append_manifest_mfa_bypass(route: &Value, manifest_route: &mut Map<String, Value>) {
    if let Some(paths) = route
        .get(keys::MFA_BYPASS_PATHS_KEY)
        .and_then(Value::as_array)
        && !paths.is_empty()
    {
        manifest_route.insert(
            keys::MFA_BYPASS_PATHS_KEY.to_string(),
            Value::Array(paths.clone()),
        );
    }
}

/// Chooses the service label for an external probe derived from a route.
pub fn external_probe_service(route: &Value) -> String {
    if let Some(service) = get_optional_string_field_value(route, keys::PROBE_SERVICE_KEY) {
        return service;
    }
    match get_optional_object_field(route, keys::COMPOSE_KEY) {
        Some(compose) => get_string_field(compose, keys::PROJECT_KEY),
        None => get_string_field(route, keys::NAME_KEY),
    }
}

/// Builds local and route-derived external probe entries.
pub fn build_probe_entries(config: &Config) -> Result<Vec<Value>, ConfigError> {
    let mut entries = Vec::new();
    for probe in &config.probes {
        entries.push(build_local_probe_entry(config, probe)?);
    }
    if let Some(routes) = &config.routes {
        for route in crate::config::get_route_documents(routes) {
            entries.push(build_external_probe_entry(route));
        }
    }
    Ok(entries)
}

/// Builds one local probe entry.
fn build_local_probe_entry(config: &Config, probe: &Value) -> Result<Value, ConfigError> {
    let cleanup_host = match get_optional_string_field_value(probe, keys::HOST_KEY) {
        Some(host_id) => config.hosts_by_id.get(&host_id),
        None => None,
    };
    let mut entry = Map::new();
    entry.insert(
        keys::TARGET_KEY.to_string(),
        Value::String(local_probe_target(cleanup_host, probe)?),
    );
    entry.insert(
        keys::SERVICE_KEY.to_string(),
        Value::String(get_string_field(probe, keys::SERVICE_KEY)),
    );
    entry.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::KIND_LOCAL.to_string()),
    );
    entry.insert(
        keys::MODULE_KEY.to_string(),
        Value::String(get_string_field(probe, keys::MODULE_KEY)),
    );
    Ok(Value::Object(entry))
}

/// Builds one external probe entry derived from a route.
fn build_external_probe_entry(route: &Value) -> Value {
    let module =
        get_optional_string_field_value(route, keys::PROBE_MODULE_KEY).unwrap_or_else(|| {
            match get_string_field(route, keys::ACCESS_KEY) == keys::ACCESS_BROWSER_MFA {
                true => keys::MODULE_HTTP_MFA.to_string(),
                false => keys::MODULE_HTTP_2XX.to_string(),
            }
        });
    let hostname = get_string_field(route, keys::HOSTNAME_KEY);
    let mut entry = Map::new();
    entry.insert(
        keys::TARGET_KEY.to_string(),
        Value::String(format!(
            "https://{}{}",
            hostname,
            get_string_field(route, keys::PROBE_PATH_KEY)
        )),
    );
    entry.insert(
        keys::SERVICE_KEY.to_string(),
        Value::String(external_probe_service(route)),
    );
    entry.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::KIND_EXTERNAL.to_string()),
    );
    entry.insert(keys::MODULE_KEY.to_string(), Value::String(module));
    entry.insert(
        keys::ROUTE_KEY.to_string(),
        Value::String(get_string_field(route, keys::HOSTNAME_KEY)),
    );
    Value::Object(entry)
}

/// Returns the deterministic sort key used by `targets.yml`.
pub fn probe_sort_key(entry: &Value) -> (String, String, String, String, String) {
    (
        get_string_field(entry, keys::TARGET_KEY),
        get_string_field(entry, keys::KIND_KEY),
        get_string_field(entry, keys::MODULE_KEY),
        get_string_field(entry, keys::SERVICE_KEY),
        get_optional_string_field_value(entry, keys::ROUTE_KEY).unwrap_or_default(),
    )
}

/// Builds probe labels in their rendered order.
pub fn probe_labels(entry: &Value) -> Value {
    let mut labels = Map::new();
    for key in keys::PROBE_LABEL_KEYS {
        if let Some(value) = entry.get(key) {
            labels.insert(key.to_string(), value.clone());
        }
    }
    Value::Object(labels)
}

/// Returns a YAML scalar that parses back to the same string.
pub fn format_yaml_scalar(value: &str) -> String {
    if get_plain_yaml_scalar_cache().is_match(value) && parses_back_to_same_string(value) {
        return value.to_string();
    }
    serde_json::to_string(value).unwrap_or_default()
}

/// Returns whether the plain scalar parses back to the same string.
fn parses_back_to_same_string(value: &str) -> bool {
    match serde_yaml::from_str::<serde_yaml::Value>(value) {
        Ok(serde_yaml::Value::String(parsed)) => parsed == value,
        _ => false,
    }
}

/// Returns the compiled plain YAML scalar pattern.
fn get_plain_yaml_scalar_cache() -> &'static regex::Regex {
    keys::PLAIN_YAML_SCALAR_CACHE
        .get_or_init(|| regex::Regex::new(keys::PLAIN_YAML_SCALAR_PATTERN).expect("scalar pattern"))
}

/// Renders `prometheus/targets.yml` from local probes and routes.
pub fn render_targets_yaml(config: &Config) -> Result<String, ConfigError> {
    let mut entries = build_probe_entries(config)?;
    entries.sort_by_key(probe_sort_key);
    if entries.is_empty() {
        return Ok(format!(
            "{}{}{}{}",
            keys::RENDERED_COMMENT,
            keys::LINE_ENDING,
            keys::EMPTY_YAML_LIST,
            keys::LINE_ENDING
        ));
    }
    let mut lines = vec![keys::RENDERED_COMMENT.to_string()];
    for entry in &entries {
        append_probe_entry_lines(&mut lines, entry);
    }
    Ok(join_lines(&lines))
}

/// Appends `targets.yml` lines for one probe entry.
fn append_probe_entry_lines(lines: &mut Vec<String>, entry: &Value) {
    lines.push(keys::TARGETS_ENTRY_LINE.to_string());
    lines.push(format!(
        "{}{}",
        keys::TARGET_ITEM_PREFIX,
        format_yaml_scalar(&get_string_field(entry, keys::TARGET_KEY))
    ));
    lines.push(keys::LABELS_LINE.to_string());
    if let Value::Object(labels) = probe_labels(entry) {
        for (key, value) in &labels {
            lines.push(build_templated_text(
                keys::LABEL_LINE_FORMAT,
                &[
                    ("{key}", key),
                    (
                        "{value}",
                        &format_yaml_scalar(value.as_str().unwrap_or_default()),
                    ),
                ],
            ));
        }
    }
}

/// Derives an Otti route's `via` node chain from roles and route policy.
pub fn route_via_chain(config: &Config, route: &Value) -> String {
    let edge_host = get_role_host_id(config, keys::ROLE_INGRESS_EDGE);
    let mut nodes = vec![build_service_node(&edge_host, keys::CADDY_NODE)];
    if get_string_field(route, keys::ACCESS_KEY) == keys::ACCESS_BROWSER_MFA {
        nodes.push(build_service_node(&edge_host, keys::AUTHELIA_NODE));
    }
    if get_string_field(route, keys::VIA_KEY) == keys::VIA_TRAEFIK {
        let routing_host = get_role_host_id(config, keys::ROLE_INGRESS_ROUTING);
        nodes.push(build_service_node(&routing_host, keys::TRAEFIK_NODE));
    }
    nodes.join(keys::VIA_SEPARATOR)
}

/// Builds one `svc:{host}/{node}` service node label.
fn build_service_node(host: &str, node: &str) -> String {
    build_templated_text(
        keys::SERVICE_NODE_FORMAT,
        &[("{host}", host), ("{node}", node)],
    )
}

/// Builds one agent config's top-level self-node io.otti labels.
pub fn build_agent_labels(otti: &Value) -> Value {
    match otti.get(keys::LABELS_KEY) {
        Some(labels @ Value::Object(_)) => labels.clone(),
        _ => Value::Object(Map::new()),
    }
}

/// Builds one host's Otti agent YAML document.
pub fn build_otti_agent_document(config: &Config, host: &Value) -> Result<Value, ConfigError> {
    let otti = get_object_field(host, keys::OTTI_KEY)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let otti_value = Value::Object(otti.clone());
    let server_host = get_role_host(config, keys::ROLE_OTTI_SERVER).clone();
    let server_address = address_value(
        &server_host,
        &get_string_field(&otti_value, keys::SERVER_KEY),
    );
    let mut document = Map::new();
    document.insert(
        keys::FORMAT_KEY.to_string(),
        Value::from(keys::FORMAT_VERSION),
    );
    document.insert(
        keys::SERVER_URL_KEY.to_string(),
        Value::String(format!(
            "http://{server_address}:{}",
            keys::OTTI_SERVER_PORT
        )),
    );
    document.insert(
        keys::NAME_KEY.to_string(),
        Value::String(get_string_field(host, keys::ID_KEY)),
    );
    document.insert(
        keys::KIND_KEY.to_string(),
        Value::String(get_string_field(host, keys::KIND_KEY)),
    );
    document.insert(
        keys::STATE_DIR_KEY.to_string(),
        Value::String(keys::OTTI_STATE_DIR.to_string()),
    );
    document.insert(
        keys::METADATA_KEY.to_string(),
        build_agent_metadata(host, &otti_value),
    );
    insert_agent_labels(&otti_value, &mut document);
    document.insert(
        keys::COLLECTORS_KEY.to_string(),
        get_field_value(&otti_value, keys::COLLECTORS_KEY),
    );
    append_native_services(config, &otti_value, &mut document);
    Ok(Value::Object(document))
}

/// Builds the metadata mapping of one Otti agent document.
fn build_agent_metadata(host: &Value, otti: &Value) -> Value {
    let mut metadata = Map::new();
    metadata.insert(
        keys::DESIGNATION_KEY.to_string(),
        Value::String(get_string_field(otti, keys::DESIGNATION_KEY)),
    );
    metadata.insert(
        keys::ACCESS_SCOPE_KEY.to_string(),
        Value::String(get_string_field(otti, keys::ACCESS_SCOPE_KEY)),
    );
    if let Some(grafana) = get_optional_string_field_value(otti, keys::GRAFANA_KEY) {
        metadata.insert(keys::GRAFANA_KEY.to_string(), Value::String(grafana));
    }
    if let Some(addresses) = get_object_field(host, keys::ADDRESSES_KEY).and_then(Value::as_object)
    {
        for key in [keys::PUBLIC_KEY, keys::LAN_KEY, keys::MESH_KEY] {
            if let Some(address) = addresses.get(key) {
                metadata.insert(key.to_string(), address.clone());
            }
        }
    }
    Value::Object(metadata)
}

/// Inserts the top-level labels of one agent document, when non-empty.
fn insert_agent_labels(otti: &Value, document: &mut Map<String, Value>) {
    let labels = build_agent_labels(otti);
    if !labels.as_object().is_none_or(Map::is_empty) {
        document.insert(keys::LABELS_KEY.to_string(), labels);
    }
}

/// Appends the native services of one agent document, when configured.
fn append_native_services(config: &Config, otti: &Value, document: &mut Map<String, Value>) {
    let services = match otti
        .get(keys::NATIVE_SERVICES_KEY)
        .and_then(Value::as_array)
    {
        Some(services) if !services.is_empty() => services.clone(),
        _ => return,
    };
    let route_by_name = build_route_by_name(config);
    let native_services: Vec<Value> = services
        .iter()
        .map(|service| build_native_service(config, &route_by_name, service))
        .collect();
    document.insert(
        keys::NATIVE_SERVICES_KEY.to_string(),
        Value::Array(native_services),
    );
}

/// Maps route names to their route documents.
fn build_route_by_name(config: &Config) -> BTreeMap<String, Value> {
    let mut route_by_name = BTreeMap::new();
    if let Some(routes) = &config.routes {
        for route in crate::config::get_route_documents(routes) {
            if let Some(name) = get_optional_string_field_value(route, keys::NAME_KEY) {
                route_by_name.insert(name, route.clone());
            }
        }
    }
    route_by_name
}

/// Builds one native-service entry of an agent document.
fn build_native_service(
    config: &Config,
    route_by_name: &BTreeMap<String, Value>,
    service: &Value,
) -> Value {
    let mut labels = get_object_clone_field(service, keys::LABELS_KEY);
    if let Some(route_name) = get_optional_string_field_value(service, keys::ROUTE_KEY)
        && let Some(route) = route_by_name.get(&route_name)
    {
        append_native_route_labels(config, route, &mut labels);
    }
    let mut native_service = Map::new();
    native_service.insert(
        keys::NAME_KEY.to_string(),
        Value::String(get_string_field(service, keys::NAME_KEY)),
    );
    if !labels.is_empty() {
        native_service.insert(keys::LABELS_KEY.to_string(), Value::Object(labels));
    }
    native_service.insert(
        keys::METADATA_KEY.to_string(),
        get_object_clone_field(service, keys::METADATA_KEY).into(),
    );
    Value::Object(native_service)
}

/// Appends the route labels of one native service.
fn append_native_route_labels(config: &Config, route: &Value, labels: &mut Map<String, Value>) {
    let alias = get_string_field(route, keys::NAME_KEY);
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
        Value::String(format!(
            "{}{}",
            keys::ROUTE_NOTE_PREFIX,
            get_string_field(route, keys::NATIVE_REASON_KEY)
        )),
    );
}

/// Builds one `io.otti.route.{alias}.{part}` label key.
pub(crate) fn build_route_label_key(alias: &str, part: &str) -> String {
    build_templated_text(
        keys::ROUTE_LABEL_ALIAS_FORMAT,
        &[("{alias}", alias), ("{part}", part)],
    )
}

/// Applies named replacements to a Python-style format template.
pub(crate) fn build_templated_text(template: &str, replacements: &[(&str, &str)]) -> String {
    let mut text = template.to_string();
    for (placeholder, value) in replacements {
        text = text.replace(placeholder, value);
    }
    text
}

/// Builds one inventory device transport, including ping and tcp fields.
pub fn build_inventory_transport(transport: &Value) -> Value {
    let mut inventory_transport = Map::new();
    for key in keys::INVENTORY_TRANSPORT_FIELD_KEYS {
        if let Some(value) = transport.get(key) {
            inventory_transport.insert(key.to_string(), value.clone());
        }
    }
    Value::Object(inventory_transport)
}

/// Builds one inventory device entry, including optional mac_address.
pub fn build_inventory_device(host: &Value, otti: &Value) -> Value {
    let mut device = Map::new();
    device.insert(
        keys::NAME_KEY.to_string(),
        Value::String(get_string_field(host, keys::ID_KEY)),
    );
    device.insert(
        keys::KIND_KEY.to_string(),
        Value::String(get_string_field(host, keys::KIND_KEY)),
    );
    device.insert(
        keys::METADATA_KEY.to_string(),
        Value::Object(get_object_clone_field(otti, keys::METADATA_KEY)),
    );
    insert_optional_value(otti, &mut device, keys::TTL_SECONDS_KEY);
    insert_optional_value(otti, &mut device, keys::MAC_ADDRESS_KEY);
    device.insert(
        keys::TRANSPORT_KEY.to_string(),
        build_inventory_transport(&get_field_value(otti, keys::TRANSPORT_KEY)),
    );
    Value::Object(device)
}

/// Builds the agentless proxy device inventory document.
pub fn build_inventory_document(config: &Config) -> Result<Value, ConfigError> {
    let devices: Vec<Value> = config
        .hosts
        .iter()
        .filter(|host| {
            get_object_field(host, keys::OTTI_KEY).is_some_and(|otti| {
                !otti.is_null()
                    && get_string_field(otti, keys::KIND_KEY) == keys::OTTI_INVENTORY_KIND
            })
        })
        .map(|host| build_inventory_device(host, &get_field_value(host, keys::OTTI_KEY)))
        .collect();
    let mut document = Map::new();
    document.insert(
        keys::FORMAT_KEY.to_string(),
        Value::from(keys::FORMAT_VERSION),
    );
    document.insert(keys::DEVICES_KEY.to_string(), Value::Array(devices));
    Ok(Value::Object(document))
}

/// Serializes a YAML document with the rendered-from-config comment.
pub fn yaml_document_text(document: &Value) -> Result<String, ConfigError> {
    let yaml_value = convert_to_yaml_value(document);
    let body = serde_yaml::to_string(&yaml_value).map_err(|error| fail(error.to_string()))?;
    let body = body.strip_prefix("---\n").unwrap_or(&body);
    let body = wrap_yaml_lines(body);
    Ok(format!(
        "{}{}{body}",
        keys::RENDERED_COMMENT,
        keys::LINE_ENDING
    ))
}

/// One YAML line's trailing scalar, ready to fold like PyYAML does.
struct YamlScalarLine {
    /// Text before the scalar, including indent and key.
    prefix: String,
    /// The scalar text on this line.
    scalar: String,
    /// Indent of folded continuation lines.
    continuation_indent: usize,
    /// Leading indent a following block scalar's content must exceed.
    block_threshold: usize,
}

/// Folds long YAML scalar lines at the Python engine's wrap width.
///
/// serde_yaml emits with unlimited width while PyYAML folds plain,
/// single-quoted and double-quoted scalars once the column passes the
/// wrap width; this pass replays those folds on the emitted text.
fn wrap_yaml_lines(body: &str) -> String {
    let mut wrapped = String::new();
    let mut block_threshold: Option<usize> = None;
    for line in body.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        if is_yaml_block_content(content, block_threshold) {
            wrapped.push_str(line);
            continue;
        }
        block_threshold = None;
        wrapped.push_str(&wrap_yaml_line(content, &mut block_threshold));
        wrapped.push('\n');
    }
    wrapped
}

/// Returns whether one line is literal block-scalar content to leave alone.
fn is_yaml_block_content(content: &str, block_threshold: Option<usize>) -> bool {
    match block_threshold {
        Some(threshold) => {
            content.trim().is_empty()
                || content
                    .chars()
                    .take_while(|character| *character == ' ')
                    .count()
                    > threshold
        }
        None => false,
    }
}

/// Folds one YAML line's scalar, recording when a block scalar starts.
fn wrap_yaml_line(content: &str, block_threshold: &mut Option<usize>) -> String {
    let Some(info) = parse_yaml_scalar_line(content) else {
        return content.to_string();
    };
    if info.scalar.starts_with('|') || info.scalar.starts_with('>') {
        *block_threshold = Some(info.block_threshold);
        return content.to_string();
    }
    fold_yaml_scalar_line(&info).unwrap_or_else(|| content.to_string())
}

/// Splits one YAML line into prefix and scalar, when it carries a scalar.
fn parse_yaml_scalar_line(line: &str) -> Option<YamlScalarLine> {
    let characters: Vec<char> = line.chars().collect();
    let indent = characters
        .iter()
        .position(|character| *character != ' ')
        .unwrap_or(characters.len());
    let (groups, rest) = count_yaml_sequence_groups(&characters, indent);
    match find_yaml_mapping_separator(&characters[rest..]) {
        Some(separator) if rest + separator + 1 < characters.len() => {
            build_yaml_mapping_scalar_line(&characters, indent, groups, rest, separator)
        }
        _ => build_yaml_sequence_scalar_line(&characters, indent, groups, rest),
    }
}

/// Counts the leading `- ` sequence groups of one YAML line.
fn count_yaml_sequence_groups(characters: &[char], start: usize) -> (usize, usize) {
    let mut groups = 0;
    let mut rest = start;
    while characters.get(rest) == Some(&'-') && characters.get(rest + 1) == Some(&' ') {
        groups += 1;
        rest += 2;
    }
    (groups, rest)
}

/// Finds the mapping separator colon of one YAML line fragment.
fn find_yaml_mapping_separator(fragment: &[char]) -> Option<usize> {
    let mut single_quoted = false;
    let mut double_quoted = false;
    let mut index = 0;
    while index < fragment.len() {
        let character = fragment[index];
        if single_quoted {
            if character == '\'' && fragment.get(index + 1) == Some(&'\'') {
                index += 2;
                continue;
            }
            if character == '\'' {
                single_quoted = false;
            }
        } else if double_quoted {
            if character == '\\' {
                index += 2;
                continue;
            }
            if character == '"' {
                double_quoted = false;
            }
        } else if character == '\'' {
            single_quoted = true;
        } else if character == '"' {
            double_quoted = true;
        } else if character == ':' && (index + 1 == fragment.len() || fragment[index + 1] == ' ') {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// Builds the scalar info of a mapping-value YAML line.
fn build_yaml_mapping_scalar_line(
    characters: &[char],
    indent: usize,
    groups: usize,
    rest: usize,
    separator: usize,
) -> Option<YamlScalarLine> {
    let scalar_start = rest + separator + 2;
    Some(YamlScalarLine {
        prefix: characters[..scalar_start].iter().collect(),
        scalar: characters[scalar_start..].iter().collect(),
        continuation_indent: indent + 2 * groups + 2,
        block_threshold: indent + 2 * groups,
    })
}

/// Builds the scalar info of a sequence-item YAML line.
fn build_yaml_sequence_scalar_line(
    characters: &[char],
    indent: usize,
    groups: usize,
    rest: usize,
) -> Option<YamlScalarLine> {
    if groups == 0 || rest >= characters.len() {
        return None;
    }
    Some(YamlScalarLine {
        prefix: characters[..rest].iter().collect(),
        scalar: characters[rest..].iter().collect(),
        continuation_indent: indent + 2 * groups,
        block_threshold: indent + 2 * groups.saturating_sub(1),
    })
}

/// How a YAML scalar on one line is spelled.
#[derive(Clone, Copy, PartialEq)]
enum YamlScalarStyle {
    /// Unquoted plain scalar.
    Plain,
    /// Single-quoted scalar.
    SingleQuoted,
    /// Double-quoted scalar.
    DoubleQuoted,
}

impl YamlScalarLine {
    /// Returns the spelling style of this line's scalar.
    fn scalar_style(&self) -> YamlScalarStyle {
        match self.scalar.chars().next() {
            Some('\'') => YamlScalarStyle::SingleQuoted,
            Some('"') => YamlScalarStyle::DoubleQuoted,
            _ => YamlScalarStyle::Plain,
        }
    }
}

/// Splits a scalar into opening quote, content and closing quote.
fn split_yaml_scalar(scalar: &str) -> Option<(&str, Vec<char>, &str)> {
    let first = scalar.chars().next()?;
    match first {
        '\'' | '"' => {
            let inner = scalar.strip_prefix(first)?.strip_suffix(first)?;
            let opening = &scalar[..first.len_utf8()];
            let closing = &scalar[scalar.len() - first.len_utf8()..];
            Some((opening, inner.chars().collect(), closing))
        }
        '{' | '[' => None,
        _ => Some(("", scalar.chars().collect(), "")),
    }
}

/// Returns whether a space at this position folds under the libyaml rules.
fn can_fold_yaml_space(
    style: YamlScalarStyle,
    content: &[char],
    index: usize,
    spaces: bool,
    column: usize,
) -> bool {
    if spaces || column <= keys::YAML_WRAP_WIDTH {
        return false;
    }
    let next = content.get(index + 1);
    match style {
        YamlScalarStyle::DoubleQuoted => index > 0 && index + 1 < content.len(),
        YamlScalarStyle::SingleQuoted => {
            index > 0 && index + 1 < content.len() && next.is_some_and(|next| *next != ' ')
        }
        YamlScalarStyle::Plain => next.is_some_and(|next| *next != ' '),
    }
}

/// Folds one scalar line, or returns `None` for scalars left untouched.
fn fold_yaml_scalar_line(info: &YamlScalarLine) -> Option<String> {
    let (opening, content, closing) = split_yaml_scalar(&info.scalar)?;
    let style = info.scalar_style();
    let mut folded = format!("{}{opening}", info.prefix);
    let mut column = info.prefix.chars().count() + opening.len();
    let mut spaces = false;
    for (index, character) in content.iter().enumerate() {
        if *character == ' ' && can_fold_yaml_space(style, &content, index, spaces, column) {
            column = fold_yaml_space(info, style, &content, index, &mut folded);
            spaces = true;
            continue;
        }
        folded.push(*character);
        column += 1;
        spaces = *character == ' ';
    }
    folded.push_str(closing);
    Some(folded)
}

/// Emits one fold break and returns the new column.
fn fold_yaml_space(
    info: &YamlScalarLine,
    style: YamlScalarStyle,
    content: &[char],
    index: usize,
    folded: &mut String,
) -> usize {
    folded.push('\n');
    folded.push_str(&" ".repeat(info.continuation_indent));
    let mut column = info.continuation_indent;
    if style == YamlScalarStyle::DoubleQuoted && content.get(index + 1) == Some(&' ') {
        folded.push('\\');
        column += 1;
    }
    column
}

/// Converts one JSON value to the YAML value tree the emitter walks.
fn convert_to_yaml_value(value: &Value) -> serde_yaml::Value {
    match value {
        Value::Null => serde_yaml::Value::Null,
        Value::Bool(flag) => serde_yaml::Value::Bool(*flag),
        Value::Number(number) => serde_yaml::Value::Number(number.as_i64().map_or_else(
            || serde_yaml::Number::from(number.as_f64().unwrap_or_default()),
            serde_yaml::Number::from,
        )),
        Value::String(text) => serde_yaml::Value::String(text.clone()),
        Value::Array(items) => {
            serde_yaml::Value::Sequence(items.iter().map(convert_to_yaml_value).collect())
        }
        Value::Object(object) => serde_yaml::Value::Mapping(
            object
                .iter()
                .map(|(key, item)| {
                    (
                        serde_yaml::Value::String(key.clone()),
                        convert_to_yaml_value(item),
                    )
                })
                .collect(),
        ),
    }
}

/// Renders every Otti agent host config and the inventory.
pub fn render_otti_agent_outputs(config: &Config) -> Result<RenderedOutputs, ConfigError> {
    let mut outputs = RenderedOutputs::new();
    for host in &config.hosts {
        let otti = get_field_value(host, keys::OTTI_KEY);
        if otti.is_null() || get_string_field(&otti, keys::KIND_KEY) != keys::OTTI_AGENT_KIND {
            continue;
        }
        let relative_path = format!(
            "{}/{}.yaml",
            keys::OUTPUT_OTTI_HOST_DIRECTORY,
            get_string_field(host, keys::ID_KEY)
        );
        outputs.insert(
            relative_path,
            yaml_document_text(&build_otti_agent_document(config, host)?)?,
        );
    }
    outputs.insert(
        keys::OUTPUT_OTTI_INVENTORY.to_string(),
        yaml_document_text(&build_inventory_document(config)?)?,
    );
    Ok(outputs)
}

/// Merges emitter outputs, rejecting duplicate output paths.
pub fn add_outputs(
    outputs: &mut RenderedOutputs,
    additions: &RenderedOutputs,
) -> Result<(), OutputError> {
    let duplicates: Vec<&String> = additions
        .keys()
        .filter(|path| outputs.contains_key(path.as_str()))
        .collect();
    if let Some(duplicate) = duplicates.first() {
        return Err(OutputError::new(format!(
            "duplicate output path `{duplicate}` produced by emitters"
        )));
    }
    outputs.extend(
        additions
            .iter()
            .map(|(path, text)| (path.clone(), text.clone())),
    );
    Ok(())
}

/// Renders every output artifact keyed by its relative path.
///
/// Generic blueprints resolve from `<repository_root>/platform/blueprints`
/// after the configured blueprint overlay directories.
pub fn render_all(
    _config: &Config,
    _repository_root: &Path,
) -> Result<RenderedOutputs, RenderError> {
    todo!()
}

/// Writes rendered outputs into a new or empty non-symlink directory.
pub fn write_outputs(
    _outputs: &RenderedOutputs,
    _out_directory: &Path,
) -> Result<Vec<String>, OutputError> {
    todo!()
}

/// Returns a required field's string value, empty when absent or not text.
fn get_string_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Returns an optional field's string value.
fn get_optional_string_field_value(value: &Value, key: &str) -> Option<String> {
    let object = value.as_object()?;
    get_optional_string_field(object, key)
}

/// Returns a field's object value, when it is a mapping.
fn get_object_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|field| field.is_object())
}

/// Returns a field's non-null object value, when present.
fn get_optional_object_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|field| !field.is_null())
}

/// Returns a cloned field value, null when absent.
fn get_field_value(value: &Value, key: &str) -> Value {
    value.get(key).cloned().unwrap_or(Value::Null)
}

/// Returns the string of one nested field, empty when absent or not text.
fn get_nested_string_field(value: &Value, outer_key: &str, inner_key: &str) -> String {
    match value.get(outer_key) {
        Some(inner) => get_string_field(inner, inner_key),
        None => String::new(),
    }
}

/// Returns a cloned mapping field, empty when absent or not a mapping.
fn get_object_clone_field(value: &Value, key: &str) -> Map<String, Value> {
    value
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// Returns the host id assigned to one instance role.
fn get_role_host_id(config: &Config, role_key: &str) -> String {
    match config.instance.get(keys::ROLES_KEY) {
        Some(roles) => get_string_field(roles, role_key),
        None => String::new(),
    }
}

/// Returns the host document assigned to one instance role.
fn get_role_host<'a>(config: &'a Config, role_key: &str) -> &'a Value {
    static EMPTY_HOST: OnceLock<Value> = OnceLock::new();
    let host_id = get_role_host_id(config, role_key);
    match config.hosts_by_id.get(&host_id) {
        Some(host) => host,
        None => EMPTY_HOST.get_or_init(|| Value::Object(Map::new())),
    }
}

/// Returns the alias of one host document.
fn get_host_alias(host: &Value) -> String {
    match host.as_object() {
        Some(object) => get_optional_string_field(object, keys::ALIAS_KEY).unwrap_or_default(),
        None => String::new(),
    }
}

/// Inserts one optional string field with the same key.
fn insert_optional_string(source: &Value, target: &mut Map<String, Value>, key: &str) {
    if let Some(text) = get_optional_string_field_value(source, key) {
        target.insert(key.to_string(), Value::String(text));
    }
}

/// Inserts one optional field, skipping null values.
fn insert_optional_value(source: &Value, target: &mut Map<String, Value>, key: &str) {
    if let Some(value) = source.get(key).filter(|field| !field.is_null()) {
        target.insert(key.to_string(), value.clone());
    }
}

/// Serializes one JSON document with two-space indent and a final newline.
fn format_json_document(document: &Value) -> String {
    let text = serde_json::to_string_pretty(document).unwrap_or_default();
    format!("{text}{}", keys::LINE_ENDING)
}

/// Joins lines with the rendered line ending and terminates the last line.
fn join_lines(lines: &[String]) -> String {
    format!("{}{}", lines.join(keys::LINE_ENDING), keys::LINE_ENDING)
}
