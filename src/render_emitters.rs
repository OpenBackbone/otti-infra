//! Core render emitters: SSH, deploy, routes, probes and the Otti agents.
//!
//! Ported from otti-platform `platform/render/render_emitters.py`
//! (Apache-2.0): same artifacts, same bytes, same errors.

use crate::config::{Config, get_optional_string_field, local_probe_target};
use crate::constant as keys;
use crate::error::{ConfigError, OutputError, RenderError, fail};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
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
///
/// PyYAML resolves YAML 1.1 scalars, so words like `on` and numbers like
/// `1:30` must be quoted even though serde_yaml reads them as strings.
fn parses_back_to_same_string(value: &str) -> bool {
    !yaml_11_resolves_non_string(value) && !is_yaml_structural_token(value)
}

/// Returns whether a scalar only parses as YAML structure, not a string.
///
/// PyYAML loads `-` and `?` as structure and `---`/`...` as document
/// markers, rejects leading `@`, `%` and `&`, and reads a trailing `:` as
/// a mapping, so the Python engine quotes all of these instead of leaving
/// them plain.
fn is_yaml_structural_token(value: &str) -> bool {
    matches!(value, "-" | "?" | "---" | "...")
        || matches!(value.chars().next(), Some('@' | '%' | '&'))
        || value.ends_with(':')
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
pub(crate) fn build_route_by_name(config: &Config) -> BTreeMap<String, Value> {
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
///
/// Replacement scans the template once, left to right: inserted values are
/// never rescanned, so a value containing placeholder text stays literal.
pub(crate) fn build_templated_text(template: &str, replacements: &[(&str, &str)]) -> String {
    let mut text = String::with_capacity(template.len());
    let mut position = 0;
    while position < template.len() {
        let rest = &template[position..];
        let matched = replacements
            .iter()
            .filter(|(placeholder, _)| !placeholder.is_empty() && rest.starts_with(placeholder))
            .max_by_key(|(placeholder, _)| placeholder.len());
        match matched {
            Some((placeholder, value)) => {
                text.push_str(value);
                position += placeholder.len();
            }
            None => {
                let character = rest.chars().next().expect("non-empty rest");
                text.push(character);
                position += character.len_utf8();
            }
        }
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
    let body = quote_yaml_11_plain_scalars(&unquote_yaml_plain_scalars(
        &restyle_yaml_block_scalars(body),
    ));
    let body = wrap_yaml_lines(&body);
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
    let mut quote_state = YamlQuoteState::None;
    let mut index = 0;
    while index < fragment.len() {
        let character = fragment[index];
        match quote_state {
            YamlQuoteState::SingleQuoted => {
                if character == '\'' && fragment.get(index + 1) == Some(&'\'') {
                    index += 2;
                    continue;
                }
                if character == '\'' {
                    quote_state = YamlQuoteState::None;
                }
            }
            YamlQuoteState::DoubleQuoted => {
                if character == '\\' {
                    index += 2;
                    continue;
                }
                if character == '"' {
                    quote_state = YamlQuoteState::None;
                }
            }
            YamlQuoteState::None => match character {
                '\'' => quote_state = YamlQuoteState::SingleQuoted,
                '"' => quote_state = YamlQuoteState::DoubleQuoted,
                ':' if index + 1 == fragment.len() || fragment[index + 1] == ' ' => {
                    return Some(index);
                }
                _ => {}
            },
        }
        index += 1;
    }
    None
}

/// Quote state while scanning one YAML line fragment for its separator.
enum YamlQuoteState {
    /// Outside any quoted scalar.
    None,
    /// Inside a single-quoted scalar.
    SingleQuoted,
    /// Inside a double-quoted scalar.
    DoubleQuoted,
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

/// Trailing-line-break handling of one YAML block scalar.
enum YamlChomping {
    /// Drop all trailing line breaks.
    Strip,
    /// Keep exactly one trailing line break.
    Clip,
    /// Keep every trailing line break.
    Keep,
}

/// Rewrites serde_yaml's block scalars the way PyYAML spells multiline
/// strings: single-quoted, folded across lines with blank-line breaks.
fn restyle_yaml_block_scalars(body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let mut output: Vec<String> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        match parse_yaml_scalar_line(lines[index]) {
            Some(info) if info.scalar.starts_with('|') || info.scalar.starts_with('>') => {
                let (value, next) = collect_yaml_block_scalar(&lines, index, &info);
                let rendered = render_multiline_yaml_scalar(&value, info.continuation_indent);
                output.push(format!("{}{rendered}", info.prefix));
                index = next;
            }
            _ => {
                output.push(lines[index].to_string());
                index += 1;
            }
        }
    }
    join_yaml_body_lines(&output, body)
}

/// Collects one block scalar's value and the next line index after it.
fn collect_yaml_block_scalar(
    lines: &[&str],
    header: usize,
    info: &YamlScalarLine,
) -> (String, usize) {
    let (chomping, explicit) = parse_yaml_block_header(&info.scalar);
    let mut block_indent = explicit.map(|digit| info.block_threshold + digit);
    let mut content: Vec<String> = Vec::new();
    let mut index = header + 1;
    while index < lines.len() {
        let line = lines[index];
        if line.trim().is_empty() {
            content.push(String::new());
            index += 1;
            continue;
        }
        let leading = line
            .chars()
            .take_while(|character| *character == ' ')
            .count();
        match block_indent {
            None => block_indent = Some(leading),
            Some(indent) if leading < indent => break,
            _ => {}
        }
        let indent = block_indent.unwrap_or(0);
        content.push(line.chars().skip(indent).collect());
        index += 1;
    }
    let value = if info.scalar.starts_with('>') {
        unfold_yaml_folded_lines(&content)
    } else {
        content
            .iter()
            .map(|line| format!("{line}\n"))
            .collect::<String>()
    };
    (apply_yaml_chomping(value, chomping), index)
}

/// Parses one block scalar header into chomping and explicit indent.
fn parse_yaml_block_header(scalar: &str) -> (YamlChomping, Option<usize>) {
    let mut chomping = YamlChomping::Clip;
    let mut digit = None;
    for character in scalar.chars().skip(1) {
        match character {
            '-' => chomping = YamlChomping::Strip,
            '+' => chomping = YamlChomping::Keep,
            '0'..='9' => digit = character.to_digit(10).map(|value| value as usize),
            _ => {}
        }
    }
    (chomping, digit)
}

/// Applies block-scalar chomping to the reconstructed value.
fn apply_yaml_chomping(value: String, chomping: YamlChomping) -> String {
    match chomping {
        YamlChomping::Strip => value.trim_end_matches('\n').to_string(),
        YamlChomping::Keep => value,
        YamlChomping::Clip => format!("{}\n", value.trim_end_matches('\n')),
    }
}

/// Unfolds folded block scalar lines back to the plain value.
fn unfold_yaml_folded_lines(content: &[String]) -> String {
    let mut text = String::new();
    for (index, line) in content.iter().enumerate() {
        if index == 0 {
            text.push_str(line);
            continue;
        }
        let previous = &content[index - 1];
        let spaced = line.starts_with(' ') || previous.starts_with(' ');
        match (line.is_empty(), previous.is_empty(), spaced) {
            (true, _, _) => text.push('\n'),
            (_, true, _) => text.push_str(line),
            (_, _, true) => {
                text.push('\n');
                text.push_str(line);
            }
            _ => {
                text.push(' ');
                text.push_str(line);
            }
        }
    }
    text
}

/// Renders one multiline value the way PyYAML's emitter does.
fn render_multiline_yaml_scalar(value: &str, continuation_indent: usize) -> String {
    match can_single_quote_multiline_yaml(value) {
        true => build_single_quoted_multiline(value, continuation_indent),
        false => serde_json::to_string(value).unwrap_or_default(),
    }
}

/// Returns whether a multiline value may use single-quoted style.
fn can_single_quote_multiline_yaml(value: &str) -> bool {
    !value.starts_with('\n')
        && value
            .chars()
            .all(|character| character == '\n' || !character.is_control())
        && value
            .split('\n')
            .all(|line| !line.starts_with(' ') && !line.ends_with(' '))
}

/// Builds the single-quoted multiline spelling of one value.
fn build_single_quoted_multiline(value: &str, continuation_indent: usize) -> String {
    let mut rendered = String::from("'");
    let mut after_break = false;
    for character in value.chars() {
        if character == '\n' {
            rendered.push('\n');
            if !after_break {
                rendered.push('\n');
            }
            after_break = true;
            continue;
        }
        if after_break {
            rendered.push_str(&" ".repeat(continuation_indent));
        }
        match character {
            '\'' => rendered.push_str("''"),
            _ => rendered.push(character),
        }
        after_break = false;
    }
    if after_break {
        rendered.push_str(&" ".repeat(continuation_indent));
    }
    rendered.push('\'');
    rendered
}

/// Unquotes plain-safe scalars serde_yaml quoted but PyYAML leaves plain.
///
/// serde_yaml (YAML 1.2) quotes values like `08` and `1.0e3` that PyYAML's
/// YAML 1.1 resolver reads as strings; dropping those quotes restores the
/// Python engine's bytes. Only conservative plain-safe contents qualify.
fn unquote_yaml_plain_scalars(body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let mut output: Vec<String> = Vec::new();
    let mut in_single_quoted = false;
    for line in &lines {
        if in_single_quoted {
            output.push(line.to_string());
            if line.ends_with('\'') {
                in_single_quoted = false;
            }
            continue;
        }
        let rebuilt = unquote_yaml_plain_line(line);
        in_single_quoted = starts_multiline_single_quote(&rebuilt);
        output.push(rebuilt);
    }
    join_yaml_body_lines(&output, body)
}

/// Unquotes the plain-safe key and value of one YAML line, when eligible.
fn unquote_yaml_plain_line(line: &str) -> String {
    unquote_yaml_plain_value(&unquote_yaml_plain_key(line))
}

/// Unquotes one single-quoted mapping key PyYAML would leave plain.
fn unquote_yaml_plain_key(line: &str) -> String {
    let characters: Vec<char> = line.chars().collect();
    let indent = characters
        .iter()
        .position(|character| *character != ' ')
        .unwrap_or(characters.len());
    let (_, rest) = count_yaml_sequence_groups(&characters, indent);
    let Some(separator) = find_yaml_mapping_separator(&characters[rest..]) else {
        return line.to_string();
    };
    let key_text: String = characters[rest..rest + separator].iter().collect();
    let Some(content) = unquote_single_quoted_scalar(&key_text) else {
        return line.to_string();
    };
    if !can_unquote_yaml_plain(&content) {
        return line.to_string();
    }
    let mut rebuilt: String = characters[..rest].iter().collect();
    rebuilt.push_str(&content);
    rebuilt.push_str(&characters[rest + separator..].iter().collect::<String>());
    rebuilt
}

/// Unquotes one single-quoted scalar value PyYAML would leave plain.
fn unquote_yaml_plain_value(line: &str) -> String {
    let Some(info) = parse_yaml_scalar_line(line) else {
        return line.to_string();
    };
    let Some(content) = unquote_single_quoted_scalar(&info.scalar) else {
        return line.to_string();
    };
    match can_unquote_yaml_plain(&content) {
        true => format!("{}{content}", info.prefix),
        false => line.to_string(),
    }
}

/// Returns the content of a one-line single-quoted scalar, when well-formed.
fn unquote_single_quoted_scalar(scalar: &str) -> Option<String> {
    let inner = scalar.strip_prefix('\'')?;
    let inner = inner.strip_suffix('\'')?;
    Some(inner.replace("''", "'"))
}

/// Returns whether a quoted scalar may safely lose its quotes.
fn can_unquote_yaml_plain(content: &str) -> bool {
    !content.is_empty()
        && !content.ends_with(':')
        && !yaml_11_resolves_non_string(content)
        && is_plain_safe_unquote_content(content)
}

/// Returns whether content uses only conservative plain-safe characters.
fn is_plain_safe_unquote_content(content: &str) -> bool {
    match content.chars().next() {
        Some(first) => {
            (first.is_ascii_alphanumeric() || matches!(first, '.' | '_'))
                && content.chars().all(|character| {
                    character.is_ascii_alphanumeric()
                        || matches!(character, '.' | '_' | '-' | '+' | '/' | ':')
                })
        }
        None => false,
    }
}

/// Quotes plain scalars PyYAML's YAML 1.1 resolver would read as non-strings.
///
/// serde_yaml resolves words like `yes` and `on` as strings and leaves them
/// plain; PyYAML reads them back as booleans and single-quotes them instead.
fn quote_yaml_11_plain_scalars(body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let mut output: Vec<String> = Vec::new();
    let mut in_single_quoted = false;
    for line in &lines {
        if in_single_quoted {
            output.push(line.to_string());
            if line.ends_with('\'') {
                in_single_quoted = false;
            }
            continue;
        }
        let rebuilt = quote_yaml_plain_line(line);
        in_single_quoted = starts_multiline_single_quote(&rebuilt);
        output.push(rebuilt);
    }
    join_yaml_body_lines(&output, body)
}

/// Returns whether a rebuilt line opens a multiline single-quoted scalar.
fn starts_multiline_single_quote(line: &str) -> bool {
    match parse_yaml_scalar_line(line) {
        Some(info) => {
            info.scalar.starts_with('\'') && info.scalar.len() > 1 && !info.scalar.ends_with('\'')
        }
        None => false,
    }
}

/// Quotes the plain key and plain value of one YAML line, when ambiguous.
fn quote_yaml_plain_line(line: &str) -> String {
    quote_yaml_plain_scalar_value(&quote_yaml_plain_key(line))
}

/// Single-quotes one plain mapping key PyYAML would resolve as a non-string.
fn quote_yaml_plain_key(line: &str) -> String {
    let characters: Vec<char> = line.chars().collect();
    let indent = characters
        .iter()
        .position(|character| *character != ' ')
        .unwrap_or(characters.len());
    let (_, rest) = count_yaml_sequence_groups(&characters, indent);
    let Some(separator) = find_yaml_mapping_separator(&characters[rest..]) else {
        return line.to_string();
    };
    let key_text: String = characters[rest..rest + separator].iter().collect();
    if key_text.starts_with('\'')
        || key_text.starts_with('"')
        || !yaml_11_plain_string_needs_quotes(&key_text)
    {
        return line.to_string();
    }
    let mut quoted: String = characters[..rest].iter().collect();
    quoted.push_str(&single_quote_yaml_scalar(&key_text));
    quoted.push_str(&characters[rest + separator..].iter().collect::<String>());
    quoted
}

/// Single-quotes one plain scalar value PyYAML would resolve as a non-string.
fn quote_yaml_plain_scalar_value(line: &str) -> String {
    let Some(info) = parse_yaml_scalar_line(line) else {
        return line.to_string();
    };
    if info.scalar.starts_with('\'')
        || info.scalar.starts_with('"')
        || info.scalar.starts_with('|')
        || info.scalar.starts_with('>')
        || info.scalar.starts_with('{')
        || info.scalar.starts_with('[')
        || !yaml_11_plain_string_needs_quotes(&info.scalar)
    {
        return line.to_string();
    }
    format!("{}{}", info.prefix, single_quote_yaml_scalar(&info.scalar))
}

/// Returns the single-quoted spelling of one plain scalar.
fn single_quote_yaml_scalar(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Returns whether PyYAML's YAML 1.1 resolver reads a plain scalar as a
/// boolean, number, timestamp or other non-string tag.
fn yaml_11_resolves_non_string(value: &str) -> bool {
    matches!(
        value,
        "~" | "null"
            | "Null"
            | "NULL"
            | "="
            | "true"
            | "True"
            | "TRUE"
            | "false"
            | "False"
            | "FALSE"
            | "yes"
            | "Yes"
            | "YES"
            | "no"
            | "No"
            | "NO"
            | "on"
            | "On"
            | "ON"
            | "off"
            | "Off"
            | "OFF"
    ) || is_yaml_11_numeric(value)
        || is_yaml_11_timestamp(value)
}

/// Returns whether a plain emitted scalar was a string PyYAML would quote.
///
/// Canonical non-string spellings stay plain: they are emitted booleans,
/// nulls and numbers, and serde_yaml already quotes the corresponding
/// strings itself.
fn yaml_11_plain_string_needs_quotes(value: &str) -> bool {
    yaml_11_resolves_non_string(value) && !is_canonical_non_string_spelling(value)
}

/// Returns whether a scalar is spelled exactly as a non-string value emits.
fn is_canonical_non_string_spelling(value: &str) -> bool {
    matches!(value, "true" | "false" | "null") || is_canonical_number_spelling(value)
}

/// Returns whether a scalar is spelled exactly as its numeric value emits.
fn is_canonical_number_spelling(value: &str) -> bool {
    if let Ok(integer) = value.parse::<i64>() {
        return integer.to_string() == value;
    }
    if let Ok(integer) = value.parse::<u64>() {
        return integer.to_string() == value;
    }
    match value.parse::<f64>() {
        Ok(float) if value.contains('.') => {
            let display = format!("{float}");
            display == value || format!("{display}.0") == value
        }
        _ => false,
    }
}

/// Returns whether a plain scalar resolves to a YAML 1.1 number.
///
/// Mirrors PyYAML's int and float resolver patterns exactly: octal is
/// `0[0-7_]+`, sexagesimal groups are `[0-5]?[0-9]`, and a float exponent
/// must carry a sign.
pub(crate) fn is_yaml_11_numeric(value: &str) -> bool {
    let unsigned = value.strip_prefix(['-', '+']).unwrap_or(value);
    if unsigned.is_empty() {
        return false;
    }
    if matches!(unsigned, ".inf" | ".Inf" | ".INF") {
        return true;
    }
    if matches!(value, ".nan" | ".NaN" | ".NAN") {
        return true;
    }
    is_yaml_11_int(unsigned) || is_yaml_11_float(unsigned)
}

/// Returns whether a scalar resolves to a YAML 1.1 integer.
pub(crate) fn is_yaml_11_int(unsigned: &str) -> bool {
    if let Some(rest) = unsigned.strip_prefix("0b") {
        return is_yaml_11_digit_run(rest, 2);
    }
    if let Some(rest) = unsigned.strip_prefix("0x") {
        return is_yaml_11_digit_run(rest, 16);
    }
    is_yaml_11_octal(unsigned)
        || unsigned == "0"
        || is_nonzero_digit_run(unsigned)
        || is_yaml_11_sexagesimal_int(unsigned)
}

/// Returns whether a scalar is a YAML 1.1 octal integer (`0` then octal digits).
fn is_yaml_11_octal(text: &str) -> bool {
    match text.strip_prefix('0') {
        Some(rest) => {
            !rest.is_empty()
                && rest
                    .chars()
                    .all(|character| matches!(character, '0'..='7' | '_'))
        }
        None => false,
    }
}

/// Returns whether a scalar is a YAML 1.1 float.
pub(crate) fn is_yaml_11_float(unsigned: &str) -> bool {
    is_yaml_11_decimal_float(unsigned)
        || is_yaml_11_leading_dot_float(unsigned)
        || is_yaml_11_sexagesimal_float(unsigned)
}

/// Returns whether a scalar is a YAML 1.1 decimal float with a point.
fn is_yaml_11_decimal_float(text: &str) -> bool {
    match text.split_once('.') {
        Some((head, tail)) => is_digit_underscore_run(head) && is_yaml_11_fraction_tail(tail),
        None => false,
    }
}

/// Returns whether a float fraction tail is digits plus an optional exponent.
fn is_yaml_11_fraction_tail(tail: &str) -> bool {
    let digits = tail
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '_')
        .count();
    let rest = &tail[digits..];
    rest.is_empty() || is_yaml_11_float_exponent(rest)
}

/// Returns whether a scalar is a YAML 1.1 float spelled `.digits`.
fn is_yaml_11_leading_dot_float(text: &str) -> bool {
    match text.strip_prefix('.') {
        Some(rest) => {
            let digits = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '_')
                .count();
            let head = &rest[..digits];
            let tail = &rest[digits..];
            is_digit_underscore_run(head) && (tail.is_empty() || is_yaml_11_float_exponent(tail))
        }
        None => false,
    }
}

/// Returns whether text is a signed YAML 1.1 float exponent (`e+3`).
fn is_yaml_11_float_exponent(text: &str) -> bool {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some('e' | 'E'), Some('+' | '-')) => {
            let digits = chars.as_str();
            !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
        }
        _ => false,
    }
}

