//! Shared helpers: constants and fixture config assembly.

pub mod constant;

use otti_infra::config::{Config, load_config};
use otti_infra::render_emitters::RenderedOutputs;
use otti_infra::topology::Target;
use std::path::{Path, PathBuf};

/// Copies the example config into a fresh temp directory, then overlays the
/// variant's files (paths relative to the config root) when one is named.
pub fn build_example_config(variant: Option<&str>) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().expect("tempdir");
    copy_directory(
        &constant::fixture_directory(constant::EXAMPLE_CONFIG_NAME),
        directory.path(),
    );
    if let Some(variant_name) = variant {
        copy_directory(&constant::variant_directory(variant_name), directory.path());
    }
    let config_directory = directory.path().to_path_buf();
    (directory, config_directory)
}

/// Recursively copies one fixture directory over a destination directory.
pub fn copy_directory(source: &Path, destination: &Path) {
    for entry in walk_files(source) {
        let relative = entry
            .strip_prefix(source)
            .expect("fixture entry under its root");
        let target = destination.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("create fixture parent");
        }
        std::fs::copy(&entry, &target).expect("copy fixture file");
    }
}

/// Lists every file under one directory, recursively.
fn walk_files(directory: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in std::fs::read_dir(&current).expect("read fixture dir") {
            let entry = entry.expect("fixture dir entry");
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

/// Builds the `load_config` error text for one hosts-document schema message.
pub fn get_hosts_document_error(config_directory: &Path, message: &str) -> String {
    let hosts_path = config_directory.join(otti_infra::constant::HOSTS_FILE);
    format!(
        "{}{}{}",
        hosts_path.display(),
        constant::ERROR_MESSAGE_SEPARATOR,
        message
    )
}

/// Loads the example config pointed at the bundle fixture blueprints.
pub fn load_bundle_config() -> Config {
    let mut config = load_config(&constant::fixture_directory(constant::EXAMPLE_CONFIG_NAME))
        .expect("example config loads");
    config.blueprint_directories = vec![get_bundle_blueprints()];
    config
}

/// Returns the bundle fixture repository root.
pub fn get_bundle_root() -> PathBuf {
    constant::fixture_directory(constant::BUNDLE_EXAMPLE_NAME)
}

/// Returns the bundle fixture blueprint overlay directory.
pub fn get_bundle_blueprints() -> PathBuf {
    get_bundle_root().join("platform").join("blueprints")
}

/// Reads every rendered example output into a rendered-outputs map.
pub fn read_rendered_outputs() -> RenderedOutputs {
    let root = constant::fixture_directory("rendered.example");
    let mut outputs = RenderedOutputs::new();
    collect_rendered_outputs(&root, &root, &mut outputs);
    outputs
}

/// Recursively collects rendered outputs under one directory.
fn collect_rendered_outputs(root: &Path, directory: &Path, outputs: &mut RenderedOutputs) {
    for entry in std::fs::read_dir(directory).expect("rendered dir reads") {
        let entry = entry.expect("rendered dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_rendered_outputs(root, &path, outputs);
        } else {
            let relative = path
                .strip_prefix(root)
                .expect("rendered file under its root")
                .display()
                .to_string();
            let text = std::fs::read_to_string(&path).expect("rendered file reads");
            outputs.insert(relative, text);
        }
    }
}

/// Builds the demo workload target of the example instance.
pub fn build_demo_target() -> Target {
    Target {
        kind: otti_infra::constant::TARGET_KIND_WORKLOAD.to_string(),
        name: constant::DEMO_PROJECT.to_string(),
        host_id: "worker-01".to_string(),
        host_alias: None,
        group: None,
        mode: otti_infra::constant::WORKLOAD_MODE_PIPELINE.to_string(),
    }
}
