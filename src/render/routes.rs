//! Route helpers shared by the render emitters.

use crate::config::{Config, get_route_documents};
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::value::{
    get_field_value, get_nested_string_field, get_object_clone_field,
    get_optional_string_field_value, get_present_field, get_role_host, get_role_host_id,
    get_string_field,
};
use crate::text::build_templated_text;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Returns the selected IPv4 address of a host.
pub fn address_value(host: &Value, address_key: &str) -> String {
    get_nested_string_field(host, keys::ADDRESSES_KEY, address_key)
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
        get_present_field(route, keys::COMPOSE_KEY).is_some(),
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
    let (target_value, target_host) = get_route_target(config, route);
    let port = get_field_value(&target_value, keys::PORT_KEY);
    Ok(format!(
        "{}:{port}",
        address_value(target_host, keys::MESH_KEY)
    ))
}

/// Returns one route's target document and target host document.
fn get_route_target<'a>(config: &'a Config, route: &Value) -> (Value, &'a Value) {
    let target_value = Value::Object(get_object_clone_field(route, keys::TARGET_KEY));
    let target_host = &config.hosts_by_id[&get_string_field(&target_value, keys::HOST_KEY)];
    (target_value, target_host)
}

/// Builds a Traefik route's target URL from its target host and port.
pub fn route_target_url(config: &Config, route: &Value) -> Result<String, ConfigError> {
    let (target_value, target_host) = get_route_target(config, route);
    let path = get_optional_string_field_value(&target_value, keys::PATH_KEY).unwrap_or_default();
    let scheme = get_string_field(&target_value, keys::SCHEME_KEY);
    let port = get_field_value(&target_value, keys::PORT_KEY);
    Ok(format!(
        "{scheme}://{}:{port}{path}",
        address_value(target_host, keys::MESH_KEY)
    ))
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

/// Maps route names to their route documents.
pub(crate) fn build_route_by_name(config: &Config) -> BTreeMap<String, Value> {
    match &config.routes {
        Some(routes) => {
            crate::config::get_routes_by_name(crate::config::get_route_documents(routes))
        }
        None => BTreeMap::new(),
    }
}

/// Builds one `io.otti.route.{alias}.{part}` label key.
pub(crate) fn build_route_label_key(alias: &str, part: &str) -> String {
    build_templated_text(
        keys::ROUTE_LABEL_ALIAS_FORMAT,
        &[("{alias}", alias), ("{part}", part)],
    )
}

/// Returns the routes document of a config, null when absent.
pub(crate) fn get_routes_value(config: &Config) -> Value {
    config.routes.clone().unwrap_or(Value::Null)
}

/// Returns the route documents of a config, empty when routes are absent.
pub(crate) fn get_routes_documents(config: &Config) -> Vec<Value> {
    match &config.routes {
        Some(routes) => get_route_documents(routes).to_vec(),
        None => Vec::new(),
    }
}

/// Builds the host, via and note Otti labels of one route.
pub(crate) fn build_route_labels(
    config: &Config,
    route: &Value,
    alias: &str,
    note: String,
) -> Map<String, Value> {
    let mut labels = Map::new();
    labels.insert(
        build_route_label_key(alias, keys::HOST_KEY),
        Value::String(get_string_field(route, keys::HOSTNAME_KEY)),
    );
    labels.insert(
        build_route_label_key(alias, keys::VIA_KEY),
        Value::String(route_via_chain(config, route)),
    );
    labels.insert(
        build_route_label_key(alias, keys::NOTE_KEY),
        Value::String(note),
    );
    labels
}