/// Returns whether a scalar is a YAML 1.1 sexagesimal integer.
fn is_yaml_11_sexagesimal_int(text: &str) -> bool {
    let parts: Vec<&str> = text.split(':').collect();
    parts.len() >= 2
        && is_nonzero_digit_run(parts[0])
        && parts[1..].iter().all(|part| is_sexagesimal_group(part))
}

/// Returns whether a scalar is a YAML 1.1 sexagesimal float.
fn is_yaml_11_sexagesimal_float(text: &str) -> bool {
    match text.split_once('.') {
        Some((head, tail)) => {
            let parts: Vec<&str> = head.split(':').collect();
            parts.len() >= 2
                && is_digit_underscore_run(parts[0])
                && parts[1..].iter().all(|part| is_sexagesimal_group(part))
                && is_digit_underscore_run_or_empty(tail)
        }
        None => false,
    }
}

/// Returns whether one sexagesimal group is `[0-5]?[0-9]`.
fn is_sexagesimal_group(text: &str) -> bool {
    match text.len() {
        1 => text.chars().all(|c| c.is_ascii_digit()),
        2 => {
            let mut chars = text.chars();
            matches!(chars.next(), Some('0'..='5'))
                && matches!(chars.next(), Some('0'..='9'))
                && chars.next().is_none()
        }
        _ => false,
    }
}

