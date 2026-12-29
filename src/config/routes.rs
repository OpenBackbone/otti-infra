//! Routes, protected routes and OIDC client validation.

use super::fields::{
    get_array_field, get_field, get_object, get_optional_array_field, get_optional_bool_field,
    get_optional_string_field, get_required_string_field, insert_optional_bool_field,
    load_checked_document, require_unique,
};
use super::probes::{get_route_project, get_routes_by_name, host_has_address};
use super::workloads::get_hostname_label_pattern;
use super::{BTreeMap, ConfigError, Map, Path, Value, fail, keys};
use std::collections::HashSet;

/// Shared inputs and seen sets for parsing one routes document.
struct RouteParseState<'a> {
    zone: &'a str,
    portal_host: String,
    portal: bool,
    reserved_labels: HashSet<String>,
    hostname_pattern: &'a regex::Regex,
    hosts_by_id: &'a BTreeMap<String, Value>,
    workloads: &'a BTreeMap<String, Value>,
    seen_hostnames: HashSet<String>,
    seen_names: HashSet<String>,
    seen_compose_services: HashSet<(String, String)>,
    management_routes: usize,
}

/// Validates the hostname of one route and claims it as seen.
fn validate_route_hostname(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<String, ConfigError> {
    let hostname = get_required_string_field(raw_object, keys::HOSTNAME_KEY, prefix)?;
    let (label, suffix) = hostname.split_once('.').unwrap_or((hostname.as_str(), ""));
    if !hostname.contains('.') || suffix != state.zone || !state.hostname_pattern.is_match(label) {
        return Err(fail(format!(
            "{prefix}.hostname: route `{hostname}`: hostname must be \
             one label under zone `{}`",
            state.zone
        )));
    }
    if hostname == state.portal_host {
        return Err(fail(format!(
            "{prefix}.hostname: route hostname `{hostname}` is reserved"
        )));
    }
    if state.reserved_labels.contains(label) {
        return Err(fail(format!(
            "{prefix}.hostname: route hostname `{hostname}` is reserved \
             by reserved_hostnames"
        )));
    }
    require_unique(
        &mut state.seen_hostnames,
        &hostname,
        &format!("{prefix}.hostname"),
        "route hostname",
    )?;
    Ok(hostname)
}

/// Returns the name of one route, claiming it as seen when it has one.
fn get_route_name(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<Option<String>, ConfigError> {
    let name = get_optional_string_field(raw_object, keys::NAME_KEY);
    if let Some(route_name) = &name {
        require_unique(
            &mut state.seen_names,
            route_name,
            &format!("{prefix}.name"),
            "route name",
        )?;
    }
    Ok(name)
}

/// The validated access fields of one route.
struct RouteAccessValues {
    via: String,
    bypass_paths: Vec<Value>,
    allow_groups: Vec<Value>,
}

/// Rejects a second traefik_management route and its access violations.
fn validate_traefik_management_route(
    state: &mut RouteParseState,
    prefix: &str,
    hostname: &str,
    access: &str,
    bypass_paths: &[Value],
) -> Result<(), ConfigError> {
    state.management_routes += 1;
    if state.management_routes > 1 {
        return Err(fail(format!(
            "{prefix}.via: only one `traefik_management` route is allowed"
        )));
    }
    if access != keys::ACCESS_BROWSER_MFA {
        return Err(fail(format!(
            "{prefix}.access: route `{hostname}` via \
             traefik_management must use browser-mfa"
        )));
    }
    if !bypass_paths.is_empty() {
        return Err(fail(format!(
            "{prefix}.mfa_bypass_paths: route `{hostname}` via \
             traefik_management forbids mfa_bypass_paths"
        )));
    }
    Ok(())
}

/// Shared per-entry inputs for validating one route entry's sub-sections.
struct RouteEntryContext<'a> {
    raw: &'a Map<String, Value>,
    prefix: &'a str,
    hostname: &'a str,
}

/// Validates the via, access and group fields of one route.
fn validate_route_access(
    state: &mut RouteParseState,
    entry: &RouteEntryContext<'_>,
) -> Result<RouteAccessValues, ConfigError> {
    let RouteEntryContext {
        raw: raw_object,
        prefix,
        hostname,
    } = *entry;
    let via = get_required_string_field(raw_object, keys::VIA_KEY, prefix)?;
    let access = get_required_string_field(raw_object, keys::ACCESS_KEY, prefix)?;
    let bypass_paths: Vec<Value> =
        get_optional_array_field(raw_object, keys::MFA_BYPASS_PATHS_KEY).to_vec();
    if access == keys::ACCESS_BROWSER_MFA && !state.portal {
        return Err(fail(format!(
            "{prefix}.access: route `{hostname}` browser-mfa \
             requires the login portal"
        )));
    }
    if via == keys::VIA_TRAEFIK_MANAGEMENT {
        validate_traefik_management_route(state, prefix, hostname, &access, &bypass_paths)?;
    }
    let allow_groups: Vec<Value> =
        get_optional_array_field(raw_object, keys::ALLOW_GROUPS_KEY).to_vec();
    if !allow_groups.is_empty() && access != keys::ACCESS_BROWSER_MFA {
        return Err(fail(format!(
            "{prefix}.allow_groups: route `{hostname}` allow_groups \
             requires access browser-mfa"
        )));
    }
    if !allow_groups.is_empty() && via == keys::VIA_TRAEFIK_MANAGEMENT {
        return Err(fail(format!(
            "{prefix}.allow_groups: route `{hostname}` via \
             traefik_management forbids allow_groups"
        )));
    }
    Ok(RouteAccessValues {
        via,
        bypass_paths,
        allow_groups,
    })
}

/// Builds the normalized target block of one route.
fn build_route_target_value(
    target_object: &Map<String, Value>,
    target_host: String,
    target_path: Value,
    prefix: &str,
) -> Result<Value, ConfigError> {
    let mut target = Map::new();
    target.insert(keys::HOST_KEY.to_string(), Value::String(target_host));
    target.insert(
        keys::PORT_KEY.to_string(),
        get_field(target_object, keys::PORT_KEY, prefix)?.clone(),
    );
    target.insert(
        keys::SCHEME_KEY.to_string(),
        target_object
            .get(keys::SCHEME_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::DEFAULT_TARGET_SCHEME.to_string())),
    );
    target.insert(keys::PATH_KEY.to_string(), target_path);
    Ok(Value::Object(target))
}

