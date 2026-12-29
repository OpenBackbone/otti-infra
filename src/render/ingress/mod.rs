//! Ingress render emitters: Caddy, Traefik, Authelia and Compose overrides.
//!
//! Ported from otti-platform `platform/render/render_ingress.py`
//! (Apache-2.0): same artifacts, same bytes, same errors.

mod authelia;
mod caddy;
mod compose;
mod traefik;

use crate::config::Config;
use crate::constant as keys;
use crate::error::{OutputError, RenderError};
use crate::render::format::format_json_document;
use crate::render::output::RenderedOutputs;
use crate::render::value::get_string_field;
use crate::text::build_templated_text;

pub use authelia::{
    build_authelia_document, build_oidc_authorization_policies, build_oidc_client, group_subjects,
    oidc_authorization_policy_name, render_authelia_configuration,
};
pub use caddy::{
    caddy_portal_block, caddy_site, caddy_zone_block, cookie_filter, proxy_block, render_caddyfile,
};
pub use compose::{build_compose_override, compose_projects};
pub use traefik::{
    edge_mesh_ip, fixed_traefik_routes, render_traefik_compose_override, render_traefik_dashboard,
    render_traefik_edge, render_traefik_env, render_traefik_route, routing_mesh_ip,
    traefik_management_route,
};

/// Stores one ingress output, rejecting colliding paths.
pub fn add_ingress_output(
    outputs: &mut RenderedOutputs,
    relative_path: &str,
    text: &str,
) -> Result<(), OutputError> {
    if outputs.contains_key(relative_path) {
        return Err(OutputError::new(build_templated_text(
            keys::DUPLICATE_INGRESS_OUTPUT_MESSAGE,
            &[(keys::MESSAGE_PLACEHOLDER, relative_path)],
        )));
    }
    outputs.insert(relative_path.to_string(), text.to_string());
    Ok(())
}

/// Renders every ingress artifact keyed by its relative path.
pub fn render_ingress_outputs(config: &Config) -> Result<RenderedOutputs, RenderError> {
    let mut outputs = RenderedOutputs::new();
    outputs.insert(
        keys::OUTPUT_INGRESS_CADDYFILE.to_string(),
        render_caddyfile(config)?,
    );
    outputs.insert(
        keys::OUTPUT_TRAEFIK_EDGE.to_string(),
        render_traefik_edge(config)?,
    );
    outputs.insert(
        keys::OUTPUT_TRAEFIK_ENV.to_string(),
        render_traefik_env(config)?,
    );
    outputs.insert(
        keys::OUTPUT_AUTHELIA_CONFIG.to_string(),
        render_authelia_configuration(config)?,
    );
    append_optional_ingress_outputs(config, &mut outputs)?;
    append_route_ingress_outputs(config, &mut outputs)?;
    append_compose_ingress_outputs(config, &mut outputs)?;
    Ok(outputs)
}

/// Appends the optional dashboard and Traefik override outputs.
fn append_optional_ingress_outputs(
    config: &Config,
    outputs: &mut RenderedOutputs,
) -> Result<(), RenderError> {
    if let Some(dashboard) = render_traefik_dashboard(config)? {
        add_ingress_output(outputs, keys::OUTPUT_TRAEFIK_DASHBOARD, &dashboard)?;
    }
    if let Some(compose_override) = render_traefik_compose_override(config)? {
        add_ingress_output(
            outputs,
            keys::OUTPUT_TRAEFIK_COMPOSE_OVERRIDE,
            &compose_override,
        )?;
    }
    Ok(())
}

/// Appends the fixed Traefik route files.
fn append_route_ingress_outputs(
    config: &Config,
    outputs: &mut RenderedOutputs,
) -> Result<(), RenderError> {
    for route in fixed_traefik_routes(config) {
        let name = get_string_field(&route, keys::NAME_KEY);
        let relative_path = build_templated_text(
            keys::TRAEFIK_ROUTE_PATH_FORMAT,
            &[
                (keys::PREFIX_PLACEHOLDER, keys::OUTPUT_TRAEFIK_ROUTE_PREFIX),
                (keys::NAME_PLACEHOLDER, &name),
            ],
        );
        let text = render_traefik_route(config, &route)?;
        add_ingress_output(outputs, &relative_path, &text)?;
    }
    Ok(())
}

/// Appends the per-project Compose override JSON files.
fn append_compose_ingress_outputs(
    config: &Config,
    outputs: &mut RenderedOutputs,
) -> Result<(), RenderError> {
    for project in compose_projects(config) {
        let document = build_compose_override(config, &project)?;
        let text = format_json_document(&document);
        let relative_path = build_templated_text(
            keys::COMPOSE_OVERRIDE_PATH_FORMAT,
            &[
                (
                    keys::PREFIX_PLACEHOLDER,
                    keys::OUTPUT_COMPOSE_OVERRIDE_PREFIX,
                ),
                (keys::PROJECT_PLACEHOLDER, &project),
            ],
        );
        add_ingress_output(outputs, &relative_path, &text)?;
    }
    Ok(())
}