/// Returns whether every character is a digit of the radix or an underscore.
fn is_yaml_11_digit_run(text: &str, radix: u32) -> bool {
    !text.is_empty()
        && text.chars().all(|character| {
            character == '_'
                || match radix {
                    16 => character.is_ascii_hexdigit(),
                    10 => character.is_ascii_digit(),
                    8 => matches!(character, '0'..='7'),
                    2 => matches!(character, '0' | '1'),
                    _ => false,
                }
        })
}

/// Returns whether text is `[1-9][0-9_]*`.
fn is_nonzero_digit_run(text: &str) -> bool {
    match text.chars().next() {
        Some(first) => {
            matches!(first, '1'..='9') && text.chars().all(|c| c.is_ascii_digit() || c == '_')
        }
        None => false,
    }
}

/// Returns whether text is `[0-9][0-9_]*`.
fn is_digit_underscore_run(text: &str) -> bool {
    match text.chars().next() {
        Some(first) => {
            first.is_ascii_digit() && text.chars().all(|c| c.is_ascii_digit() || c == '_')
        }
        None => false,
    }
}

/// Returns whether text is `[0-9_]*` (possibly empty).
fn is_digit_underscore_run_or_empty(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_digit() || c == '_')
}

/// Returns whether a scalar resolves to a YAML 1.1 timestamp.
///
/// PyYAML accepts a plain `YYYY-MM-DD` date, or a datetime with a `T` or
/// whitespace separator and `HH:MM:SS` with optional fraction and zone.
pub(crate) fn is_yaml_11_timestamp(value: &str) -> bool {
    is_yaml_11_date(value) || is_yaml_11_datetime(value)
}

