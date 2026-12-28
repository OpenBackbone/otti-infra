//! Config loading and validation through the public API.

use otti_infra::config::load_config;

use crate::common;

/// Loads the synthetic example config and checks its normalized shape.
#[test]
fn loads_example_config() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    assert_eq!(config.hosts.len(), 6);
    assert!(config.workloads.contains_key("demo"));
    assert!(config.workloads.contains_key("worker-agent"));
    assert!(config.routes.is_some());
    assert_eq!(config.probes.len(), 2);
}

/// Loads the minimal fixture config, which has no routes or probes file.
#[test]
fn loads_minimal_config() {
    let config_directory =
        common::constant::fixture_directory(common::constant::MINIMAL_CONFIG_NAME);
    let config = load_config(&config_directory).expect("minimal config loads");
    assert!(config.routes.is_none());
    assert!(config.probes.is_empty());
    assert!(config.workloads.contains_key("hello"));
}

/// Rejects a workload whose host does not exist.
#[test]
fn rejects_unknown_workload_host() {
    let (_directory, config_directory) =
        common::build_example_config(Some("unknown-workload-host"));
    let error = load_config(&config_directory)
        .err()
        .expect("unknown workload host is rejected");
    assert!(error.0.contains("references unknown host"), "{}", error.0);
}

/// Rejects a workload image using the unpinned `latest` tag.
#[test]
fn rejects_latest_image_tag() {
    let (_directory, config_directory) = common::build_example_config(Some("latest-image-tag"));
    let error = load_config(&config_directory)
        .err()
        .expect("latest image tag is rejected");
    assert!(error.0.contains("`:latest`"), "{}", error.0);
}

/// Rejects duplicate host ids.
#[test]
fn rejects_duplicate_host_id() {
    let (_directory, config_directory) = common::build_example_config(Some("duplicate-host-id"));
    let error = load_config(&config_directory)
        .err()
        .expect("duplicate host id is rejected");
    assert!(error.0.contains("duplicate host id"), "{}", error.0);
}
