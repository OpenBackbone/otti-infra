use crate::config::{Config, get_route_documents};
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::format::format_json_document;
use crate::render::routes::{get_routes_value, route_target_url, route_upstream};
use crate::render::value::{
    get_field_value, get_present_field, get_string_field, insert_field_value,
};
use serde_json::{Map, Value};

/// Renders `ingress/routes.json`.
pub fn render_routes_json(config: &Config) -> Result<String, ConfigError> {
    let routes_document = get_routes_value(config);
    let mut manifest_routes = Vec::new();
    for route in get_route_documents(&routes_document) {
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
    if get_present_field(route, keys::COMPOSE_KEY).is_none()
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
    match get_present_field(route, keys::COMPOSE_KEY) {
        Some(compose) => {
            insert_field_value(compose, &mut manifest_route, keys::PROJECT_KEY);
            insert_field_value(compose, &mut manifest_route, keys::SERVICE_KEY);
            insert_route_hostname(route, &mut manifest_route);
            insert_field_value(compose, &mut manifest_route, keys::PORT_KEY);
        }
        None => {
            insert_field_value(route, &mut manifest_route, keys::NAME_KEY);
            insert_route_hostname(route, &mut manifest_route);
        }
    }
    manifest_route.insert(
        keys::ACCESS_KEY.to_string(),
        Value::String(get_string_field(route, keys::ACCESS_KEY)),
    );
    manifest_route
}

/// Inserts the route hostname into one routes-manifest entry.
fn insert_route_hostname(route: &Value, manifest_route: &mut Map<String, Value>) {
    manifest_route.insert(
        keys::HOSTNAME_KEY.to_string(),
        Value::String(get_string_field(route, keys::HOSTNAME_KEY)),
    );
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
