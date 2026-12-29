//! Instance and host parsing, IPv4 network helpers and native service endpoints.

use super::fields::{
    get_array_field, get_field, get_object, get_object_mut, get_optional_array_field,
    get_optional_string_field, get_required_object_field, get_required_string_field,
    load_checked_document, require_unique,
};
use super::references::get_native_services;
use super::{BTreeMap, ConfigError, Map, Value, fail, keys};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::str::FromStr;

/// Parses one strict IPv4 network like Python's `IPv4Network(strict=True)`.
///
/// Accepts a prefix length (`/24`), a dotted netmask or hostmask
/// (`/255.255.255.0`, `/0.0.0.255`) and a bare address (`/32`); rejects
/// signed or non-digit prefixes, non-contiguous masks and set host bits.
fn parse_ipv4_network(text: &str) -> Option<(u32, u32)> {
    let (address_text, prefix_text) = match text.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (text, None),
    };
    let address: Ipv4Addr = address_text.parse().ok()?;
    let network = u32::from(address);
    let mask = get_ipv4_mask(prefix_text)?;
    match network & !mask {
        0 => Some((network, mask)),
        _ => None,
    }
}

/// Returns the netmask of one prefix part: length, dotted mask, or bare.
fn get_ipv4_mask(prefix_text: Option<&str>) -> Option<u32> {
    match prefix_text {
        None => Some(u32::MAX),
        Some(prefix) => match prefix.contains('.') {
            true => get_dotted_mask(prefix),
            false => get_prefix_mask(prefix),
        },
    }
}

/// Returns the netmask of one dotted mask part, as netmask or hostmask.
///
/// Python's `IPv4Network` accepts both `255.255.255.0` and the inverted
/// hostmask form `0.0.0.255` for the same `/24`.
fn get_dotted_mask(prefix: &str) -> Option<u32> {
    let mask_address: Ipv4Addr = prefix.parse().ok()?;
    let candidate = u32::from(mask_address);
    match is_contiguous_netmask(candidate) {
        true => Some(candidate),
        false => get_host_mask(candidate),
    }
}

/// Returns the netmask of one dotted hostmask part, when it inverts cleanly.
fn get_host_mask(candidate: u32) -> Option<u32> {
    match is_contiguous_netmask(!candidate) {
        true => Some(!candidate),
        false => None,
    }
}

/// Returns true when a mask is a run of ones followed by a run of zeros.
fn is_contiguous_netmask(mask: u32) -> bool {
    let inverted = !mask;
    inverted & inverted.wrapping_add(1) == 0
}

/// Returns the netmask of one decimal prefix length part, when in range.
fn get_prefix_mask(prefix: &str) -> Option<u32> {
    match prefix.is_empty() || !prefix.chars().all(|c| c.is_ascii_digit()) {
        true => None,
        false => {
            let length: u32 = prefix.parse().ok()?;
            match length > keys::IPV4_BITS {
                true => None,
                false => Some(match length {
                    0 => 0,
                    _ => u32::MAX << (keys::IPV4_BITS - length),
                }),
            }
        }
    }
}

/// Returns true when an IPv4 address sits inside one masked network.
fn ipv4_in_network(address: u32, network: (u32, u32)) -> bool {
    address & network.1 == network.0
}

/// Canonical text form of one parsed IPv4 network, `address/prefix`.
fn format_ipv4_network(network: (u32, u32)) -> String {
    let prefix = network.1.count_ones();
    format!("{}/{}", Ipv4Addr::from(network.0), prefix)
}

