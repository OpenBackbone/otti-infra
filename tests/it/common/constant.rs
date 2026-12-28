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

/// File name of the example config's `demo` workload document.
pub const DEMO_WORKLOAD_FILE: &str = "demo.yaml";
/// Variant referencing a workload host that does not exist.
pub const UNKNOWN_WORKLOAD_HOST_VARIANT: &str = "unknown-workload-host";
/// Variant tagging a workload image with the unpinned `latest` tag.
pub const LATEST_IMAGE_TAG_VARIANT: &str = "latest-image-tag";
/// Variant duplicating a host id.
pub const DUPLICATE_HOST_ID_VARIANT: &str = "duplicate-host-id";
/// Variant with an invalid IPv4 `lan` address.
pub const INVALID_IPV4_LAN_VARIANT: &str = "invalid-ipv4-lan";
/// Variant removing the `id` from the first host.
pub const MISSING_HOST_ID_VARIANT: &str = "missing-host-id";
/// Variant with a double quote inside an invalid IPv4 value.
pub const INVALID_IPV4_DOUBLE_QUOTE_VARIANT: &str = "invalid-ipv4-double-quote";
/// Variant with a single quote inside an invalid IPv4 value.
pub const INVALID_IPV4_SINGLE_QUOTE_VARIANT: &str = "invalid-ipv4-single-quote";
/// Variant setting the instance format to a float.
pub const FLOAT_FORMAT_VARIANT: &str = "float-format";
/// Variant setting the instance format to a boolean.
pub const BOOLEAN_FORMAT_VARIANT: &str = "boolean-format";
/// Variant duplicating the instance format key.
pub const DUPLICATE_KEY_VARIANT: &str = "duplicate-key";
/// Variant writing the instance lan network as a dotted netmask.
pub const NETMASK_LAN_VARIANT: &str = "netmask-lan";
/// Variant writing the instance lan network as a bare address.
pub const BARE_LAN_VARIANT: &str = "bare-lan";
/// Variant writing the instance lan prefix with a plus sign.
pub const SIGNED_PREFIX_VARIANT: &str = "signed-prefix";
/// Variant adding a directory named like a workload file.
pub const WORKLOAD_DIRECTORY_VARIANT: &str = "workload-directory";