/// Returns whether a scalar is a plain `YYYY-MM-DD` date.
fn is_yaml_11_date(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    parts.len() == 3
        && matches!(
            parts.iter().map(|part| part.len()).collect::<Vec<_>>()[..],
            [4, 2, 2]
        )
        && parts
            .iter()
            .all(|part| part.chars().all(|c| c.is_ascii_digit()))
}

/// Returns whether a scalar is a YAML 1.1 datetime.
fn is_yaml_11_datetime(value: &str) -> bool {
    let characters: Vec<char> = value.chars().collect();
    let mut position = 0;
    take_yaml_digits(&characters, &mut position, 4)
        && take_yaml_char(&characters, &mut position, '-')
        && take_yaml_digits_range(&characters, &mut position, 1, 2)
        && take_yaml_char(&characters, &mut position, '-')
        && take_yaml_digits_range(&characters, &mut position, 1, 2)
        && take_yaml_datetime_separator(&characters, &mut position)
        && take_yaml_time(&characters, &mut position)
        && take_yaml_fraction(&characters, &mut position)
        && take_yaml_zone(&characters, &mut position)
}

/// Consumes exactly `count` ASCII digits, when present.
fn take_yaml_digits(chars: &[char], position: &mut usize, count: usize) -> bool {
    let mut taken = 0;
    while taken < count {
        match chars.get(*position) {
            Some(character) if character.is_ascii_digit() => {
                *position += 1;
                taken += 1;
            }
            _ => return false,
        }
    }
    true
}

