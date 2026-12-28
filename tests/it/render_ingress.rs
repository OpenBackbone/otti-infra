//! Ingress render emitters against the Python engine's example outputs.

use otti_infra::config::{Config, load_config};
use otti_infra::constant as keys;
use otti_infra::render_ingress;
use serde_json::Value;

use crate::common;

/// Reads one expected rendered artifact of the example config.
fn read_expected_output(relative_path: &str) -> String {
    let path = common::constant::fixture_directory(common::constant::RENDERED_EXAMPLE_NAME)
        .join(relative_path);
    std::fs::read_to_string(&path).expect("expected rendered output exists")
}

/// Loads the synthetic example config.
fn load_example_config() -> (tempfile::TempDir, Config) {
    let (directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    (directory, config)
}

/// Renders the Caddyfile byte-identically to the Python engine.
#[test]
fn renders_caddyfile() {
    let (_directory, config) = load_example_config();
    let rendered = render_ingress::render_caddyfile(&config).expect("caddyfile renders");
    assert_eq!(
        rendered,
        read_expected_output(keys::OUTPUT_INGRESS_CADDYFILE)
    );
}

/// Renders the Traefik edge file byte-identically to the Python engine.
#[test]
fn renders_traefik_edge() {
    let (_directory, config) = load_example_config();
    let rendered = render_ingress::render_traefik_edge(&config).expect("edge renders");
    assert_eq!(rendered, read_expected_output(keys::OUTPUT_TRAEFIK_EDGE));
}

/// Renders the Traefik env file byte-identically to the Python engine.
#[test]
fn renders_traefik_env() {
    let (_directory, config) = load_example_config();
    let rendered = render_ingress::render_traefik_env(&config).expect("env renders");
    assert_eq!(rendered, read_expected_output(keys::OUTPUT_TRAEFIK_ENV));
}

/// Renders the Authelia configuration byte-identically to the Python engine.
#[test]
fn renders_authelia_configuration() {
    let (_directory, config) = load_example_config();
    let rendered =
        render_ingress::render_authelia_configuration(&config).expect("authelia renders");
    assert_eq!(rendered, read_expected_output(keys::OUTPUT_AUTHELIA_CONFIG));
}

/// Renders no dashboard for the example config, which has no management route.
#[test]
fn renders_no_traefik_dashboard_without_management_route() {
    let (_directory, config) = load_example_config();
    let rendered = render_ingress::render_traefik_dashboard(&config).expect("dashboard renders");
    assert!(rendered.is_none());
}

/// Renders the ingress outputs byte-identically to the Python engine.
#[test]
fn renders_ingress_outputs() {
    let (_directory, config) = load_example_config();
    let outputs = render_ingress::render_ingress_outputs(&config).expect("ingress renders");
    for (relative_path, text) in &outputs {
        assert_eq!(
            text,
            &read_expected_output(relative_path),
            "output {relative_path}"
        );
    }
    assert_eq!(outputs.len(), 6, "six ingress artifacts render");
}

/// Fails with a config error when an OIDC client names an unknown route.
#[test]
fn rejects_oidc_client_with_unknown_route() {
    let (_directory, mut config) = load_example_config();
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
