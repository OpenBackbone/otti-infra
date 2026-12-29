//! Per-target deployment bundles assembled from sources and rendered outputs.
//!
//! Ported from otti-platform `platform/apply/bundle.py` (Apache-2.0).

use crate::config::Config;
use crate::error::{BundleError, EnvError};
use crate::render_emitters::RenderedOutputs;
use crate::topology::Target;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// Files and manifest for one target's deployment directory.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// The target this bundle deploys.
    pub target: Target,
    /// The blueprint `service.yaml` document, or an empty object.
    pub service: Value,
    /// Bundle files by relative POSIX path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// File modes by relative POSIX path.
    pub modes: BTreeMap<String, u32>,
}

impl Bundle {
    /// Adds one regular file, rejecting unsafe or duplicate paths.
    pub fn add_file(
        &mut self,
        relative_path: &str,
        data: &[u8],
        mode: u32,
    ) -> Result<(), BundleError> {
        let _ = (relative_path, data, mode);
        todo!()
    }

    /// Returns the sorted list of files managed by the deployer.
    pub fn get_managed_paths(&self) -> Vec<String> {
        todo!()
    }

    /// Returns the sorted newline-separated managed file manifest.
    pub fn get_manifest_text(&self) -> String {
        todo!()
    }

    /// Returns rendered `.env` text, or `None` when no rendered env exists.
    pub fn get_env_rendered_text(&self) -> Result<Option<String>, BundleError> {
        todo!()
    }

    /// Returns the optional host-only env file path for this target.
    pub fn get_host_env_path(&self) -> Option<String> {
        todo!()
    }

    /// Returns the required env key names declared by `service.yaml`.
    pub fn get_env_keys(&self) -> Result<Vec<String>, BundleError> {
        todo!()
    }

    /// Returns a deterministic tar archive including the new manifest.
    pub fn build_tar_bytes(&self) -> Vec<u8> {
        todo!()
    }
}

/// Returns a safe relative POSIX path or fails with a bundle error.
pub fn validate_relative_path(relative_path: &str) -> Result<String, BundleError> {
    let _ = relative_path;
    todo!()
}

/// Builds one target's bundle from platform files and rendered outputs.
pub fn build_bundle(
    config: &Config,
    repository_root: &Path,
    target: &Target,
    outputs: &RenderedOutputs,
) -> Result<Bundle, BundleError> {
    let _ = (config, repository_root, target, outputs);
    todo!()
}

/// Chooses the Compose file named by `service.yaml` or the conventional one.
pub fn select_compose_file(bundle: &Bundle) -> Result<String, BundleError> {
    let _ = bundle;
    todo!()
}

/// Returns the configured or conventional pre/post hook path, if any.
pub fn get_hook_path(bundle: &Bundle, phase: &str) -> Result<Option<String>, BundleError> {
    let _ = (bundle, phase);
    todo!()
}

/// Parses `KEY=VALUE` env text, ignoring blank and comment lines.
pub fn parse_env(text: &str) -> Result<BTreeMap<String, String>, EnvError> {
    let _ = text;
    todo!()
}

/// Merges rendered and host-only env text, with host keys winning.
pub fn merge_env(rendered_text: &str, host_text: &str) -> Result<String, EnvError> {
    let _ = (rendered_text, host_text);
    todo!()
}

/// Fails when any required key is missing or empty in merged env values.
pub fn validate_env_keys(
    env_values: &BTreeMap<String, String>,
    required_keys: &[String],
) -> Result<(), EnvError> {
    let _ = (env_values, required_keys);
    todo!()
}