/// Consumes between `minimum` and `maximum` ASCII digits, when present.
fn take_yaml_digits_range(
    chars: &[char],
    position: &mut usize,
    minimum: usize,
    maximum: usize,
) -> bool {
    let mut taken = 0;
    while taken < maximum {
        match chars.get(*position) {
            Some(character) if character.is_ascii_digit() => {
                *position += 1;
                taken += 1;
            }
            _ => break,
        }
    }
    taken >= minimum
}

/// Consumes one expected character, when present.
fn take_yaml_char(chars: &[char], position: &mut usize, expected: char) -> bool {
    match chars.get(*position) {
        Some(character) if *character == expected => {
            *position += 1;
            true
        }
        _ => false,
    }
}

/// Consumes a `T`/`t` or whitespace datetime separator, when present.
fn take_yaml_datetime_separator(chars: &[char], position: &mut usize) -> bool {
    match chars.get(*position) {
        Some('T' | 't') => {
            *position += 1;
            true
        }
        Some(' ' | '\t') => {
            while matches!(chars.get(*position), Some(' ' | '\t')) {
                *position += 1;
            }
            true
        }
        _ => false,
    }
}

/// Consumes an `HH:MM:SS` time, when present.
fn take_yaml_time(chars: &[char], position: &mut usize) -> bool {
    take_yaml_digits_range(chars, position, 1, 2)
        && take_yaml_char(chars, position, ':')
        && take_yaml_digits(chars, position, 2)
        && take_yaml_char(chars, position, ':')
        && take_yaml_digits(chars, position, 2)
}

