//! Cross-document host, label, role and native service reference validation.

use super::fields::{get_object, get_optional_array_field, get_required_object_field};
use super::probes::{get_route_documents, get_routes_by_name, host_has_address};
use super::{BTreeMap, ConfigError, Map, Value, fail, keys};
use std::collections::HashSet;

/// Validates `svc:<host>/...` references in one label mapping.
fn validate_label_service_references(
    labels: &Map<String, Value>,
    owner: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for (label_key, label_value) in labels {
        let Some(text) = label_value.as_str() else {
            continue;
        };
        for segment in text.split(',') {
            let segment = segment.trim();
            let Some(target) = segment.strip_prefix("svc:") else {
                continue;
            };
            let referenced_host = target.split('/').next().unwrap_or_default();
            if !target.contains('/') || referenced_host.is_empty() {
                return Err(fail(format!(
                    "{owner} label `{label_key}` has malformed service \
                     target `{segment}`"
                )));
            }
            if !hosts_by_id.contains_key(referenced_host) {
                return Err(fail(format!(
                    "{owner} label `{label_key}` references unknown host \
                     `{referenced_host}`"
                )));
            }
        }
    }
    Ok(())
}

/// Returns the native service documents of an agent host document.
pub(super) fn get_native_services(otti: &Value) -> &[Value] {
    otti.as_object()
        .map(|object| get_optional_array_field(object, keys::NATIVE_SERVICES_KEY))
        .unwrap_or(&[])
}

/// Returns the otti document of a host when the host is an agent host.
fn get_agent_otti(host: &Value) -> Option<&Value> {
    let otti = host.get(keys::OTTI_KEY).filter(|value| !value.is_null())?;
    match otti.get(keys::KIND_KEY).and_then(Value::as_str) {
        Some(keys::OTTI_AGENT_KIND) => Some(otti),
        _ => None,
    }
}

/// Rejects role references to unknown hosts.
fn validate_role_host_references(
    roles: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for (role, host_id) in roles {
        let host_text = host_id.as_str().unwrap_or_default();
        if !hosts_by_id.contains_key(host_text) {
            return Err(fail(format!(
                "instance.roles.{role} references unknown host `{host_text}`"
            )));
        }
    }
    Ok(())
}

