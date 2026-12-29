//! Ingress render emitters against the Python engine's example outputs.

use otti_infra::config::Config;
use otti_infra::constant as keys;
use otti_infra::render_ingress;
use serde_json::Value;

use crate::common;

/// Asserts one rendered text artifact matches its expected fixture.
fn assert_text_output(fixture_name: &str, relative_path: &str, rendered: &str) {
    assert_eq!(
        rendered,
        common::read_expected_output(fixture_name, relative_path),
        "output {relative_path}"
    );
}

/// Asserts rendered YAML matches a fixture document despite line wrapping.
fn assert_yaml_output_matches(fixture_name: &str, relative_path: &str, rendered: &str) {
    let actual = common::parse_yaml_document(rendered);
    let expected =
        common::parse_yaml_document(&common::read_expected_output(fixture_name, relative_path));
    assert_eq!(actual, expected, "output {relative_path}");
}

/// Renders the Caddyfile for one config and compares it with its fixture.
fn assert_caddyfile(fixture_name: &str, config: &Config) {
    let rendered = render_ingress::render_caddyfile(config).expect("caddyfile renders");
    assert_text_output(fixture_name, keys::OUTPUT_INGRESS_CADDYFILE, &rendered);
}

/// Renders the Traefik env file for one config and compares it with its fixture.
fn assert_traefik_env(fixture_name: &str, config: &Config) {
    let rendered = render_ingress::render_traefik_env(config).expect("env renders");
    assert_text_output(fixture_name, keys::OUTPUT_TRAEFIK_ENV, &rendered);
}

/// Builds the expected management-route Authelia document from shared rules.
fn expected_management_authelia_config() -> Value {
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
    assert_text_output(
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
    assert_text_output(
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
        expected_management_authelia_config()
    );
}

/// Renders no dashboard for the example config, which has no management route.
#[test]
fn renders_no_traefik_dashboard_without_management_route() {
    let (_directory, config) = common::load_example_config(None);
    let rendered = render_ingress::render_traefik_dashboard(&config).expect("dashboard renders");
    assert!(rendered.is_none());
}

/// Renders the management dashboard route byte-identically to the Python engine.
#[test]
fn renders_traefik_dashboard_with_management_route() {
    let (_directory, config) =
        common::load_example_config_with_route_entry(common::constant::MANAGEMENT_ROUTE_ENTRY_NAME);
    let rendered = render_ingress::render_traefik_dashboard(&config)
        .expect("dashboard renders")
        .expect("management dashboard exists");
    assert_yaml_output_matches(
        common::constant::RENDERED_MANAGEMENT_ROUTE_NAME,
        keys::OUTPUT_TRAEFIK_DASHBOARD,
        &rendered,
    );
}

/// Renders the management Compose override byte-identically to the Python engine.
#[test]
fn renders_traefik_compose_override_with_management_route() {
    let (_directory, config) =
        common::load_example_config_with_route_entry(common::constant::MANAGEMENT_ROUTE_ENTRY_NAME);
    let rendered = render_ingress::render_traefik_compose_override(&config)
        .expect("compose override renders")
        .expect("management compose override exists");
    assert_yaml_output_matches(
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
        assert_text_output(common::constant::RENDERED_EXAMPLE_NAME, relative_path, text);
    }
    assert_eq!(outputs.len(), 6, "six ingress artifacts render");
}

/// Adds dashboard and Compose override artifacts for a management route.
#[test]
fn renders_management_route_ingress_outputs() {
    let (_directory, config) =
        common::load_example_config_with_route_entry(common::constant::MANAGEMENT_ROUTE_ENTRY_NAME);
    let outputs = render_ingress::render_ingress_outputs(&config).expect("ingress renders");
    for relative_path in [
        keys::OUTPUT_TRAEFIK_DASHBOARD,
        keys::OUTPUT_TRAEFIK_COMPOSE_OVERRIDE,
    ] {
        let rendered = outputs
            .get(relative_path)
            .expect("management ingress output exists");
        assert_yaml_output_matches(
            common::constant::RENDERED_MANAGEMENT_ROUTE_NAME,
            relative_path,
            rendered,
        );
    }
    assert_eq!(outputs.len(), 8, "eight ingress artifacts render");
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