/// Consumes an optional `.digits` fraction.
fn take_yaml_fraction(chars: &[char], position: &mut usize) -> bool {
    match chars.get(*position) {
        Some('.') => {
            *position += 1;
            while matches!(chars.get(*position), Some(c) if c.is_ascii_digit()) {
                *position += 1;
            }
            true
        }
        _ => true,
    }
}

/// Consumes an optional timezone and requires the end of the scalar.
fn take_yaml_zone(chars: &[char], position: &mut usize) -> bool {
    while matches!(chars.get(*position), Some(' ' | '\t')) {
        *position += 1;
    }
    match chars.get(*position) {
        None => true,
        Some('Z') => {
            *position += 1;
            *position == chars.len()
        }
        Some('+' | '-') => {
            *position += 1;
            take_yaml_zone_offset(chars, position)
        }
        _ => false,
    }
}

/// Consumes a numeric timezone offset and requires the end of the scalar.
fn take_yaml_zone_offset(chars: &[char], position: &mut usize) -> bool {
    if !take_yaml_digits_range(chars, position, 1, 2) {
        return false;
    }
    match chars.get(*position) {
        None => true,
        Some(':') => {
            *position += 1;
            take_yaml_digits(chars, position, 2) && *position == chars.len()
        }
        _ => false,
    }
}