/// Rejects a fixed Traefik file name claimed by a named route.
fn validate_traefik_file_name(
    prefix: &str,
    hostname: &str,
    name: &Option<String>,
) -> Result<(), ConfigError> {
    if name
        .as_deref()
        .is_some_and(|route_name| keys::RESERVED_TRAEFIK_FILE_NAMES.contains(&route_name))
    {
        return Err(fail(format!(
            "{prefix}.name: route `{hostname}` fixed Traefik file \
             name `{}` is reserved",
            name.as_deref().unwrap_or_default()
        )));
    }
    Ok(())
}

/// Parses the target block of one route, when it has one.
fn parse_route_target(
    state: &RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
    via: &str,
    name: &Option<String>,
) -> Result<Value, ConfigError> {
    let Some(target_raw) = raw_object
        .get(keys::TARGET_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let target_object = get_object(target_raw, prefix)?;
    let target_host = get_required_string_field(target_object, keys::HOST_KEY, prefix)?;
    let Some(target_host_value) = state.hosts_by_id.get(&target_host) else {
        return Err(fail(format!(
            "{prefix}.target.host: route `{hostname}` target \
             references unknown host `{target_host}`"
        )));
    };
    if !host_has_address(target_host_value, keys::MESH_KEY) {
        return Err(fail(format!(
            "{prefix}.target.host: route `{hostname}`: target host \
             `{target_host}` has no mesh address"
        )));
    }
    let target_path = target_object
        .get(keys::PATH_KEY)
        .cloned()
        .unwrap_or(Value::Null);
    if via == keys::VIA_TRAEFIK && !target_path.is_null() && target_path.as_str() != Some("/") {
        return Err(fail(format!(
            "{prefix}.target.path: route `{hostname}` Traefik target \
             must be an HTTP(S) origin without a path"
        )));
    }
    let target_value = build_route_target_value(target_object, target_host, target_path, prefix)?;
    if via == keys::VIA_TRAEFIK {
        validate_traefik_file_name(prefix, hostname, name)?;
    }
    Ok(target_value)
}

/// Parses the compose block of one route, when it has one.
fn parse_route_compose(
    state: &mut RouteParseState,
    entry: &RouteEntryContext<'_>,
) -> Result<Value, ConfigError> {
    let RouteEntryContext {
        raw: raw_object,
        prefix,
        hostname,
    } = *entry;
    let Some(compose_raw) = raw_object
        .get(keys::COMPOSE_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let compose_object = get_object(compose_raw, prefix)?;
    let project = get_required_string_field(compose_object, keys::PROJECT_KEY, prefix)?;
    let Some(workload) = state.workloads.get(&project) else {
        return Err(fail(format!(
            "{prefix}.compose.project: route `{hostname}` compose \
             references unknown workload `{project}`"
        )));
    };
    let workload_host_id = workload
        .get(keys::HOST_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let workload_host = state
        .hosts_by_id
        .get(&workload_host_id)
        .expect("workload host validated during workload load");
    if !host_has_address(workload_host, keys::MESH_KEY) {
        return Err(fail(format!(
            "{prefix}.compose.project: route `{hostname}`: target \
             host `{workload_host_id}` has no mesh address"
        )));
    }
    let service = get_required_string_field(compose_object, keys::SERVICE_KEY, prefix)?;
    if !state
        .seen_compose_services
        .insert((project.clone(), service.clone()))
    {
        return Err(fail(format!(
            "{prefix}.compose.service: duplicate compose service \
             `{project}/{service}`"
        )));
    }
    Ok(Value::Object(compose_object.clone()))
}

/// Parses the workload block of one route, when it has one.
fn parse_route_workload(
    state: &RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
    compose_value: &Value,
    target_value: &Value,
) -> Result<Value, ConfigError> {
    let Some(workload_raw) = raw_object
        .get(keys::WORKLOAD_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let workload_object = get_object(workload_raw, prefix)?;
    if !compose_value.is_null() || target_value.is_null() {
        return Err(fail(format!(
            "{prefix}.workload: route `{hostname}` workload requires \
             a fixed target and no compose block"
        )));
    }
    let workload_project = get_required_string_field(workload_object, keys::PROJECT_KEY, prefix)?;
    if !state.workloads.contains_key(&workload_project) {
        return Err(fail(format!(
            "{prefix}.workload.project: route `{hostname}` workload \
             references unknown workload `{workload_project}`"
        )));
    }
    Ok(Value::Object(workload_object.clone()))
}

/// The compose, target and workload blocks of one normalized route.
struct RouteBlockValues {
    compose_value: Value,
    target_value: Value,
    workload_value: Value,
}

/// Fills the pass-through fields of a route with their defaults.
fn insert_route_passthrough_fields(route: &mut Map<String, Value>) {
    route.insert(
        keys::PROBE_SERVICE_KEY.to_string(),
        route
            .get(keys::PROBE_SERVICE_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    route.insert(
        keys::NATIVE_REASON_KEY.to_string(),
        route
            .get(keys::NATIVE_REASON_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    route.insert(
        keys::PROBE_PATH_KEY.to_string(),
        route
            .get(keys::PROBE_PATH_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::DEFAULT_PROBE_PATH.to_string())),
    );
    route.insert(
        keys::LABEL_KEY.to_string(),
        route.get(keys::LABEL_KEY).cloned().unwrap_or(Value::Null),
    );
    route.insert(
        keys::NOTE_KEY.to_string(),
        route.get(keys::NOTE_KEY).cloned().unwrap_or(Value::Null),
    );
}

/// Builds the normalized document of one route from its parsed parts.
fn build_route_value(
    mut route: Map<String, Value>,
    name: Option<String>,
    bypass_paths: Vec<Value>,
    allow_groups: Vec<Value>,
    probe_module: Option<String>,
    blocks: RouteBlockValues,
) -> Value {
    route.insert(
        keys::NAME_KEY.to_string(),
        name.map(Value::String).unwrap_or(Value::Null),
    );
    route.insert(keys::COMPOSE_KEY.to_string(), blocks.compose_value);
    route.insert(keys::TARGET_KEY.to_string(), blocks.target_value);
    insert_route_passthrough_fields(&mut route);
    route.insert(
        keys::MFA_BYPASS_PATHS_KEY.to_string(),
        Value::Array(bypass_paths),
    );
    route.insert(
        keys::ALLOW_GROUPS_KEY.to_string(),
        Value::Array(allow_groups),
    );
    route.insert(
        keys::PROBE_MODULE_KEY.to_string(),
        probe_module.map(Value::String).unwrap_or(Value::Null),
    );
    route.insert(keys::WORKLOAD_KEY.to_string(), blocks.workload_value);
    Value::Object(route)
}

/// Parses one route entry into its normalized document.
fn parse_route_entry(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<Value, ConfigError> {
    let hostname = validate_route_hostname(state, raw_object, prefix)?;
    let name = get_route_name(state, raw_object, prefix)?;
    let entry = RouteEntryContext {
        raw: raw_object,
        prefix,
        hostname: &hostname,
    };
    let access_values = validate_route_access(state, &entry)?;
    let target_value = parse_route_target(
        state,
        raw_object,
        prefix,
        &hostname,
        &access_values.via,
        &name,
    )?;
    let compose_value = parse_route_compose(state, &entry)?;
    let workload_value = parse_route_workload(
        state,
        raw_object,
        prefix,
        &hostname,
        &compose_value,
        &target_value,
    )?;
    let probe_module = get_optional_string_field(raw_object, keys::PROBE_MODULE_KEY);
    if probe_module.as_deref() == Some(keys::MODULE_TCP_CONNECT) {
        return Err(fail(format!(
            "{prefix}.probe_module: route `{hostname}` probe module \
             must be an HTTP module"
        )));
    }
    Ok(build_route_value(
        raw_object.clone(),
        name,
        access_values.bypass_paths,
        access_values.allow_groups,
        probe_module,
        RouteBlockValues {
            compose_value,
            target_value,
            workload_value,
        },
    ))
}

/// Returns the routes a protected entry references and that match its hostname.
fn get_protected_route_matches<'a>(
    routes: &'a [Value],
    entry_route: &str,
    entry_hostname: &Option<String>,
    prefix: &str,
) -> Result<Vec<&'a Value>, ConfigError> {
    let references: Vec<&Value> = routes
        .iter()
        .filter(|route| {
            route.get(keys::NAME_KEY).and_then(Value::as_str) == Some(entry_route)
                || get_route_project(route, keys::COMPOSE_KEY) == Some(entry_route)
        })
        .collect();
    if references.is_empty() {
        return Err(fail(format!(
            "{prefix}.route: protected route `{entry_route}` \
             references unknown route"
        )));
    }
    let matches: Vec<&Value> = references
        .iter()
        .copied()
        .filter(|route| {
            entry_hostname.is_none()
                || route
                    .get(keys::HOSTNAME_KEY)
                    .and_then(Value::as_str)
                    .map(|hostname| hostname.split('.').next().unwrap_or_default())
                    == entry_hostname.as_deref()
        })
        .collect();
    if matches.is_empty() {
        let hostname = references[0]
            .get(keys::HOSTNAME_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Err(fail(format!(
            "{prefix}.hostname: protected route `{hostname}` \
             requires hostname label `{}`",
            entry_hostname.as_deref().unwrap_or_default()
        )));
    }
    Ok(matches)
}

/// Rejects a matched route whose target disagrees with a protected entry.
fn validate_protected_route_target(
    route: &Value,
    prefix: &str,
    hostname: &str,
    target: &Value,
) -> Result<(), ConfigError> {
    let required_host = target
        .get(keys::HOST_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let required_port = target.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
    let route_target = route.get(keys::TARGET_KEY).filter(|value| !value.is_null());
    let matches_target = route_target.is_some_and(|actual| {
        actual.get(keys::HOST_KEY).and_then(Value::as_str) == Some(required_host)
            && actual.get(keys::PORT_KEY) == Some(&required_port)
    });
    if !matches_target {
        return Err(fail(format!(
            "{prefix}.target: protected route `{hostname}` \
             requires target `{required_host}:{required_port}`"
        )));
    }
    Ok(())
}

/// Rejects a matched route that disagrees with a protected entry.
fn validate_protected_route_match(
    route: &Value,
    prefix: &str,
    required_via: &Option<String>,
    required_access: &Option<String>,
    entry_allow_bypass: bool,
    target: &Option<Value>,
) -> Result<(), ConfigError> {
    let hostname = route
        .get(keys::HOSTNAME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if let Some(required_via) = required_via
        && route.get(keys::VIA_KEY).and_then(Value::as_str) != Some(required_via.as_str())
    {
        return Err(fail(format!(
            "{prefix}.via: protected route `{hostname}` \
             requires via `{required_via}`"
        )));
    }
    if let Some(required_access) = required_access
        && route.get(keys::ACCESS_KEY).and_then(Value::as_str) != Some(required_access.as_str())
    {
        return Err(fail(format!(
            "{prefix}.access: protected route `{hostname}` \
             requires access `{required_access}`"
        )));
    }
    let route_bypass = route
        .get(keys::MFA_BYPASS_PATHS_KEY)
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    if !entry_allow_bypass && route_bypass {
        return Err(fail(format!(
            "{prefix}.allow_mfa_bypass: protected route `{hostname}` \
             forbids mfa_bypass_paths"
        )));
    }
    if let Some(required_target) = target {
        validate_protected_route_target(route, prefix, &hostname, required_target)?;
    }
    Ok(())
}

/// Builds the normalized document of one protected route entry.
fn build_protected_route_value(
    entry_route: String,
    entry_hostname: Option<String>,
    entry_via: Option<String>,
    entry_access: Option<String>,
    entry_allow_bypass: bool,
    target: Option<Value>,
) -> Value {
    let mut entry = Map::new();
    entry.insert(keys::ROUTE_KEY.to_string(), Value::String(entry_route));
    entry.insert(
        keys::HOSTNAME_KEY.to_string(),
        entry_hostname.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::VIA_KEY.to_string(),
        entry_via.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::ACCESS_KEY.to_string(),
        entry_access.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::ALLOW_MFA_BYPASS_KEY.to_string(),
        Value::Bool(entry_allow_bypass),
    );
    entry.insert(keys::TARGET_KEY.to_string(), target.unwrap_or(Value::Null));
    Value::Object(entry)
}

/// Rejects a protected entry whose target host is unknown.
fn validate_protected_target_host(
    raw_object: &Map<String, Value>,
    target: &Option<Value>,
    hosts_by_id: &BTreeMap<String, Value>,
    prefix: &str,
) -> Result<(), ConfigError> {
    if let Some(target_value) = target {
        let target_host = target_value
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !hosts_by_id.contains_key(target_host) {
            return Err(fail(format!(
                "{prefix}.target.host: protected route `{}` target \\
                 references unknown host `{target_host}`",
                raw_object
                    .get(keys::ROUTE_KEY)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )));
        }
    }
    Ok(())
}

/// Parses one protected route entry into its normalized document.
fn parse_protected_route(
    raw: &Value,
    index: usize,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: &[Value],
) -> Result<Value, ConfigError> {
    let prefix = format!(
        "{}: {}[{index}]",
        path.display(),
        keys::PROTECTED_ROUTES_JSON_PATH
    );
    let raw_object = get_object(raw, &prefix)?;
    let target = raw_object
        .get(keys::TARGET_KEY)
        .filter(|value| !value.is_null())
        .cloned();
    validate_protected_target_host(raw_object, &target, hosts_by_id, &prefix)?;
    let entry_route = get_required_string_field(raw_object, keys::ROUTE_KEY, &prefix)?;
    let entry_hostname = get_optional_string_field(raw_object, keys::HOSTNAME_KEY);
    let entry_via = get_optional_string_field(raw_object, keys::VIA_KEY);
    let entry_access = get_optional_string_field(raw_object, keys::ACCESS_KEY);
    let entry_allow_bypass = raw_object
        .get(keys::ALLOW_MFA_BYPASS_KEY)
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let matches = get_protected_route_matches(routes, &entry_route, &entry_hostname, &prefix)?;
    for route in &matches {
        validate_protected_route_match(
            route,
            &prefix,
            &entry_via,
            &entry_access,
            entry_allow_bypass,
            &target,
        )?;
    }
    Ok(build_protected_route_value(
        entry_route,
        entry_hostname,
        entry_via,
        entry_access,
        entry_allow_bypass,
        target,
    ))
}

/// Parses every protected route entry of a routes document.
fn parse_protected_routes(
    document_object: &Map<String, Value>,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: &[Value],
) -> Result<Vec<Value>, ConfigError> {
    let mut protected_routes: Vec<Value> = Vec::new();
    for (index, raw) in get_optional_array_field(document_object, keys::PROTECTED_ROUTES_KEY)
        .iter()
        .enumerate()
    {
        protected_routes.push(parse_protected_route(
            raw,
            index,
            path,
            hosts_by_id,
            routes,
        )?);
    }
    Ok(protected_routes)
}

/// Parses one OIDC client entry into its normalized document.
fn parse_oidc_client(
    raw: &Value,
    index: usize,
    path: &Path,
    route_by_name: &BTreeMap<String, Value>,
    seen_client_ids: &mut HashSet<String>,
) -> Result<Value, ConfigError> {
    let prefix = format!(
        "{}: {}[{index}]",
        path.display(),
        keys::OIDC_CLIENTS_JSON_PATH
    );
    let mut client = get_object(raw, &prefix)?.clone();
    let client_id = get_required_string_field(&client, keys::ID_KEY, &prefix)?;
    require_unique(
        seen_client_ids,
        &client_id,
        &format!("{prefix}.id"),
        "OIDC client id",
    )?;
    let route_name = get_required_string_field(&client, keys::ROUTE_KEY, &prefix)?;
    if !route_by_name.contains_key(&route_name) {
        return Err(fail(format!(
            "{prefix}.route: OIDC client `{client_id}` references \
             unknown route `{route_name}`"
        )));
    }
    client.insert(
        keys::ALLOW_GROUPS_KEY.to_string(),
        Value::Array(get_optional_array_field(&client.clone(), keys::ALLOW_GROUPS_KEY).to_vec()),
    );
    Ok(Value::Object(client))
}

/// Parses every OIDC client entry of a routes document.
fn parse_oidc_clients(
    document_object: &Map<String, Value>,
    path: &Path,
    route_by_name: &BTreeMap<String, Value>,
    seen_client_ids: &mut HashSet<String>,
) -> Result<Vec<Value>, ConfigError> {
    let mut oidc_clients: Vec<Value> = Vec::new();
    for (index, raw) in get_optional_array_field(document_object, keys::OIDC_CLIENTS_KEY)
        .iter()
        .enumerate()
    {
        oidc_clients.push(parse_oidc_client(
            raw,
            index,
            path,
            route_by_name,
            seen_client_ids,
        )?);
    }
    Ok(oidc_clients)
}

/// Builds the normalized routes document from its parsed parts.
fn build_routes_document(
    document_object: &Map<String, Value>,
    portal: bool,
    reserved_labels: HashSet<String>,
    oidc_clients: Vec<Value>,
    protected_routes: Vec<Value>,
    routes: Vec<Value>,
) -> Result<Value, ConfigError> {
    let mut normalized = Map::new();
    normalized.insert(keys::PORTAL_KEY.to_string(), Value::Bool(portal));
    insert_optional_bool_field(&mut normalized, document_object, keys::METRICS_KEY);
    normalized.insert(
        keys::SESSION_COOKIE_KEY.to_string(),
        get_field(
            document_object,
            keys::SESSION_COOKIE_KEY,
            keys::ROUTES_DOCUMENT_LABEL,
        )?
        .clone(),
    );
    normalized.insert(
        keys::TRAEFIK_LABEL_KEY.to_string(),
        get_field(
            document_object,
            keys::TRAEFIK_LABEL_KEY,
            keys::ROUTES_DOCUMENT_LABEL,
        )?
        .clone(),
    );
    insert_optional_bool_field(&mut normalized, document_object, keys::WILDCARD_CERT_KEY);
    let mut reserved: Vec<String> = reserved_labels.into_iter().collect();
    reserved.sort();
    normalized.insert(
        keys::RESERVED_HOSTNAMES_KEY.to_string(),
        Value::Array(reserved.into_iter().map(Value::String).collect()),
    );
    normalized.insert(
        keys::OIDC_CLIENTS_KEY.to_string(),
        Value::Array(oidc_clients),
    );
    normalized.insert(
        keys::PROTECTED_ROUTES_KEY.to_string(),
        Value::Array(protected_routes),
    );
    normalized.insert(keys::ROUTES_KEY.to_string(), Value::Array(routes));
    Ok(Value::Object(normalized))
}

/// Rejects a routes document when the instance lacks a required field.
fn validate_instance_for_routes(
    instance_object: &Map<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    for required_field in [keys::ZONE_KEY, keys::OWNER_KEY] {
        if !instance_object.contains_key(required_field) {
            return Err(fail(format!(
                "{}: routes.yaml requires instance.yaml `{required_field}`",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Returns the reserved hostname labels declared by a routes document.
fn get_reserved_labels(document_object: &Map<String, Value>) -> HashSet<String> {
    get_optional_array_field(document_object, keys::RESERVED_HOSTNAMES_KEY)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// Parses every route entry of a routes document.
fn parse_route_entries(
    state: &mut RouteParseState,
    document_object: &Map<String, Value>,
    path: &Path,
) -> Result<Vec<Value>, ConfigError> {
    let mut routes: Vec<Value> = Vec::new();
    for (index, raw) in get_array_field(
        document_object,
        keys::ROUTES_KEY,
        keys::ROUTES_DOCUMENT_LABEL,
    )?
    .iter()
    .enumerate()
    {
        let prefix = format!("{}: {}[{index}]", path.display(), keys::ROUTES_JSON_PATH);
        let raw_object = get_object(raw, &prefix)?.clone();
        routes.push(parse_route_entry(state, &raw_object, &prefix)?);
    }
    Ok(routes)
}

/// Loads, validates and normalizes the optional `routes.yaml`.
pub(super) fn parse_routes(
    config_directory: &Path,
    instance: &Value,
    hosts_by_id: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Option<Value>, ConfigError> {
    let path = config_directory.join(keys::ROUTES_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let instance_object = get_object(instance, keys::INSTANCE_DOCUMENT_LABEL)?;
    validate_instance_for_routes(instance_object, &path)?;
    let document = load_checked_document(&path, keys::SCHEMA_ROUTES)?;
    let document_object = get_object(&document, keys::ROUTES_DOCUMENT_LABEL)?;
    let zone = get_required_string_field(
        instance_object,
        keys::ZONE_KEY,
        keys::INSTANCE_DOCUMENT_LABEL,
    )?;
    let reserved_labels = get_reserved_labels(document_object);
    let portal = get_optional_bool_field(document_object, keys::PORTAL_KEY);
    let hostname_pattern = get_hostname_label_pattern();
    let mut state = RouteParseState {
        zone: &zone,
        portal_host: format!("login.{zone}"),
        portal,
        reserved_labels,
        hostname_pattern,
        hosts_by_id,
        workloads,
        seen_hostnames: HashSet::new(),
        seen_names: HashSet::new(),
        seen_compose_services: HashSet::new(),
        management_routes: 0,
    };
    let routes = parse_route_entries(&mut state, document_object, &path)?;
    let protected_routes = parse_protected_routes(document_object, &path, hosts_by_id, &routes)?;
    let route_by_name = get_routes_by_name(&routes);
    let mut seen_client_ids: HashSet<String> = HashSet::new();
    let oidc_clients =
        parse_oidc_clients(document_object, &path, &route_by_name, &mut seen_client_ids)?;
    let reserved_labels = state.reserved_labels;
    build_routes_document(
        document_object,
        portal,
        reserved_labels,
        oidc_clients,
        protected_routes,
        routes,
    )
    .map(Some)
}
