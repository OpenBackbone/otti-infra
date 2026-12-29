//! Workload Compose overrides and Otti route labels.
use super::references::workload_host;
use crate::config::Config;
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::render::routes::{build_route_labels, get_routes_documents};
use crate::render::value::{build_object, get_present_field, get_string_field};
use crate::render_ingress::build_compose_override;
use crate::text::build_templated_text;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Chooses the Otti route label alias for one route.
pub fn route_label_alias(route: &Value) -> Result<String, ConfigError> {
    if get_present_field(route, keys::LABEL_KEY).is_some() {
        return Ok(get_string_field(route, keys::LABEL_KEY));
    }
    if get_present_field(route, keys::NAME_KEY).is_some() {
        return Ok(get_string_field(route, keys::NAME_KEY));
    }
    if get_present_field(route, keys::COMPOSE_KEY).is_some() {
        let hostname = get_string_field(route, keys::HOSTNAME_KEY);
        return Ok(hostname
            .split(keys::DOT)
            .next()
            .unwrap_or_default()
            .to_string());
    }
    Err(fail(build_templated_text(
        keys::ROUTE_NO_LABEL_ALIAS_MESSAGE,
        &[("{hostname}", &get_string_field(route, keys::HOSTNAME_KEY))],
    )))
}

/// Returns the Otti route note for one route.
pub fn route_note(route: &Value) -> String {
    if get_present_field(route, keys::NOTE_KEY).is_some() {
        return get_string_field(route, keys::NOTE_KEY);
    }
    if get_string_field(route, keys::ACCESS_KEY) == keys::ACCESS_NATIVE {
        return format!(
            "{}{}",
            keys::ROUTE_NOTE_PREFIX,
            get_string_field(route, keys::NATIVE_REASON_KEY)
        );
    }
    keys::ROUTE_NOTE_BROWSER_MFA.to_string()
}

/// Returns the Compose project and service a route targets, when any.
pub fn route_workload_target(route: &Value) -> Option<(String, String)> {
    if let Some(compose) = get_present_field(route, keys::COMPOSE_KEY) {
        return Some((
            get_string_field(compose, keys::PROJECT_KEY),
            get_string_field(compose, keys::SERVICE_KEY),
        ));
    }
    if let Some(workload) = get_present_field(route, keys::WORKLOAD_KEY) {
        return Some((
            get_string_field(workload, keys::PROJECT_KEY),
            get_string_field(workload, keys::SERVICE_KEY),
        ));
    }
    None
}

/// Merges labels for one service in a workload Compose override.
pub fn add_label_group(
    services: &mut Map<String, Value>,
    service_name: &str,
    labels: &Map<String, Value>,
) {
    let target = services
        .entry(service_name.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(target_object) = target.as_object_mut() {
        for (key, value) in labels {
            target_object.insert(key.clone(), value.clone());
        }
    }
}

/// Appends one route's Otti labels to its target service override.
fn append_route_override_labels(
    config: &Config,
    route: &Value,
    project: &str,
    services: &mut Map<String, Value>,
    compose_route_project: &mut bool,
) -> Result<(), ConfigError> {
    let target = match route_workload_target(route) {
        Some(target) => target,
        None => return Ok(()),
    };
    if target.0 != project {
        return Ok(());
    }
    let alias = route_label_alias(route)?;
    let labels = build_route_labels(config, route, &alias, route_note(route));
    add_label_group(services, &target.1, &labels);
    if let Some(compose) = get_present_field(route, keys::COMPOSE_KEY)
        && get_string_field(compose, keys::PROJECT_KEY) == project
    {
        *compose_route_project = true;
    }
    Ok(())
}

/// Appends the Traefik Compose override labels of one project.
fn append_traefik_override_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
) -> Result<(), ConfigError> {
    let document = build_compose_override(config, project)?;
    let traefik_services = match document.get(keys::SERVICES_KEY).and_then(Value::as_object) {
        Some(services) => services.clone(),
        None => return Ok(()),
    };
    for (service_name, service_spec) in &traefik_services {
        if let Some(labels) = service_spec
            .get(keys::LABELS_KEY)
            .and_then(Value::as_object)
        {
            add_label_group(services, service_name, labels);
        }
    }
    Ok(())
}