/// Joins processed YAML lines, keeping the body's final newline.
fn join_yaml_body_lines(lines: &[String], original: &str) -> String {
    let mut joined = lines.join("\n");
    if original.ends_with('\n') {
        joined.push('\n');
    }
    joined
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
        return Err(OutputError::new(build_templated_text(
            keys::DUPLICATE_EMITTER_OUTPUT_MESSAGE,
            &[("{}", duplicate.as_str())],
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
pub fn render_all(config: &Config, repository_root: &Path) -> Result<RenderedOutputs, RenderError> {
    let mut outputs = RenderedOutputs::new();
    outputs.insert(
        keys::OUTPUT_SSH_CONFIG.to_string(),
        render_ssh_config(config)?,
    );
    outputs.insert(
        keys::OUTPUT_HOSTS_JSON.to_string(),
        render_deploy_hosts_json(config)?,
    );
    outputs.insert(
        keys::OUTPUT_SYNC_HOSTS_TSV.to_string(),
        render_deploy_sync_hosts_tsv(config)?,
    );
    if config.routes.is_some() {
        outputs.insert(
            keys::OUTPUT_ROUTES_JSON.to_string(),
            render_routes_json(config)?,
        );
        outputs.insert(
            keys::OUTPUT_INGRESS_HOSTS_TSV.to_string(),
            render_ingress_hosts_tsv(config)?,
        );
    }
    if !config.probes.is_empty()
        || config.routes.is_some()
        || config.workloads.contains_key(keys::OBSERVABILITY_PROJECT)
    {
        outputs.insert(
            keys::OUTPUT_TARGETS_YML.to_string(),
            render_targets_yaml(config)?,
        );
    }
    add_outputs(&mut outputs, &render_otti_agent_outputs(config)?)?;
    if config.routes.is_some() {
        add_outputs(
            &mut outputs,
            &crate::render_ingress::render_ingress_outputs(config)?,
        )?;
    }
    add_outputs(
        &mut outputs,
        &crate::render_workloads::render_workload_outputs(config, repository_root)?,
    )?;
    Ok(outputs)
}

/// Returns one path as display text for an output error message.
fn path_text(path: &Path) -> String {
    path.display().to_string()
}

/// Fails with one templated output path message.
fn fail_output_path(message: &str, path: &Path) -> OutputError {
    OutputError::new(build_templated_text(
        message,
        &[("{path}", &path_text(path))],
    ))
}

/// Fails with one templated output path and error message.
fn fail_output_path_error(message: &str, path: &Path, error: &str) -> OutputError {
    OutputError::new(build_templated_text(
        message,
        &[("{path}", &path_text(path)), ("{error}", error)],
    ))
}

/// Checks the output directory itself before any file is written.
fn check_output_directory(
    outputs: &RenderedOutputs,
    out_directory: &Path,
) -> Result<(), OutputError> {
    if out_directory.is_symlink() {
        return Err(fail_output_path(
            keys::OUTPUT_PATH_SYMLINK_MESSAGE,
            out_directory,
        ));
    }
    if !out_directory.exists() {
        match std::fs::create_dir_all(out_directory) {
            Ok(()) => {}
            Err(error) => {
                return Err(fail_output_path_error(
                    keys::CANNOT_CREATE_OUTPUT_DIRECTORY_MESSAGE,
                    out_directory,
                    &error.to_string(),
                ));
            }
        }
        return Ok(());
    }
    if !out_directory.is_dir() {
        return Err(fail_output_path(
            keys::OUTPUT_PATH_NOT_DIRECTORY_MESSAGE,
            out_directory,
        ));
    }
    for relative_path in outputs.keys() {
        check_output_path_components(out_directory, relative_path)?;
    }
    let mut entries = match std::fs::read_dir(out_directory) {
        Ok(entries) => entries,
        Err(error) => {
            return Err(fail_output_path_error(
                keys::PATH_ERROR_MESSAGE,
                out_directory,
                &error.to_string(),
            ));
        }
    };
    if entries.next().is_some() {
        return Err(fail_output_path(
            keys::OUTPUT_DIRECTORY_NOT_EMPTY_MESSAGE,
            out_directory,
        ));
    }
    Ok(())
}

/// Checks every existing component of one output path for symlinks.
fn check_output_path_components(
    out_directory: &Path,
    relative_path: &str,
) -> Result<(), OutputError> {
    let mut candidate = out_directory.to_path_buf();
    for component in Path::new(relative_path).components() {
        if component == Component::CurDir {
            continue;
        }
        candidate.push(component);
        if candidate.is_symlink() {
            return Err(fail_output_path(
                keys::OUTPUT_PATH_SYMLINK_MESSAGE,
                &candidate,
            ));
        }
    }
    Ok(())
}

/// Creates the parent directories of one output path, refusing symlinks.
fn ensure_output_parents(out_directory: &Path, relative_path: &Path) -> Result<(), OutputError> {
    let mut parent = out_directory.to_path_buf();
    let parent_relative = relative_path.parent().unwrap_or(Path::new(""));
    for component in parent_relative.components() {
        if component == Component::CurDir {
            continue;
        }
        parent.push(component);
        if parent.is_symlink() {
            return Err(fail_output_path(
                keys::REFUSING_SYMLINK_WRITE_MESSAGE,
                &parent,
            ));
        }
        match parent.exists() {
            true if !parent.is_dir() => {
                return Err(fail_output_path(
                    keys::OUTPUT_PATH_NOT_DIRECTORY_MESSAGE,
                    &parent,
                ));
            }
            true => {}
            false => {
                if let Err(error) = std::fs::create_dir(&parent) {
                    return Err(fail_output_path_error(
                        keys::CANNOT_CREATE_DIRECTORY_MESSAGE,
                        &parent,
                        &error.to_string(),
                    ));
                }
            }
        }
        if parent.is_symlink() || !parent.is_dir() {
            return Err(fail_output_path(
                keys::OUTPUT_PATH_NOT_DIRECTORY_MESSAGE,
                &parent,
            ));
        }
    }
    Ok(())
}

/// Returns whether one relative output path is unsafe to write.
fn is_invalid_output_path(relative_path: &Path) -> bool {
    let mut has_normal = false;
    for component in relative_path.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    !has_normal
}

/// Returns the Python-normalized form of one relative output path.
///
/// Mirrors `pathlib.Path`: `.` segments and trailing separators vanish,
/// leaving only the normal components Python would join and open.
fn get_normalized_relative_path(relative_path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in relative_path.components() {
        if let Component::Normal(part) = component {
            normalized.push(part);
        }
    }
    normalized
}

/// Returns the `pathlib.Path` normalization of the output directory.
///
/// Rebuilding from components drops trailing separators, which would
/// otherwise make `is_symlink` dereference a link instead of seeing it.
fn normalize_output_directory(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::RootDir => normalized.push(keys::PATH_SEPARATOR),
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::ParentDir => normalized.push(Component::ParentDir.as_os_str()),
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        normalized
    }
}

/// Writes one rendered output file without overwriting anything.
fn write_one_output(
    out_directory: &Path,
    relative_path: &str,
    text: &str,
) -> Result<(), OutputError> {
    let relative = Path::new(relative_path);
    if is_invalid_output_path(relative) {
        return Err(OutputError::new(build_templated_text(
            keys::INVALID_OUTPUT_PATH_MESSAGE,
            &[
                ("{path}", &path_text(out_directory)),
                ("{relative_path}", relative_path),
            ],
        )));
    }
    ensure_output_parents(out_directory, relative)?;
    let path = out_directory.join(get_normalized_relative_path(relative));
    if path.is_symlink() {
        return Err(fail_output_path(keys::OUTPUT_PATH_SYMLINK_MESSAGE, &path));
    }
    let mut stream = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(stream) => stream,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(fail_output_path(keys::OUTPUT_PATH_EXISTS_MESSAGE, &path));
        }
        Err(error) => {
            return Err(fail_output_path_error(
                keys::CANNOT_WRITE_OUTPUT_MESSAGE,
                &path,
                &error.to_string(),
            ));
        }
    };
    match stream.write_all(text.as_bytes()) {
        Ok(()) => Ok(()),
        Err(error) => Err(fail_output_path_error(
            keys::CANNOT_WRITE_OUTPUT_MESSAGE,
            &path,
            &error.to_string(),
        )),
    }
}

/// Writes rendered outputs into a new or empty non-symlink directory.
pub fn write_outputs(
    outputs: &RenderedOutputs,
    out_directory: &Path,
) -> Result<Vec<String>, OutputError> {
    let out_directory = normalize_output_directory(out_directory);
    check_output_directory(outputs, &out_directory)?;
    if out_directory.is_symlink() || !out_directory.is_dir() {
        return Err(fail_output_path(
            keys::OUTPUT_PATH_NOT_DIRECTORY_MESSAGE,
            &out_directory,
        ));
    }
    let mut written = Vec::new();
    for (relative_path, text) in outputs {
        write_one_output(&out_directory, relative_path, text)?;
        written.push(relative_path.clone());
    }
    Ok(written)
}

/// Returns a required field's string value, empty when absent or not text.
pub(crate) fn get_string_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Returns an optional field's string value.
pub(crate) fn get_optional_string_field_value(value: &Value, key: &str) -> Option<String> {
    let object = value.as_object()?;
    get_optional_string_field(object, key)
}

/// Returns a field's object value, when it is a mapping.
fn get_object_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|field| field.is_object())
}

/// Returns a field's non-null object value, when present.
pub(crate) fn get_optional_object_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|field| !field.is_null())
}

/// Returns a cloned field value, null when absent.
pub(crate) fn get_field_value(value: &Value, key: &str) -> Value {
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
pub(crate) fn get_role_host_id(config: &Config, role_key: &str) -> String {
    match config.instance.get(keys::ROLES_KEY) {
        Some(roles) => get_string_field(roles, role_key),
        None => String::new(),
    }
}

/// Fallback empty object returned for a role with no matching host document.
static EMPTY_HOST: OnceLock<Value> = OnceLock::new();

/// Returns the host document assigned to one instance role.
pub(crate) fn get_role_host<'a>(config: &'a Config, role_key: &str) -> &'a Value {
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
pub(crate) fn format_json_document(document: &Value) -> String {
    let text = serde_json::to_string_pretty(document).unwrap_or_default();
    format!("{text}{}", keys::LINE_ENDING)
}

/// Joins lines with the rendered line ending and terminates the last line.
pub(crate) fn join_lines(lines: &[String]) -> String {
    format!("{}{}", lines.join(keys::LINE_ENDING), keys::LINE_ENDING)
}
