//! Workload render emitters: `.env`, Compose overrides and observability.
//!
//! Ported from otti-platform `platform/render/render_workloads.py`
//! (Apache-2.0): same artifacts, same bytes, same errors.

mod blueprints;
mod observability;
mod overrides;
mod references;

use crate::{
    config::Config,
    constant as keys,
    error::{ConfigError, fail},
    render::{output::RenderedOutputs, value::get_string_field},
    text::build_templated_text,
};
use std::path::Path;

pub use crate::render::format::yaml_document_text;
pub use blueprints::{
    blueprint_compose_path, blueprint_env_values, blueprint_service, render_workload_env,
    resolve_workload_image,
};
pub use observability::{render_observability_prometheus, render_public_alloy};
pub use overrides::{
    add_label_group, build_workload_override_dict, route_label_alias, route_note,
    route_workload_target,
};
pub use references::{
    builtin_env_value, expand_env_template, find_route, observability_host, require_address,
    require_role, require_zone, resolve_host_address, resolve_template_reference, route_hostname,
    workload_host,
};

/// Reads one required text file, failing with the shared path error.
fn read_required_text(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path).map_err(|error| {
        let path_text = path.display().to_string();
        let error_text = error.to_string();
        fail(build_templated_text(
            keys::PATH_ERROR_MESSAGE,
            &[("{path}", &path_text), ("{error}", &error_text)],
        ))
    })
}

/// Builds one workload output path for a project and file name.
fn build_workload_output_path(project: &str, filename: &str) -> String {
    build_templated_text(
        keys::WORKLOAD_OUTPUT_PATH_FORMAT,
        &[
            ("{prefix}", keys::OUTPUT_WORKLOAD_PREFIX),
            ("{project}", project),
            ("{filename}", filename),
        ],
    )
}

/// Returns whether one instance key is present, even when null.
fn instance_has_key(config: &Config, key: &str) -> bool {
    config
        .instance
        .as_object()
        .map(|instance| instance.contains_key(key))
        .unwrap_or(false)
}

/// Renders every workload and observability-agent output.
pub fn render_workload_outputs(
    config: &Config,
    repository_root: &Path,
) -> Result<RenderedOutputs, ConfigError> {
    let mut outputs = RenderedOutputs::new();
    for (project, workload) in &config.workloads {
        if get_string_field(workload, keys::MODE_KEY) != keys::WORKLOAD_MODE_PIPELINE {
            continue;
        }
        let env_path = build_workload_output_path(project, keys::OUTPUT_WORKLOAD_ENV_FILENAME);
        outputs.insert(
            env_path,
            render_workload_env(config, repository_root, project)?,
        );
        if let Some(override_document) = build_workload_override_dict(config, project)? {
            let override_path =
                build_workload_output_path(project, keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME);
            outputs.insert(override_path, yaml_document_text(&override_document)?);
        }
    }
    if instance_has_key(config, keys::PUBLIC_DOMAIN_KEY) || instance_has_key(config, keys::ZONE_KEY)
    {
        outputs.insert(
            keys::OUTPUT_AGENT_PUBLIC_ALLOY.to_string(),
            render_public_alloy(config, repository_root)?,
        );
    }
    if config.workloads.contains_key(keys::OBSERVABILITY_PROJECT) {
        outputs.insert(
            keys::OUTPUT_OBSERVABILITY_PROMETHEUS.to_string(),
            render_observability_prometheus(config)?,
        );
    }
    Ok(outputs)
}
