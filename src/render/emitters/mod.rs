//! Core render emitters: SSH, deploy, routes, probes and the Otti agents.
//!
//! Ported from otti-platform `platform/render/render_emitters.py`
//! (Apache-2.0): same artifacts, same bytes, same errors.

mod agents;
mod deploy;
mod manifest;
mod probes;

use crate::config::Config;
use crate::constant as keys;
use crate::error::RenderError;
use std::path::Path;

pub use super::format::{format_yaml_scalar, yaml_document_text};
pub use super::output::{RenderedOutputs, add_outputs, write_outputs};
pub use super::routes::{
    address_value, route_target_url, route_upstream, route_via_chain, traefik_upstream,
};
pub use agents::{
    build_agent_labels, build_inventory_device, build_inventory_document,
    build_inventory_transport, build_otti_agent_document, render_otti_agent_outputs,
};
pub use deploy::{
    deploy_target, render_deploy_hosts_json, render_deploy_sync_hosts_tsv,
    render_ingress_hosts_tsv, render_ssh_config, sync_aliases,
};
pub use manifest::render_routes_json;
pub use probes::{
    build_probe_entries, external_probe_service, probe_labels, probe_sort_key, render_targets_yaml,
};

/// Renders every output artifact keyed by its relative path.
///
/// Generic blueprints resolve from `<repository_root>/platform/blueprints`
/// after the configured blueprint overlay directories.
pub fn render_all(config: &Config, repository_root: &Path) -> Result<RenderedOutputs, RenderError> {
    let mut outputs = RenderedOutputs::new();
    outputs.insert(
        keys::OUTPUT_SSH_CONFIG.to_string(),
        render_ssh_config(config)?,
    );
    outputs.insert(
        keys::OUTPUT_HOSTS_JSON.to_string(),
        render_deploy_hosts_json(config)?,
    );
    outputs.insert(
        keys::OUTPUT_SYNC_HOSTS_TSV.to_string(),
        render_deploy_sync_hosts_tsv(config)?,
    );
    if config.routes.is_some() {
        outputs.insert(
            keys::OUTPUT_ROUTES_JSON.to_string(),
            render_routes_json(config)?,
        );
        outputs.insert(
            keys::OUTPUT_INGRESS_HOSTS_TSV.to_string(),
            render_ingress_hosts_tsv(config)?,
        );
    }
    if !config.probes.is_empty()
        || config.routes.is_some()
        || config.workloads.contains_key(keys::OBSERVABILITY_PROJECT)
    {
        outputs.insert(
            keys::OUTPUT_TARGETS_YML.to_string(),
            render_targets_yaml(config)?,
        );
    }
    add_outputs(&mut outputs, &render_otti_agent_outputs(config)?)?;
    if config.routes.is_some() {
        add_outputs(
            &mut outputs,
            &crate::render_ingress::render_ingress_outputs(config)?,
        )?;
    }
    add_outputs(
        &mut outputs,
        &crate::render_workloads::render_workload_outputs(config, repository_root)?,
    )?;
    Ok(outputs)
}