/// Appends the Otti server mesh URL label and port mapping of its project.
fn append_otti_server_mesh_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
    service_ports: &mut BTreeMap<String, Vec<String>>,
) -> Result<(), ConfigError> {
    if project != keys::OTTI_SERVER_PROJECT {
        return Ok(());
    }
    let host = workload_host(config, project)?;
    let mesh_ip = match host
        .get(keys::ADDRESSES_KEY)
        .and_then(|addresses| addresses.get(keys::MESH_KEY))
        .and_then(Value::as_str)
    {
        Some(mesh_ip) => mesh_ip.to_string(),
        None => return Ok(()),
    };
    let port = keys::OTTI_SERVER_PORT.to_string();
    let mut labels = Map::new();
    labels.insert(
        keys::OTTI_SERVER_MESH_URL_LABEL.to_string(),
        Value::String(build_templated_text(
            keys::OTTI_SERVER_MESH_URL_FORMAT,
            &[("{mesh_ip}", &mesh_ip), ("{port}", &port)],
        )),
    );
    add_label_group(services, keys::OTTI_SERVER_PROJECT, &labels);
    service_ports.insert(
        keys::OTTI_SERVER_PROJECT.to_string(),
        vec![build_templated_text(
            keys::OTTI_SERVER_PORT_MAPPING_FORMAT,
            &[("{mesh_ip}", &mesh_ip), ("{port}", &port)],
        )],
    );
    Ok(())
}

/// Returns whether one host runs the Docker Alloy collector.
fn is_docker_alloy_host(host: &Value) -> bool {
    match get_present_field(host, keys::MONITORING_KEY) {
        Some(monitoring) => {
            monitoring
                .get(keys::MONITORING_ALLOY_KEY)
                .and_then(Value::as_str)
                == Some(keys::ALLOY_DOCKER)
        }
        None => false,
    }
}

/// Appends one service's Alloy dependency labels for every Docker host.
fn append_alloy_dependency_labels(
    services: &mut Map<String, Value>,
    docker_hosts: &[String],
    service_name: &str,
    note: &str,
) {
    let mut labels = Map::new();
    for host_id in docker_hosts {
        labels.insert(
            build_templated_text(
                keys::ALLOY_DEPENDENCY_KEY_FORMAT,
                &[("{host}", host_id), ("{part}", keys::TARGET_KEY)],
            ),
            Value::String(build_templated_text(
                keys::ALLOY_TARGET_FORMAT,
                &[("{host}", host_id)],
            )),
        );
        labels.insert(
            build_templated_text(
                keys::ALLOY_DEPENDENCY_KEY_FORMAT,
                &[("{host}", host_id), ("{part}", keys::NOTE_KEY)],
            ),
            Value::String(note.to_string()),
        );
    }
    add_label_group(services, service_name, &labels);
}

/// Appends the Alloy dependency labels of the observability project.
fn append_observability_alloy_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
) {
    if project != keys::OBSERVABILITY_PROJECT {
        return;
    }
    let docker_hosts: Vec<String> = config
        .hosts
        .iter()
        .filter(|host| is_docker_alloy_host(host))
        .map(|host| get_string_field(host, keys::ID_KEY))
        .collect();
    if docker_hosts.is_empty() {
        return;
    }
    append_alloy_dependency_labels(
        services,
        &docker_hosts,
        keys::LOKI_JOB_NAME,
        keys::ALLOY_LOKI_NOTE,
    );
    append_alloy_dependency_labels(
        services,
        &docker_hosts,
        keys::PROMETHEUS_JOB_NAME,
        keys::ALLOY_PROMETHEUS_NOTE,
    );
}

/// Builds the final Compose override document from merged service specs.
fn build_override_document(
    services: &Map<String, Value>,
    service_ports: &BTreeMap<String, Vec<String>>,
) -> Option<Value> {
    let service_names: BTreeSet<&String> = services.keys().chain(service_ports.keys()).collect();
    if service_names.is_empty() {
        return None;
    }
    let mut override_services = Map::new();
    for service_name in service_names {
        let mut spec = Map::new();
        if let Some(labels) = services.get(service_name) {
            spec.insert(keys::LABELS_KEY.to_string(), labels.clone());
        }
        if let Some(ports) = service_ports.get(service_name) {
            spec.insert(
                keys::PORTS_KEY.to_string(),
                Value::Array(
                    ports
                        .iter()
                        .map(|port| Value::String(port.clone()))
                        .collect(),
                ),
            );
        }
        override_services.insert(service_name.clone(), Value::Object(spec));
    }
    Some(build_object(vec![(
        keys::SERVICES_KEY,
        Value::Object(override_services),
    )]))
}

/// Builds one workload's dynamic Otti route, alloy and optional mesh override.
pub fn build_workload_override_dict(
    config: &Config,
    project: &str,
) -> Result<Option<Value>, ConfigError> {
    let mut services = Map::new();
    let mut service_ports = BTreeMap::new();
    let mut compose_route_project = false;
    for route in get_routes_documents(config) {
        append_route_override_labels(
            config,
            &route,
            project,
            &mut services,
            &mut compose_route_project,
        )?;
    }
    if compose_route_project {
        append_traefik_override_labels(config, project, &mut services)?;
    }
    append_otti_server_mesh_labels(config, project, &mut services, &mut service_ports)?;
    append_observability_alloy_labels(config, project, &mut services);
    Ok(build_override_document(&services, &service_ports))
}
