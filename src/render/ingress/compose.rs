use crate::config::Config;
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::routes::{get_routes_documents, get_routes_value};
use crate::render::value::{build_object, get_field_value, get_string_field};
use crate::text::build_templated_text;
use serde_json::{Map, Value};

use super::traefik::build_traefik_host_rule;

/// Lists the Compose projects that get a Traefik label override.
pub fn compose_projects(config: &Config) -> Vec<String> {
    let mut projects: Vec<String> = Vec::new();
    for route in get_routes_documents(config) {
        append_compose_project(&mut projects, &route);
    }
    projects.sort();
    projects.dedup();
    projects
}

/// Appends one route's Compose project, when it declares one.
fn append_compose_project(projects: &mut Vec<String>, route: &Value) {
    if let Some(compose) = route
        .get(keys::COMPOSE_KEY)
        .filter(|field| !field.is_null())
        && let Some(project) = compose.get(keys::PROJECT_KEY).and_then(Value::as_str)
        && !projects.iter().any(|existing| existing == project)
    {
        projects.push(project.to_string());
    }
}

/// Builds one project's Traefik Compose-override document.
pub fn build_compose_override(config: &Config, project: &str) -> Result<Value, ConfigError> {
    let routes = get_routes_value(config);
    let label_key = get_string_field(&routes, keys::TRAEFIK_LABEL_KEY);
    let mut services = Map::new();
    for route in get_routes_documents(config) {
        append_compose_override_service(&mut services, &route, project, &label_key);
    }
    Ok(build_object(vec![(
        keys::SERVICES_KEY,
        Value::Object(services),
    )]))
}

/// Appends one service's Traefik labels to a Compose override, when it matches.
fn append_compose_override_service(
    services: &mut Map<String, Value>,
    route: &Value,
    project: &str,
    label_key: &str,
) {
    let compose = match route
        .get(keys::COMPOSE_KEY)
        .filter(|field| !field.is_null())
    {
        Some(compose) => compose,
        None => return,
    };
    if get_string_field(compose, keys::PROJECT_KEY) != project {
        return;
    }
    services.insert(
        get_string_field(compose, keys::SERVICE_KEY),
        build_compose_override_service_value(route, compose, label_key),
    );
}

/// Builds one service's Traefik label override value.
fn build_compose_override_service_value(route: &Value, compose: &Value, label_key: &str) -> Value {
    let host = get_string_field(route, keys::HOSTNAME_KEY);
    let router = host.split('.').next().unwrap_or(&host).to_string();
    let port = get_field_value(compose, keys::PORT_KEY);
    build_object(vec![(
        keys::LABELS_KEY,
        build_object(vec![
            (label_key, Value::String(keys::JSON_TRUE_VALUE.to_string())),
            (
                keys::TRAEFIK_ENABLE_LABEL,
                Value::String(keys::JSON_TRUE_VALUE.to_string()),
            ),
            (
                &build_templated_text(
                    keys::TRAEFIK_ROUTER_RULE_LABEL_FORMAT,
                    &[(keys::ROUTER_PLACEHOLDER, &router)],
                ),
                Value::String(build_traefik_host_rule(&host)),
            ),
            (
                &build_templated_text(
                    keys::TRAEFIK_ROUTER_ENTRYPOINTS_LABEL_FORMAT,
                    &[(keys::ROUTER_PLACEHOLDER, &router)],
                ),
                Value::String(keys::TRAEFIK_INGRESS_ENTRYPOINT.to_string()),
            ),
            (
                &build_templated_text(
                    keys::TRAEFIK_SERVICE_PORT_LABEL_FORMAT,
                    &[(keys::ROUTER_PLACEHOLDER, &router)],
                ),
                Value::String(port.to_string()),
            ),
        ]),
    )])
}
