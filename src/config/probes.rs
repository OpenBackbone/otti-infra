//! Probe parsing and route-derived probe target resolution.

use super::fields::{
    get_array_field, get_object, get_optional_array_field, get_optional_string_field,
    get_required_string_field, load_checked_document,
};
use super::{BTreeMap, ConfigError, Map, Path, Value, fail, keys};
use std::collections::HashSet;

/// Selects the IP for a local probe from a host.
fn resolve_probe_address(
    host: &Value,
    explicit_address: Option<&str>,
) -> Result<String, ConfigError> {
    let addresses = host
        .get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .ok_or_else(|| fail("probe: host has no addresses"))?;
    let selected = match explicit_address {
        Some(key) => addresses.get(key),
        None => addresses
            .get(keys::LAN_KEY)
            .or_else(|| addresses.get(keys::MESH_KEY)),
    };
    selected
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| fail("probe: host has no probe address"))
}

/// Builds one local probe's target string from its host and definition.
pub(crate) fn local_probe_target(
    host: Option<&Value>,
    probe: &Value,
) -> Result<String, ConfigError> {
    if let Some(internal) = probe
        .get(keys::INTERNAL_TARGET_KEY)
        .filter(|value| !value.is_null())
    {
        return Ok(internal.as_str().unwrap_or_default().to_string());
    }
    let host = host.ok_or_else(|| fail("local probe has no host"))?;
    let explicit = probe.get(keys::ADDRESS_KEY).and_then(Value::as_str);
    let ip = resolve_probe_address(host, explicit)?;
    let module = probe
        .get(keys::MODULE_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    if module == keys::MODULE_TCP_CONNECT {
        let port = probe.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
        return Ok(format!("{ip}:{port}"));
    }
    let port_suffix = match probe.get(keys::PORT_KEY) {
        Some(port) if !port.is_null() => format!(":{port}"),
        _ => String::new(),
    };
    let scheme = probe
        .get(keys::SCHEME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let path_value = probe
        .get(keys::PATH_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(format!("{scheme}://{ip}{port_suffix}{path_value}"))
}

/// Returns the route documents of a routes document, or an empty slice.
pub(crate) fn get_route_documents(routes: &Value) -> &[Value] {
    routes
        .as_object()
        .map(|object| get_optional_array_field(object, keys::ROUTES_KEY))
        .unwrap_or(&[])
}

/// Returns the project named under one route section, when it has one.
///
/// The section is the route's `compose` or `workload` mapping, each of
/// which names its project under the same `project` key.
pub(crate) fn get_route_project<'a>(route: &'a Value, key: &str) -> Option<&'a str> {
    route
        .get(key)
        .and_then(|section| section.get(keys::PROJECT_KEY))
        .and_then(Value::as_str)
}

/// Indexes route documents by their `name`, when they have one.
pub(crate) fn get_routes_by_name(routes: &[Value]) -> BTreeMap<String, Value> {
    let mut by_name = BTreeMap::new();
    for route in routes {
        if let Some(name) = route.get(keys::NAME_KEY).and_then(Value::as_str) {
            by_name.insert(name.to_string(), route.clone());
        }
    }
    by_name
}

/// Maps route names and compose projects to their route definitions.
fn build_route_probe_lookup(routes: Option<&Value>) -> BTreeMap<String, Value> {
    let mut lookup = match routes {
        Some(routes) => get_routes_by_name(get_route_documents(routes)),
        None => BTreeMap::new(),
    };
    if let Some(routes) = routes {
        insert_route_compose_projects(&mut lookup, get_route_documents(routes));
    }
    lookup
}

/// Adds route definitions by compose project to a route lookup.
fn insert_route_compose_projects(lookup: &mut BTreeMap<String, Value>, routes: &[Value]) {
    for route in routes {
        if let Some(project) = get_route_project(route, keys::COMPOSE_KEY) {
            lookup
                .entry(project.to_string())
                .or_insert_with(|| route.clone());
        }
    }
}

/// Returns the workload host id and TCP port a route targets.
fn route_probe_host_port(
    route: &Value,
    workloads: &BTreeMap<String, Value>,
) -> Result<(String, Value), ConfigError> {
    if let Some(compose) = route
        .get(keys::COMPOSE_KEY)
        .filter(|value| !value.is_null())
    {
        let project = get_route_project(route, keys::COMPOSE_KEY)
            .unwrap_or_default()
            .to_string();
        let host = workloads
            .get(&project)
            .and_then(|workload| workload.get(keys::HOST_KEY))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Ok((
            host,
            compose.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null),
        ));
    }
    let Some(target) = route.get(keys::TARGET_KEY).filter(|value| !value.is_null()) else {
        let name = route
            .get(keys::NAME_KEY)
            .map(|value| match value.as_str() {
                Some(text) => text.to_string(),
                None => keys::JSON_SCALAR_TOKENS[2].1.to_string(),
            })
            .unwrap_or_else(|| keys::JSON_SCALAR_TOKENS[2].1.to_string());
        return Err(fail(format!(
            "route `{name}` has no host or port for a probe"
        )));
    };
    Ok((
        target
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        target.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null),
    ))
}

