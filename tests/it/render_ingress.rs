//! Ingress render emitters against the Python engine's example outputs.

use otti_infra::config::Config;
use otti_infra::constant as keys;
use otti_infra::render_ingress;
use serde_json::Value;

use crate::common;

/// Renders the Caddyfile for one config and compares it with its fixture.
fn assert_caddyfile(fixture_name: &str, config: &Config) {
    let rendered = render_ingress::render_caddyfile(config).expect("caddyfile renders");
    common::assert_rendered_output_matches(fixture_name, keys::OUTPUT_INGRESS_CADDYFILE, &rendered);
}

/// Renders the Traefik env file for one config and compares it with its fixture.
fn assert_traefik_env(fixture_name: &str, config: &Config) {
    let rendered = render_ingress::render_traefik_env(config).expect("env renders");
    common::assert_rendered_output_matches(fixture_name, keys::OUTPUT_TRAEFIK_ENV, &rendered);
}

/// Builds the expected management-route Authelia document from shared rules.
fn build_expected_management_authelia_config() -> Value {
    let base_text = common::read_expected_output(
        common::constant::RENDERED_EXAMPLE_NAME,
        keys::OUTPUT_AUTHELIA_CONFIG,
    );
    let mut expected = common::parse_yaml_document(&base_text);
    let rules_text = common::read_expected_output(
        common::constant::RENDERED_MANAGEMENT_ROUTE_NAME,
        common::constant::MANAGEMENT_AUTHELIA_RULES_PATH,
    );
    let management_rules = common::parse_yaml_document(&rules_text);
    let base_rules = expected[keys::AUTHELIA_ACCESS_CONTROL_KEY][keys::AUTHELIA_RULES_KEY]
        .as_array()
        .expect("example authelia rules")
        .clone();
    let mut combined = management_rules
        .as_array()
        .expect("management authelia rules")
        .clone();
    combined.extend(base_rules);
    expected[keys::AUTHELIA_ACCESS_CONTROL_KEY][keys::AUTHELIA_RULES_KEY] = Value::Array(combined);
    expected
}

/// Renders the Caddyfile byte-identically to the Python engine.
#[test]
fn renders_caddyfile() {
    let (_directory, config) = common::load_example_config(None);
    assert_caddyfile(common::constant::RENDERED_EXAMPLE_NAME, &config);
}

/// Adds wildcard certificate TLS lines to every Caddy site.
#[test]
fn renders_caddyfile_with_wildcard_certificate() {
    let (_directory, config) =
        common::load_example_config_with_edit(keys::ROUTES_FILE, |document| {
            document[keys::WILDCARD_CERT_KEY] = Value::Bool(true);
        });
    assert_caddyfile(common::constant::RENDERED_WILDCARD_CERT_NAME, &config);
}

/// Renders the Traefik edge file byte-identically to the Python engine.
#[test]
fn renders_traefik_edge() {
    let (_directory, config) = common::load_example_config(None);
    let rendered = render_ingress::render_traefik_edge(&config).expect("edge renders");
    common::assert_rendered_output_matches(
        common::constant::RENDERED_EXAMPLE_NAME,
        keys::OUTPUT_TRAEFIK_EDGE,
        &rendered,
    );
}

/// Renders the Traefik env file byte-identically to the Python engine.
#[test]
fn renders_traefik_env() {
    let (_directory, config) = common::load_example_config(None);
    assert_traefik_env(common::constant::RENDERED_EXAMPLE_NAME, &config);
}

/// Adds the Traefik management host to the env file.
#[test]
fn renders_traefik_env_with_management_route() {
    let (_directory, config) =
        common::load_example_config_with_route_entry(common::constant::MANAGEMENT_ROUTE_ENTRY_NAME);
    assert_traefik_env(common::constant::RENDERED_MANAGEMENT_ROUTE_NAME, &config);
}

/// Renders the Authelia configuration byte-identically to the Python engine.
#[test]
fn renders_authelia_configuration() {
    let (_directory, config) = common::load_example_config(None);
    let rendered =
        render_ingress::render_authelia_configuration(&config).expect("authelia renders");
    common::assert_rendered_output_matches(
        common::constant::RENDERED_EXAMPLE_NAME,
        keys::OUTPUT_AUTHELIA_CONFIG,
        &rendered,
    );
}

