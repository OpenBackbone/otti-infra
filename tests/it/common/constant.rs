//! Fixture locations shared by the integration tests.

use std::path::{Path, PathBuf};

/// Name of the synthetic example config fixture directory.
pub const EXAMPLE_CONFIG_NAME: &str = "config.example";
/// Name of the minimal config fixture directory.
pub const MINIMAL_CONFIG_NAME: &str = "minimal_config";
/// Directory holding per-test config overrides, keyed by variant name.
pub const VARIANTS_DIRECTORY_NAME: &str = "variants";

/// Returns one fixture directory under `tests/data/`.
pub fn fixture_directory(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(name)
}

/// Returns the directory holding the named variant's override files.
pub fn variant_directory(name: &str) -> PathBuf {
    fixture_directory(VARIANTS_DIRECTORY_NAME).join(name)
}