/// Returns true when a host document carries the given address key.
pub(super) fn host_has_address(host: &Value, address_key: &str) -> bool {
    host.get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .is_some_and(|addresses| addresses.contains_key(address_key))
}

/// Builds the normalized probe for a probe with an internal target.
fn parse_internal_target_probe(probe: &Map<String, Value>) -> Option<Value> {
    let internal_target = probe
        .get(keys::INTERNAL_TARGET_KEY)
        .filter(|value| !value.is_null())
        .cloned()?;
    let module = probe
        .get(keys::MODULE_KEY)
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| keys::MODULE_HTTP_2XX.to_string());
    let mut probe = probe.clone();
    probe.insert(keys::HOST_KEY.to_string(), Value::Null);
    probe.insert(keys::PORT_KEY.to_string(), Value::Null);
    probe.insert(keys::SCHEME_KEY.to_string(), Value::Null);
    probe.insert(keys::PATH_KEY.to_string(), Value::Null);
    probe.insert(keys::ADDRESS_KEY.to_string(), Value::Null);
    probe.insert(keys::MODULE_KEY.to_string(), Value::String(module));
    probe.insert(keys::INTERNAL_TARGET_KEY.to_string(), internal_target);
    probe.insert(keys::ROUTE_KEY.to_string(), Value::Null);
    Some(Value::Object(probe))
}