/// Adds owner-only Authelia rules for a Traefik management route.
#[test]
fn renders_authelia_with_management_route() {
    let (_directory, config) =
        common::load_example_config_with_route_entry(common::constant::MANAGEMENT_ROUTE_ENTRY_NAME);
    let rendered =
        render_ingress::render_authelia_configuration(&config).expect("authelia renders");
    assert_eq!(
        common::parse_yaml_document(&rendered),
        build_expected_management_authelia_config()
    );
}

/// Renders no dashboard for the example config, which has no management route.
#[test]
fn renders_no_traefik_dashboard_without_management_route() {
    let (_directory, config) = common::load_example_config(None);
    let rendered = render_ingress::render_traefik_dashboard(&config).expect("dashboard renders");
    assert!(rendered.is_none());
}

/// Renders the management dashboard route matching the Python engine's YAML.
#[test]
fn renders_traefik_dashboard_with_management_route() {
    let (_directory, config) =
        common::load_example_config_with_route_entry(common::constant::MANAGEMENT_ROUTE_ENTRY_NAME);
    let rendered = render_ingress::render_traefik_dashboard(&config)
        .expect("dashboard renders")
        .expect("management dashboard exists");
    common::assert_rendered_yaml_matches(
        common::constant::RENDERED_MANAGEMENT_ROUTE_NAME,
        keys::OUTPUT_TRAEFIK_DASHBOARD,
        &rendered,
    );
}

/// Renders the management Compose override matching the Python engine's YAML.
#[test]
fn renders_traefik_compose_override_with_management_route() {
    let (_directory, config) =
        common::load_example_config_with_route_entry(common::constant::MANAGEMENT_ROUTE_ENTRY_NAME);
    let rendered = render_ingress::render_traefik_compose_override(&config)
        .expect("compose override renders")
        .expect("management compose override exists");
    common::assert_rendered_yaml_matches(
        common::constant::RENDERED_MANAGEMENT_ROUTE_NAME,
        keys::OUTPUT_TRAEFIK_COMPOSE_OVERRIDE,
        &rendered,
    );
}

/// Renders the ingress outputs byte-identically to the Python engine.
#[test]
fn renders_ingress_outputs() {
    let (_directory, config) = common::load_example_config(None);
    let outputs = render_ingress::render_ingress_outputs(&config).expect("ingress renders");
    for (relative_path, text) in &outputs {
        common::assert_rendered_output_matches(
            common::constant::RENDERED_EXAMPLE_NAME,
            relative_path,
            text,
        );
    }
    assert_eq!(
        outputs.len(),
        common::constant::EXAMPLE_INGRESS_ARTIFACT_COUNT,
        "six ingress artifacts render"
    );
}

/// Adds dashboard and Compose override artifacts for a management route.
#[test]
fn renders_management_route_ingress_outputs() {
    let (_directory, config) =
        common::load_example_config_with_route_entry(common::constant::MANAGEMENT_ROUTE_ENTRY_NAME);
    let outputs = render_ingress::render_ingress_outputs(&config).expect("ingress renders");
    for relative_path in common::constant::MANAGEMENT_INGRESS_ARTIFACT_PATHS {
        let rendered = outputs
            .get(relative_path)
            .expect("management ingress output exists");
        common::assert_rendered_yaml_matches(
            common::constant::RENDERED_MANAGEMENT_ROUTE_NAME,
            relative_path,
            rendered,
        );
    }
    assert_eq!(
        outputs.len(),
        common::constant::MANAGEMENT_INGRESS_ARTIFACT_COUNT,
        "eight ingress artifacts render"
    );
}

/// Loads the example config with an OIDC client on the compose-managed
/// demo route.
fn load_example_config_with_demo_compose_client() -> (tempfile::TempDir, Config) {
    common::load_example_config_with_edit(keys::ROUTES_FILE, |document| {
        for route in document[keys::ROUTES_KEY]
            .as_array_mut()
            .expect("routes configured")
        {
            if route.get(keys::COMPOSE_KEY).is_some() {
                route.as_object_mut().expect("route mapping").insert(
                    keys::NAME_KEY.to_string(),
                    Value::String("demo".to_string()),
                );
            }
        }
        document[keys::OIDC_CLIENTS_KEY]
            .as_array_mut()
            .expect("oidc clients configured")
            .push(serde_json::json!({
                keys::ID_KEY: "demo",
                keys::NAME_KEY: "Demo",
                keys::SECRET_HASH_KEY: "$pbkdf2-sha512$310000$demo$placeholder",
                keys::ROUTE_KEY: "demo",
                keys::REDIRECT_PATH_KEY: "/oauth2/callback",
                keys::REQUIRE_PKCE_KEY: true,
            }));
    })
}