/// Parses `instance.yaml`; networks become canonical CIDR strings again, and
/// `public_domain` falls back to `zone` like the Python engine.
pub(super) fn parse_instance(config_directory: &Path) -> Result<Value, ConfigError> {
    let path = config_directory.join(keys::INSTANCE_FILE);
    let mut document = load_checked_document(&path, keys::SCHEMA_INSTANCE)?;
    let object = get_object_mut(&mut document, &path.display().to_string())?;
    if let Some(networks) = object.get_mut(keys::NETWORKS_KEY) {
        let networks_object = get_object_mut(networks, keys::INSTANCE_NETWORKS_LABEL)?;
        for key in [keys::LAN_KEY, keys::MESH_KEY] {
            if let Some(raw) = networks_object.get(key).cloned() {
                let text = raw.as_str().unwrap_or_default();
                let parsed = parse_ipv4_network(text).ok_or_else(|| {
                    fail(format!(
                        "{}: {}.{key}: invalid IPv4 CIDR `{text}`",
                        path.display(),
                        keys::NETWORKS_JSON_PATH
                    ))
                })?;
                networks_object.insert(key.to_string(), Value::String(format_ipv4_network(parsed)));
            }
        }
    }
    if object.contains_key(keys::ZONE_KEY) && !object.contains_key(keys::PUBLIC_DOMAIN_KEY) {
        let zone = object.get(keys::ZONE_KEY).cloned().unwrap_or(Value::Null);
        object.insert(keys::PUBLIC_DOMAIN_KEY.to_string(), zone);
    }
    Ok(document)
}

/// Returns the parsed networks of a normalized instance document.
pub(super) fn get_instance_networks(instance: &Value) -> BTreeMap<String, (u32, u32)> {
    let mut networks = BTreeMap::new();
    if let Some(object) = instance.as_object()
        && let Some(networks_object) = object.get(keys::NETWORKS_KEY).and_then(Value::as_object)
    {
        for (key, value) in networks_object {
            if let Some(text) = value.as_str()
                && let Some(parsed) = parse_ipv4_network(text)
            {
                networks.insert(key.clone(), parsed);
            }
        }
    }
    networks
}

/// Normalizes one validated host inventory block.
fn parse_inventory(raw: &Value, context: &str) -> Result<Value, ConfigError> {
    let raw_object = get_object(raw, context)?;
    let mut transport =
        get_required_object_field(raw_object, keys::TRANSPORT_KEY, context)?.clone();
    if let Some(address) = transport.get(keys::ADDRESS_KEY).and_then(Value::as_str) {
        let canonical = IpAddr::from_str(address)
            .map(|parsed| parsed.to_string())
            .unwrap_or_else(|_| address.to_string());
        transport.insert(keys::ADDRESS_KEY.to_string(), Value::String(canonical));
    }
    let mut normalized = Map::new();
    normalized.insert(
        keys::METADATA_KEY.to_string(),
        get_required_object_field(raw_object, keys::METADATA_KEY, context)?
            .clone()
            .into(),
    );
    normalized.insert(
        keys::TTL_SECONDS_KEY.to_string(),
        raw_object
            .get(keys::TTL_SECONDS_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert(
        keys::MAC_ADDRESS_KEY.to_string(),
        raw_object
            .get(keys::MAC_ADDRESS_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert(keys::TRANSPORT_KEY.to_string(), Value::Object(transport));
    Ok(Value::Object(normalized))
}

/// Normalizes one `inventory` otti document, tagging it with its kind.
fn parse_inventory_otti(
    raw_object: &Map<String, Value>,
    context: &str,
) -> Result<Value, ConfigError> {
    let inventory_value = get_field(raw_object, keys::INVENTORY_KEY, context)?;
    let normalized = parse_inventory(inventory_value, context)?
        .as_object()
        .expect("inventory object")
        .clone();
    let mut with_kind = Map::new();
    with_kind.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::OTTI_INVENTORY_KIND.to_string()),
    );
    with_kind.extend(normalized);
    Ok(Value::Object(with_kind))
}

/// Returns a document's labels object, or an empty object when absent.
pub(super) fn get_labels_object_value(object: &Map<String, Value>) -> Value {
    object
        .get(keys::LABELS_KEY)
        .and_then(Value::as_object)
        .cloned()
        .map(Value::Object)
        .unwrap_or_else(|| Value::Object(Map::new()))
}

/// Normalizes one native service document of an agent host.
fn parse_native_service(service: &Value, context: &str) -> Result<Value, ConfigError> {
    let mut service_object = get_object(service, context)?.clone();
    let route = service_object
        .get(keys::ROUTE_KEY)
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_string);
    service_object.insert(
        keys::LABELS_KEY.to_string(),
        get_labels_object_value(&service_object),
    );
    service_object.insert(
        keys::ROUTE_KEY.to_string(),
        route.map(Value::String).unwrap_or(Value::Null),
    );
    service_object.insert(
        keys::METADATA_KEY.to_string(),
        get_required_object_field(&service_object.clone(), keys::METADATA_KEY, context)
            .map(|metadata| Value::Object(metadata.clone()))
            .unwrap_or_else(|_| Value::Object(Map::new())),
    );
    Ok(Value::Object(service_object))
}

/// Normalizes one `agent` otti document around its normalized native services.
fn parse_agent_otti(raw_object: &Map<String, Value>, native_services: Vec<Value>) -> Value {
    let mut agent = raw_object.clone();
    agent.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::OTTI_AGENT_KIND.to_string()),
    );
    agent
        .entry(keys::DESIGNATION_KEY.to_string())
        .or_insert_with(|| Value::String(keys::DEFAULT_OTTI_DESIGNATION.to_string()));
    agent
        .entry(keys::ACCESS_SCOPE_KEY.to_string())
        .or_insert_with(|| Value::String(keys::DEFAULT_OTTI_ACCESS_SCOPE.to_string()));
    agent.insert(
        keys::LABELS_KEY.to_string(),
        get_labels_object_value(raw_object),
    );
    agent.insert(
        keys::GRAFANA_KEY.to_string(),
        raw_object
            .get(keys::GRAFANA_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    agent.insert(
        keys::COLLECTORS_KEY.to_string(),
        Value::Array(get_optional_array_field(raw_object, keys::COLLECTORS_KEY).to_vec()),
    );
    agent.insert(
        keys::NATIVE_SERVICES_KEY.to_string(),
        Value::Array(native_services),
    );
    Value::Object(agent)
}

/// Normalizes one validated host `otti` block.
fn parse_otti(raw: Option<&Value>, context: &str) -> Result<Option<Value>, ConfigError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let raw_object = get_object(raw, context)?;
    if raw_object.contains_key(keys::INVENTORY_KEY) {
        return parse_inventory_otti(raw_object, context).map(Some);
    }
    let mut native_services = Vec::new();
    for service in get_optional_array_field(raw_object, keys::NATIVE_SERVICES_KEY) {
        native_services.push(parse_native_service(service, context)?);
    }
    Ok(Some(parse_agent_otti(raw_object, native_services)))
}