/// Resolves the host, port and module of a probe that references a route.
fn resolve_route_probe_target(
    probe: &Map<String, Value>,
    route_key_text: &str,
    prefix: &str,
    service: &str,
    lookup: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<(String, Value, String), ConfigError> {
    let route = lookup.get(route_key_text).ok_or_else(|| {
        fail(format!(
            "{prefix}.route: probe `{service}` references \
             unknown route `{route_key_text}`"
        ))
    })?;
    let (route_host, route_port) = route_probe_host_port(route, workloads)?;
    let port = probe
        .get(keys::PORT_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(route_port);
    let module = get_optional_string_field(probe, keys::MODULE_KEY).unwrap_or_else(|| {
        route
            .get(keys::PROBE_MODULE_KEY)
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| keys::MODULE_HTTP_2XX.to_string())
    });
    Ok((route_host, port, module))
}

/// Rejects a probe whose address selection the host cannot serve.
fn validate_probe_address(
    host: &Value,
    explicit_address: &Option<String>,
    prefix: &str,
    service: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    match explicit_address {
        Some(explicit) => {
            if !host_has_address(host, explicit) {
                return Err(fail(format!(
                    "{prefix}.address: probe `{service}`: host `{host_id}` \
                     has no {explicit} address"
                )));
            }
        }
        None => {
            if !host_has_address(host, keys::LAN_KEY) && !host_has_address(host, keys::MESH_KEY) {
                return Err(fail(format!(
                    "{prefix}.host: probe `{service}`: host `{host_id}` has no \
                     lan or mesh address"
                )));
            }
        }
    }
    Ok(())
}

/// Returns the scheme and path values of a probe for its module.
fn build_probe_scheme_path(
    module: &str,
    port: &Value,
    probe: &Map<String, Value>,
    prefix: &str,
    service: &str,
) -> Result<(Value, Value), ConfigError> {
    if module != keys::MODULE_TCP_CONNECT {
        return Ok((
            probe
                .get(keys::SCHEME_KEY)
                .cloned()
                .unwrap_or_else(|| Value::String(keys::DEFAULT_TARGET_SCHEME.to_string())),
            probe
                .get(keys::PATH_KEY)
                .cloned()
                .unwrap_or_else(|| Value::String(keys::DEFAULT_PROBE_PATH.to_string())),
        ));
    }
    if port.is_null() {
        return Err(fail(format!(
            "{prefix}.port: probe `{service}` tcp_connect requires a port"
        )));
    }
    Ok((Value::Null, Value::Null))
}

/// Writes the resolved fields back into one probe document.
fn finish_probe(
    probe: &mut Map<String, Value>,
    host_id: String,
    port: Value,
    scheme_path: (Value, Value),
    explicit_address: Option<String>,
    module: String,
    route_key: Option<String>,
) {
    let (scheme_value, path_value) = scheme_path;
    probe.insert(keys::HOST_KEY.to_string(), Value::String(host_id));
    probe.insert(keys::PORT_KEY.to_string(), port);
    probe.insert(keys::SCHEME_KEY.to_string(), scheme_value);
    probe.insert(keys::PATH_KEY.to_string(), path_value);
    probe.insert(
        keys::ADDRESS_KEY.to_string(),
        explicit_address.map(Value::String).unwrap_or(Value::Null),
    );
    probe.insert(keys::MODULE_KEY.to_string(), Value::String(module));
    probe.insert(keys::INTERNAL_TARGET_KEY.to_string(), Value::Null);
    probe.insert(
        keys::ROUTE_KEY.to_string(),
        route_key.map(Value::String).unwrap_or(Value::Null),
    );
}

/// Parses one `probes.yaml` entry into its normalized document.
fn parse_probe(
    raw: &Value,
    index: usize,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    lookup: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Value, ConfigError> {
    let prefix = format!("{}: {}[{index}]", path.display(), keys::PROBES_JSON_PATH);
    let mut probe = get_object(raw, &prefix)?.clone();
    let service = get_required_string_field(&probe, keys::SERVICE_KEY, &prefix)?;
    if let Some(internal) = parse_internal_target_probe(&probe) {
        return Ok(internal);
    }
    let route_key = get_optional_string_field(&probe, keys::ROUTE_KEY);
    let (host_id, port, module) = match &route_key {
        Some(route_key_text) => resolve_route_probe_target(
            &probe,
            route_key_text,
            &prefix,
            &service,
            lookup,
            workloads,
        )?,
        None => {
            let host_id = get_required_string_field(&probe, keys::HOST_KEY, &prefix)?;
            let port = probe.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
            let module = get_required_string_field(&probe, keys::MODULE_KEY, &prefix)?;
            (host_id, port, module)
        }
    };
    let Some(host) = hosts_by_id.get(&host_id) else {
        return Err(fail(format!(
            "{prefix}.host: probe `{service}` references unknown host `{host_id}`"
        )));
    };
    let explicit_address = get_optional_string_field(&probe, keys::ADDRESS_KEY);
    validate_probe_address(host, &explicit_address, &prefix, &service, &host_id)?;
    let (scheme_value, path_value) =
        build_probe_scheme_path(&module, &port, &probe, &prefix, &service)?;
    finish_probe(
        &mut probe,
        host_id,
        port,
        (scheme_value, path_value),
        explicit_address,
        module,
        route_key,
    );
    Ok(Value::Object(probe))
}

/// Rejects probes that resolve to the same local target twice.
fn validate_unique_probes(
    probes: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    let mut seen_probes: HashSet<(String, String, String)> = HashSet::new();
    for probe in probes {
        let host = probe
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .and_then(|host_id| hosts_by_id.get(host_id));
        let target = local_probe_target(host, probe)?;
        let key = (
            target.clone(),
            probe
                .get(keys::MODULE_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            probe
                .get(keys::SERVICE_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        );
        if !seen_probes.insert(key) {
            return Err(fail(format!(
                "{}: duplicate probe `{}` for `{target}`",
                path.display(),
                probe
                    .get(keys::SERVICE_KEY)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )));
        }
    }
    Ok(())
}

/// Loads, validates and normalizes the optional `probes.yaml`.
pub(super) fn parse_probes(
    config_directory: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: Option<&Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Vec<Value>, ConfigError> {
    let path = config_directory.join(keys::PROBES_FILE);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let document = load_checked_document(&path, keys::SCHEMA_PROBES)?;
    let document_object = get_object(&document, keys::PROBES_DOCUMENT_LABEL)?;
    let lookup = build_route_probe_lookup(routes);
    let mut probes: Vec<Value> = Vec::new();
    for (index, raw) in get_array_field(
        document_object,
        keys::PROBES_KEY,
        keys::PROBES_DOCUMENT_LABEL,
    )?
    .iter()
    .enumerate()
    {
        probes.push(parse_probe(
            raw,
            index,
            &path,
            hosts_by_id,
            &lookup,
            workloads,
        )?);
    }
    validate_unique_probes(&probes, hosts_by_id, &path)?;
    Ok(probes)
}
