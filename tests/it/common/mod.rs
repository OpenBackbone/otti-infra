//! Shared helpers: constants and fixture config assembly.

pub mod constant;

use std::path::Path;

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
