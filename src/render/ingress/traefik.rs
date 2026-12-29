use crate::config::Config;
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::format::{join_lines, yaml_document_text};
use crate::render::routes::{
    address_value, get_routes_documents, get_routes_value, route_target_url,
};
use crate::render::value::{
    build_object, get_field_value, get_role_host, get_role_host_id, get_string_field,
};
use crate::text::build_templated_text;
use serde_json::Value;

/// Returns the ingress-edge host's mesh address.
pub fn edge_mesh_ip(config: &Config) -> Result<String, ConfigError> {
    Ok(address_value(
        get_role_host(config, keys::ROLE_INGRESS_EDGE),
        keys::MESH_KEY,
    ))
}

/// Returns the ingress-routing host's mesh address.
pub fn routing_mesh_ip(config: &Config) -> Result<String, ConfigError> {
    Ok(address_value(
        get_role_host(config, keys::ROLE_INGRESS_ROUTING),
        keys::MESH_KEY,
    ))
}

/// Returns the fixed Traefik management route when one is configured.
pub fn traefik_management_route(config: &Config) -> Option<Value> {
    get_routes_documents(config)
        .iter()
        .find(|route| get_string_field(route, keys::VIA_KEY) == keys::VIA_TRAEFIK_MANAGEMENT)
        .cloned()
}

/// Renders the fixed Traefik edge listener configuration.
pub fn render_traefik_edge(config: &Config) -> Result<String, ConfigError> {
    let edge_ip = edge_mesh_ip(config)?;
    let document = build_object(vec![(
        "http",
        build_object(vec![(
            "middlewares",
            build_object(vec![(
                "public-edge",
                build_object(vec![(
                    "ipAllowList",
                    build_object(vec![(
                        "sourceRange",
                        Value::Array(vec![Value::String(build_templated_text(
                            keys::TRAEFIK_EDGE_SOURCE_RANGE_FORMAT,
                            &[("{edge_ip}", &edge_ip)],
                        ))]),
                    )]),
                )]),
            )]),
        )]),
    )]);
    yaml_document_text(&document)
}

/// Renders the Traefik dashboard route file, when configured.
pub fn render_traefik_dashboard(config: &Config) -> Result<Option<String>, ConfigError> {
    let Some(route) = traefik_management_route(config) else {
        return Ok(None);
    };
    let host = get_string_field(&route, keys::HOSTNAME_KEY);
    let rule = build_templated_text(keys::TRAEFIK_DASHBOARD_RULE_FORMAT, &[("{host}", &host)]);
    let router = build_object(vec![
        (
            "entryPoints",
            Value::Array(vec![Value::String("management".to_string())]),
        ),
        ("rule", Value::String(rule)),
        ("service", Value::String("api@internal".to_string())),
    ]);
    let routers = build_object(vec![(keys::TRAEFIK_MANAGEMENT_ROUTER, router)]);
    let http = build_object(vec![("routers", routers)]);
    let document = build_object(vec![("http", http)]);
    Ok(Some(yaml_document_text(&document)?))
}

/// Renders the Traefik Compose override, when configured.
pub fn render_traefik_compose_override(config: &Config) -> Result<Option<String>, ConfigError> {
    let Some(route) = traefik_management_route(config) else {
        return Ok(None);
    };
    let edge_host = get_role_host_id(config, keys::ROLE_INGRESS_EDGE);
    let via = build_templated_text(
        keys::TRAEFIK_VIA_FORMAT,
        &[
            ("{edge_host}", &edge_host),
            ("{caddy}", keys::CADDY_NODE),
            ("{authelia}", keys::AUTHELIA_NODE),
        ],
    );
    let labels = build_object(vec![
        (
            "io.otti.route.traefik.host",
            Value::String(get_string_field(&route, keys::HOSTNAME_KEY)),
        ),
        ("io.otti.route.traefik.via", Value::String(via)),
        (
            "io.otti.route.traefik.note",
            Value::String(keys::TRAEFIK_ROUTE_NOTE.to_string()),
        ),
    ]);
    let service = build_object(vec![("labels", labels)]);
    let services = build_object(vec![("traefik", service)]);
    let document = build_object(vec![("services", services)]);
    Ok(Some(yaml_document_text(&document)?))
}

/// Returns the routes rendered as fixed Traefik dynamic-config files.
pub fn fixed_traefik_routes(config: &Config) -> Vec<Value> {
    get_routes_documents(config)
        .iter()
        .filter(|route| {
            get_string_field(route, keys::VIA_KEY) == keys::VIA_TRAEFIK
                && !get_field_value(route, keys::TARGET_KEY).is_null()
        })
        .cloned()
        .collect()
}

/// Renders one fixed Traefik route file.
pub fn render_traefik_route(config: &Config, route: &Value) -> Result<String, ConfigError> {
    let host = get_string_field(route, keys::HOSTNAME_KEY);
    let url = route_target_url(config, route)?;
    let document = build_object(vec![(
        "http",
        build_object(vec![
            (
                "routers",
                build_object(vec![(
                    &host,
                    build_object(vec![
                        (
                            "rule",
                            Value::String(build_templated_text(
                                keys::TRAEFIK_HOST_RULE_FORMAT,
                                &[("{host}", &host)],
                            )),
                        ),
                        (
                            "entryPoints",
                            Value::Array(vec![Value::String("ingress".to_string())]),
                        ),
                        ("service", Value::String(host.clone())),
                    ]),
                )]),
            ),
            (
                "services",
                build_object(vec![(
                    &host,
                    build_object(vec![(
                        "loadBalancer",
                        build_object(vec![(
                            "servers",
                            Value::Array(vec![build_object(vec![("url", Value::String(url))])]),
                        )]),
                    )]),
                )]),
            ),
        ]),
    )]);
    yaml_document_text(&document)
}

/// Renders the Traefik `.env` file.
pub fn render_traefik_env(config: &Config) -> Result<String, ConfigError> {
    let routes = get_routes_value(config);
    let edge_host_id = get_role_host_id(config, keys::ROLE_INGRESS_EDGE);
    let routing_ip = routing_mesh_ip(config)?;
    let edge_ip = edge_mesh_ip(config)?;
    let mut lines = vec![
        keys::RENDERED_COMMENT.to_string(),
        build_templated_text(
            keys::INGRESS_BIND_IP_FORMAT,
            &[("{routing_ip}", &routing_ip)],
        ),
        build_templated_text(keys::INGRESS_EDGE_IP_FORMAT, &[("{edge_ip}", &edge_ip)]),
        build_templated_text(
            keys::INGRESS_EDGE_HOST_FORMAT,
            &[("{edge_host_id}", &edge_host_id)],
        ),
    ];
    if let Some(management) = traefik_management_route(config) {
        lines.push(build_templated_text(
            keys::TRAEFIK_HOST_ENV_FORMAT,
            &[("{host}", &get_string_field(&management, keys::HOSTNAME_KEY))],
        ));
    }
    lines.push(build_templated_text(
        keys::INGRESS_MANAGED_LABEL_FORMAT,
        &[(
            "{label}",
            &get_string_field(&routes, keys::TRAEFIK_LABEL_KEY),
        )],
    ));
    Ok(join_lines(&lines))
}