/// Rejects a host parent that is unknown or forms a cycle.
fn validate_host_parent(
    host_id: &str,
    parent_id: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    if !hosts_by_id.contains_key(parent_id) {
        return Err(fail(format!(
            "host `{host_id}` parent references unknown host `{parent_id}`"
        )));
    }
    let mut seen: HashSet<String> = HashSet::from([host_id.to_string()]);
    let mut current = Some(parent_id.to_string());
    while let Some(current_id) = current {
        if !seen.insert(current_id.clone()) {
            return Err(fail(format!("host `{host_id}` parent cycle")));
        }
        current = hosts_by_id
            .get(&current_id)
            .and_then(|value| value.get(keys::PARENT_KEY))
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    Ok(())
}

/// Rejects an agent whose otti server has no address for the chosen key.
fn validate_otti_server_address(
    otti: &Value,
    roles: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    let server_host_id = roles
        .get(keys::ROLE_OTTI_SERVER)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let server_host = &hosts_by_id[server_host_id];
    let server_key = otti
        .get(keys::SERVER_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !host_has_address(server_host, &server_key) {
        return Err(fail(format!(
            "role `otti_server` host `{server_host_id}` has no {server_key} address"
        )));
    }
    Ok(())
}

/// Validates the label service references of one agent host document.
fn validate_host_labels(
    otti: &Value,
    host_id: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    if let Some(labels) = otti.get(keys::LABELS_KEY).and_then(Value::as_object) {
        validate_label_service_references(labels, &format!("host `{host_id}`"), hosts_by_id)?;
    }
    for service in get_native_services(otti) {
        if let Some(labels) = service.get(keys::LABELS_KEY).and_then(Value::as_object) {
            let service_name = service
                .get(keys::NAME_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default();
            validate_label_service_references(
                labels,
                &format!("host `{host_id}` native service `{service_name}`"),
                hosts_by_id,
            )?;
        }
    }
    Ok(())
}

/// Visits every host that carries an `otti-agent` section with its host id.
fn for_each_agent_otti<'a>(
    hosts: impl IntoIterator<Item = &'a Value>,
    mut check: impl FnMut(&Value, &str) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    for host in hosts {
        if let Some(otti) = get_agent_otti(host) {
            let host_id = host
                .get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default();
            check(otti, host_id)?;
        }
    }
    Ok(())
}

/// Validates role, parent and otti server references across hosts.
pub(super) fn validate_host_references(
    instance: &Value,
    hosts: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    let instance_object = get_object(instance, keys::INSTANCE_DOCUMENT_LABEL)?;
    let roles = get_required_object_field(
        instance_object,
        keys::ROLES_KEY,
        keys::INSTANCE_DOCUMENT_LABEL,
    )?;
    validate_role_host_references(roles, hosts_by_id)?;
    for host in hosts {
        let host_id = host
            .get(keys::ID_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(parent_id) = host
            .get(keys::PARENT_KEY)
            .and_then(Value::as_str)
            .map(str::to_string)
            .as_deref()
        {
            validate_host_parent(&host_id, parent_id, hosts_by_id)?;
        }
        if let Some(otti) = get_agent_otti(host) {
            validate_otti_server_address(otti, roles, hosts_by_id)?;
        }
    }
    for_each_agent_otti(hosts, |otti, host_id| {
        validate_host_labels(otti, host_id, hosts_by_id)
    })
}

/// Rejects routes when the ingress roles or their mesh addresses are missing.
fn validate_ingress_role_addresses(
    instance_object: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    let roles = get_required_object_field(
        instance_object,
        keys::ROLES_KEY,
        keys::INSTANCE_DOCUMENT_LABEL,
    )?;
    for role_key in [keys::ROLE_INGRESS_ROUTING, keys::ROLE_INGRESS_EDGE] {
        if !roles.contains_key(role_key) {
            return Err(fail(format!(
                "routes.yaml requires instance.roles.{role_key}"
            )));
        }
    }
    let routing_id = roles
        .get(keys::ROLE_INGRESS_ROUTING)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let edge_id = roles
        .get(keys::ROLE_INGRESS_EDGE)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !host_has_address(&hosts_by_id[routing_id.as_str()], keys::MESH_KEY) {
        return Err(fail(format!(
            "role `ingress_routing` host `{routing_id}` has no mesh address"
        )));
    }
    if !host_has_address(&hosts_by_id[edge_id.as_str()], keys::MESH_KEY) {
        return Err(fail(format!(
            "role `ingress_edge` host `{edge_id}` has no mesh address"
        )));
    }
    Ok(())
}

/// Rejects native services whose route is unknown or not native access.
fn validate_native_service_routes(
    otti: &Value,
    host_id: &str,
    route_by_name: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for service in get_native_services(otti) {
        let Some(route_name) = service.get(keys::ROUTE_KEY).and_then(Value::as_str) else {
            continue;
        };
        let service_name = service
            .get(keys::NAME_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(route) = route_by_name.get(route_name) else {
            return Err(fail(format!(
                "host `{host_id}` native service `{service_name}` \
                 route references unknown route `{route_name}`"
            )));
        };
        if route.get(keys::ACCESS_KEY).and_then(Value::as_str) != Some(keys::ACCESS_NATIVE) {
            return Err(fail(format!(
                "host `{host_id}` native service `{service_name}` \
                 route `{route_name}` must have native access"
            )));
        }
    }
    Ok(())
}

/// Validates role-based listener addresses and native route labels.
pub(super) fn validate_route_references(
    instance: &Value,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: Option<&Value>,
) -> Result<(), ConfigError> {
    let instance_object = get_object(instance, keys::INSTANCE_DOCUMENT_LABEL)?;
    let mut route_by_name: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(routes_value) = routes {
        validate_ingress_role_addresses(instance_object, hosts_by_id)?;
        route_by_name = get_routes_by_name(get_route_documents(routes_value));
    }
    for_each_agent_otti(hosts_by_id.values(), |otti, host_id| {
        validate_native_service_routes(otti, host_id, &route_by_name)
    })
}