/// Builds one endpoint URL from its scheme, address, port and path.
fn build_native_endpoint_url(endpoint_object: &Map<String, Value>, address: &str) -> String {
    let scheme = endpoint_object
        .get(keys::SCHEME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut url = format!("{scheme}://{address}");
    if let Some(port) = endpoint_object.get(keys::PORT_KEY)
        && !port.is_null()
    {
        url.push_str(&format!(":{port}"));
    }
    if let Some(path_value) = endpoint_object.get(keys::PATH_KEY).and_then(Value::as_str) {
        url.push_str(path_value);
    }
    url
}

/// Derives lan and mesh URLs for one native service from its raw endpoints.
fn derive_native_service_endpoint_urls(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_service: &Value,
    service: &mut Value,
    index: usize,
    service_index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    let service_name = service
        .get(keys::NAME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    for (address_key, endpoint_key, url_key) in [
        (keys::LAN_KEY, keys::LAN_ENDPOINT_KEY, keys::LAN_URL_KEY),
        (keys::MESH_KEY, keys::MESH_ENDPOINT_KEY, keys::MESH_URL_KEY),
    ] {
        let Some(endpoint) = raw_service.get(endpoint_key) else {
            continue;
        };
        let endpoint_object = get_object(endpoint, "native service endpoint")?;
        let metadata = service
            .get_mut(keys::METADATA_KEY)
            .and_then(Value::as_object_mut)
            .ok_or_else(|| fail("native service metadata must be a mapping"))?;
        if metadata.contains_key(url_key) {
            return Err(fail(format!(
                "{}: {}[{index}]{}[{service_index}]: \
                 native service `{service_name}` sets both `{endpoint_key}` \
                 and {}.{url_key}",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_OTTI_NATIVE_SERVICES_PATH,
                keys::METADATA_KEY
            )));
        }
        let Some(address) = addresses.get(address_key).and_then(Value::as_str) else {
            return Err(fail(format!(
                "{}: {}[{index}]{}[{service_index}].{endpoint_key}: \
                 host `{host_id}` has no {address_key} address",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_OTTI_NATIVE_SERVICES_PATH
            )));
        };
        let url = build_native_endpoint_url(endpoint_object, address);
        metadata.insert(url_key.to_string(), Value::String(url));
    }
    Ok(())
}

/// Applies endpoint URL derivation to every native service of one agent host.
fn derive_native_services_endpoints(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_services: &[Value],
    services: &mut [Value],
    index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    for (service_index, service) in services.iter_mut().enumerate() {
        let raw_service = &raw_services[service_index];
        derive_native_service_endpoint_urls(
            host_id,
            addresses,
            raw_service,
            service,
            index,
            service_index,
            path,
        )?;
    }
    Ok(())
}

/// Returns true when an `otti` section is an `otti-agent`.
fn is_agent_otti(otti: &Value) -> bool {
    otti.get(keys::KIND_KEY).and_then(Value::as_str) == Some(keys::OTTI_AGENT_KIND)
}

/// Derives `lan_url`/`mesh_url` metadata from native service endpoints.
fn derive_native_service_endpoints(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_otti: Option<&Value>,
    otti: Option<&mut Value>,
    index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    let Some(otti) = otti.filter(|value| is_agent_otti(value)) else {
        return Ok(());
    };
    let raw_services: Vec<Value> = raw_otti
        .and_then(Value::as_object)
        .map(|raw_object| get_optional_array_field(raw_object, keys::NATIVE_SERVICES_KEY).to_vec())
        .unwrap_or_default();
    let services = otti
        .get_mut(keys::NATIVE_SERVICES_KEY)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| fail("otti native_services must be a list"))?;
    derive_native_services_endpoints(host_id, addresses, &raw_services, services, index, path)
}

/// Parses and validates the address fields of one host.
fn parse_host_addresses(
    raw_object: &Map<String, Value>,
    networks: &BTreeMap<String, (u32, u32)>,
    context: &str,
    host_id: &str,
) -> Result<Map<String, Value>, ConfigError> {
    let mut addresses = Map::new();
    for key in keys::ADDRESS_KEYS {
        let Some(raw_address) = raw_object.get(key) else {
            continue;
        };
        let address_text = raw_address.as_str().unwrap_or_default();
        let parsed: Ipv4Addr = Ipv4Addr::from_str(address_text).map_err(|error| {
            fail(format!(
                "{context}.{key}: invalid IPv4 address `{address_text}` ({error})"
            ))
        })?;
        let address_number = u32::from(parsed);
        if key == keys::MESH_KEY && !networks.contains_key(keys::MESH_KEY) {
            return Err(fail(format!(
                "{context}.{key}: host `{host_id}` sets mesh address \
                 but instance.yaml has no networks.mesh"
            )));
        }
        if let Some(network) = networks.get(key)
            && !ipv4_in_network(address_number, *network)
        {
            return Err(fail(format!(
                "{context}.{key}: `{parsed}` is outside networks.{key} `{}`",
                format_ipv4_network(*network)
            )));
        }
        addresses.insert(key.to_string(), Value::String(parsed.to_string()));
    }
    Ok(addresses)
}

/// Normalizes the ssh block of one host, defaulting its alias to the host alias.
fn parse_host_ssh(
    raw_object: &Map<String, Value>,
    alias: &Option<String>,
    context: &str,
) -> Result<Value, ConfigError> {
    let mut ssh_value = Value::Null;
    if let Some(raw_ssh) = raw_object.get(keys::SSH_KEY)
        && !raw_ssh.is_null()
    {
        let mut ssh_object = get_object(raw_ssh, context)?.clone();
        let ssh_alias = ssh_object
            .get(keys::ALIAS_KEY)
            .cloned()
            .unwrap_or_else(|| match alias {
                Some(text) => Value::String(text.clone()),
                None => Value::Null,
            });
        ssh_object.insert(keys::ALIAS_KEY.to_string(), ssh_alias);
        ssh_object.insert(
            keys::IDENTITY_FILE_KEY.to_string(),
            ssh_object
                .get(keys::IDENTITY_FILE_KEY)
                .cloned()
                .unwrap_or(Value::Null),
        );
        ssh_value = Value::Object(ssh_object);
    }
    Ok(ssh_value)
}

/// Rejects duplicate native service names on one agent host.
fn validate_native_service_names(
    otti_value: &Option<Value>,
    context: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    let Some(otti) = otti_value.as_ref().filter(|value| is_agent_otti(value)) else {
        return Ok(());
    };
    let mut names: HashSet<String> = HashSet::new();
    for service in get_native_services(otti) {
        let name = service
            .get(keys::NAME_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !names.insert(name.clone()) {
            return Err(fail(format!(
                "{context}.otti: host `{host_id}`: \
                 duplicate native service `{name}`"
            )));
        }
    }
    Ok(())
}

/// Rejects a node exporter job host on a host without a lan address.
fn validate_host_monitoring(
    monitoring_value: &Value,
    addresses: &Map<String, Value>,
    context: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    if let Some(monitoring) = monitoring_value.as_object()
        && monitoring
            .get(keys::NODE_EXPORTER_JOB_HOST_KEY)
            .is_some_and(|value| !value.is_null())
        && !addresses.contains_key(keys::LAN_KEY)
    {
        return Err(fail(format!(
            "{context}.monitoring.node_exporter_job_host: \
             host `{host_id}` has no lan address"
        )));
    }
    Ok(())
}

/// The parsed parts of one host that its normalized document is built from.
struct HostValueParts {
    addresses: Map<String, Value>,
    ssh_value: Value,
    deploy_value: Value,
    otti_value: Option<Value>,
    monitoring_value: Value,
}

/// Builds the normalized document of one host from its parsed parts.
fn build_host_value(
    host_id: String,
    alias: Option<String>,
    raw_object: &Map<String, Value>,
    context: &str,
    parts: HostValueParts,
) -> Result<Value, ConfigError> {
    let HostValueParts {
        addresses,
        ssh_value,
        deploy_value,
        otti_value,
        monitoring_value,
    } = parts;
    let mut host = Map::new();
    host.insert(keys::ID_KEY.to_string(), Value::String(host_id));
    host.insert(
        keys::ALIAS_KEY.to_string(),
        alias.map(Value::String).unwrap_or(Value::Null),
    );
    host.insert(
        keys::KIND_KEY.to_string(),
        get_field(raw_object, keys::KIND_KEY, context)?.clone(),
    );
    host.insert(
        keys::PARENT_KEY.to_string(),
        raw_object
            .get(keys::PARENT_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    host.insert(keys::ADDRESSES_KEY.to_string(), Value::Object(addresses));
    host.insert(keys::SSH_KEY.to_string(), ssh_value);
    host.insert(keys::DEPLOY_KEY.to_string(), deploy_value);
    host.insert(
        keys::OTTI_KEY.to_string(),
        otti_value.unwrap_or(Value::Null),
    );
    host.insert(keys::MONITORING_KEY.to_string(), monitoring_value);
    Ok(Value::Object(host))
}

/// Returns the id and alias of one host, claiming both as seen.
fn get_host_identity(
    raw_object: &Map<String, Value>,
    context: &str,
    seen_ids: &mut HashSet<String>,
    seen_aliases: &mut HashSet<String>,
) -> Result<(String, Option<String>), ConfigError> {
    let host_id = get_required_string_field(raw_object, keys::ID_KEY, context)?;
    require_unique(seen_ids, &host_id, &format!("{context}.id"), "host id")?;
    let alias = get_optional_string_field(raw_object, keys::ALIAS_KEY);
    if let Some(alias_text) = &alias {
        require_unique(
            seen_aliases,
            alias_text,
            &format!("{context}.alias"),
            "host alias",
        )?;
    }
    Ok((host_id, alias))
}

/// Parses one `hosts.yaml` entry into its normalized document.
fn parse_host(
    raw: &Value,
    index: usize,
    path: &Path,
    networks: &BTreeMap<String, (u32, u32)>,
    seen_ids: &mut HashSet<String>,
    seen_aliases: &mut HashSet<String>,
) -> Result<Value, ConfigError> {
    let context = format!("{}: {}[{index}]", path.display(), keys::HOSTS_JSON_PATH);
    let raw_object = get_object(raw, &context)?;
    let (host_id, alias) = get_host_identity(raw_object, &context, seen_ids, seen_aliases)?;
    let addresses = parse_host_addresses(raw_object, networks, &context, &host_id)?;
    let ssh_value = parse_host_ssh(raw_object, &alias, &context)?;
    let deploy_value = raw_object
        .get(keys::DEPLOY_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let mut otti_value = parse_otti(raw_object.get(keys::OTTI_KEY), &context)?;
    derive_native_service_endpoints(
        &host_id,
        &addresses,
        raw_object.get(keys::OTTI_KEY),
        otti_value.as_mut(),
        index,
        path,
    )?;
    validate_native_service_names(&otti_value, &context, &host_id)?;
    let monitoring_value = raw_object
        .get(keys::MONITORING_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    validate_host_monitoring(&monitoring_value, &addresses, &context, &host_id)?;
    build_host_value(
        host_id,
        alias,
        raw_object,
        &context,
        HostValueParts {
            addresses,
            ssh_value,
            deploy_value,
            otti_value,
            monitoring_value,
        },
    )
}

/// Indexes normalized host documents by their id.
fn get_hosts_by_id(hosts: &[Value]) -> BTreeMap<String, Value> {
    let mut hosts_by_id: BTreeMap<String, Value> = BTreeMap::new();
    for host in hosts {
        hosts_by_id.insert(
            host.get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            host.clone(),
        );
    }
    hosts_by_id
}

/// Rejects host and ssh aliases that collide with ids or each other.
fn validate_host_aliases(
    hosts: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    for (index, host) in hosts.iter().enumerate() {
        if let Some(alias) = host.get(keys::ALIAS_KEY).and_then(Value::as_str)
            && hosts_by_id.contains_key(alias)
        {
            return Err(fail(format!(
                "{}: {}[{index}]{}: `{alias}` collides with a host id",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_ALIAS_PATH_SUFFIX
            )));
        }
    }
    let mut seen_ssh_aliases: HashSet<String> = HashSet::new();
    for (index, host) in hosts.iter().enumerate() {
        let Some(ssh) = host.get(keys::SSH_KEY).filter(|value| !value.is_null()) else {
            continue;
        };
        let Some(ssh_alias) = ssh.get(keys::ALIAS_KEY).and_then(Value::as_str) else {
            continue;
        };
        let ssh_alias = ssh_alias.to_string();
        require_unique(
            &mut seen_ssh_aliases,
            &ssh_alias,
            &format!(
                "{}: {}[{index}]{}",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_SSH_ALIAS_SUFFIX
            ),
            "host alias",
        )?;
        let host_id = host
            .get(keys::ID_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if hosts_by_id.contains_key(&ssh_alias) && ssh_alias != host_id {
            return Err(fail(format!(
                "{}: {}[{index}]{}: `{ssh_alias}` collides with a host id",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_SSH_ALIAS_SUFFIX
            )));
        }
    }
    Ok(())
}

/// Loads, validates and normalizes `hosts.yaml`.
pub(super) fn parse_hosts(
    config_directory: &Path,
    networks: &BTreeMap<String, (u32, u32)>,
) -> Result<(Vec<Value>, BTreeMap<String, Value>), ConfigError> {
    let path = config_directory.join(keys::HOSTS_FILE);
    let document = load_checked_document(&path, keys::SCHEMA_HOSTS)?;
    let document_object = get_object(&document, keys::HOSTS_DOCUMENT_LABEL)?;
    let mut hosts: Vec<Value> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_aliases: HashSet<String> = HashSet::new();
    for (index, raw) in
        get_array_field(document_object, keys::HOSTS_KEY, keys::HOSTS_DOCUMENT_LABEL)?
            .iter()
            .enumerate()
    {
        hosts.push(parse_host(
            raw,
            index,
            &path,
            networks,
            &mut seen_ids,
            &mut seen_aliases,
        )?);
    }
    let hosts_by_id = get_hosts_by_id(&hosts);
    validate_host_aliases(&hosts, &hosts_by_id, &path)?;
    Ok((hosts, hosts_by_id))
}