/// Builds one rendered OIDC client document by client id.
fn build_rendered_oidc_client(config: &Config, client_id: &str) -> Value {
    let rendered = render_ingress::render_authelia_configuration(config)
        .expect("authelia configuration renders");
    let document = common::parse_yaml_document(&rendered);
    let clients = document["identity_providers"]["oidc"]["clients"]
        .as_array()
        .expect("oidc clients rendered");
    clients
        .iter()
        .find(|client| client[keys::OIDC_CLIENT_ID_KEY] == client_id)
        .expect("oidc client rendered")
        .clone()
}

/// Renders an OIDC client that references a named compose-managed route.
#[test]
fn renders_oidc_client_for_named_compose_route() {
    let (_directory, config) = load_example_config_with_demo_compose_client();
    let demo_client = build_rendered_oidc_client(&config, "demo");
    // Compose-based routes also register the plain-HTTP LAN callback
    // for the workload host, so a LAN-started login can call back.
    assert_eq!(
        demo_client["redirect_uris"],
        serde_json::json!([
            "https://demo.example.com/oauth2/callback",
            "http://192.0.2.10:8081/oauth2/callback"
        ])
    );
}

/// Renders an OIDC client for a target-based route with no LAN callback.
///
/// The example config's `example` client uses the target-based `app`
/// route, so it must keep the public HTTPS callback only.
#[test]
fn renders_oidc_client_for_target_route_without_lan_redirect_uri() {
    let (_directory, config) = common::load_example_config(None);
    let example_client = build_rendered_oidc_client(&config, "example");
    assert_eq!(
        example_client["redirect_uris"],
        serde_json::json!(["https://app.example.com/oauth2/callback"])
    );
}

/// Renders a compose-route OIDC client whose host has no LAN address
/// with the public HTTPS callback only.
#[test]
fn renders_compose_oidc_client_without_lan_address_with_https_only() {
    let (_directory, mut config) = load_example_config_with_demo_compose_client();
    let host_id = config.workloads["demo"][keys::HOST_KEY]
        .as_str()
        .expect("demo workload host")
        .to_string();
    let host = config
        .hosts_by_id
        .get_mut(&host_id)
        .expect("demo workload host document");
    host[keys::ADDRESSES_KEY]
        .as_object_mut()
        .expect("host addresses")
        .remove(keys::LAN_KEY);
    let demo_client = build_rendered_oidc_client(&config, "demo");
    assert_eq!(
        demo_client["redirect_uris"],
        serde_json::json!(["https://demo.example.com/oauth2/callback"])
    );
}

/// Fails with a config error when a compose route's workload is missing,
/// instead of silently omitting its LAN callback.
#[test]
fn rejects_compose_oidc_client_with_missing_workload_for_lan_redirect_uri() {
    let (_directory, mut config) = load_example_config_with_demo_compose_client();
    config.workloads.remove("demo");
    let error = render_ingress::render_authelia_configuration(&config)
        .expect_err("missing LAN workload fails the render");
    assert_eq!(
        error.to_string(),
        "missing workload `demo` for LAN redirect URI"
    );
}

/// Fails with a config error when an OIDC client names an unknown route.
#[test]
fn rejects_oidc_client_with_unknown_route() {
    let (_directory, mut config) = common::load_example_config(None);
    let routes = config.routes.as_mut().expect("routes configured");
    let clients = routes
        .get_mut(keys::OIDC_CLIENTS_KEY)
        .and_then(Value::as_array_mut)
        .expect("oidc clients configured");
    clients[0]
        .as_object_mut()
        .expect("oidc client mapping")
        .insert(
            keys::ROUTE_KEY.to_string(),
            Value::String("missing".to_string()),
        );
    let error = render_ingress::render_authelia_configuration(&config)
        .expect_err("unknown oidc route fails");
    assert_eq!(error.to_string(), "missing route `missing`");
}
