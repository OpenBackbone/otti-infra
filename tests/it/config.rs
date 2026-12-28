//! Config loading and validation through the public API.

use otti_infra::config::load_config;
use otti_infra::constant::WORKLOADS_DIRECTORY;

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
    let workload_path = config_directory.join(WORKLOADS_DIRECTORY).join("demo.yaml");
    assert_eq!(
        error.0,
        format!(
            "{}: $.host: workload `demo`.host references unknown host `missing-01`",
            workload_path.display()
        )
    );
}

/// Rejects a workload image using the unpinned `latest` tag.
#[test]
fn rejects_latest_image_tag() {
    let (_directory, config_directory) = common::build_example_config(Some("latest-image-tag"));
    let error = load_config(&config_directory)
        .err()
        .expect("latest image tag is rejected");
    let workload_path = config_directory.join(WORKLOADS_DIRECTORY).join("demo.yaml");
    assert_eq!(
        error.0,
        format!(
            "{}: $.image: workload `demo` image `demo:latest` must not use \
             the `:latest` tag; pin a registry image tag",
            workload_path.display()
        )
    );
}

/// Rejects duplicate host ids.
#[test]
fn rejects_duplicate_host_id() {
    let (_directory, config_directory) = common::build_example_config(Some("duplicate-host-id"));
    let error = load_config(&config_directory)
        .err()
        .expect("duplicate host id is rejected");
    let hosts_path = config_directory.join("hosts.yaml");
    assert_eq!(
        error.0,
        format!(
            "{}: $.hosts[6].id: duplicate host id `edge-01`",
            hosts_path.display()
        )
    );
}

/// Rejects a host whose `lan` is not an IPv4 address, with the schema message.
#[test]
fn rejects_invalid_ipv4_lan() {
    let (_directory, config_directory) = common::build_example_config(Some("invalid-ipv4-lan"));
    let error = load_config(&config_directory)
        .err()
        .expect("invalid IPv4 lan is rejected");
    let hosts_path = config_directory.join("hosts.yaml");
    assert_eq!(
        error.0,
        format!(
            "{}: $.hosts[1].lan: '999.1.1.1' is not a 'ipv4'",
            hosts_path.display()
        )
    );
}

/// Rejects a host without an `id`, with the schema required-property message.
#[test]
fn rejects_missing_host_id() {
    let (_directory, config_directory) = common::build_example_config(Some("missing-host-id"));
    let error = load_config(&config_directory)
        .err()
        .expect("missing host id is rejected");
    let hosts_path = config_directory.join("hosts.yaml");
    assert_eq!(
        error.0,
        format!(
            "{}: $.hosts[0]: 'id' is a required property",
            hosts_path.display()
        )
    );
}

/// Keeps a double quote inside an invalid IPv4 value in the schema message.
#[test]
fn rejects_ipv4_value_containing_double_quote() {
    let (_directory, config_directory) =
        common::build_example_config(Some("invalid-ipv4-double-quote"));
    let error = load_config(&config_directory)
        .err()
        .expect("invalid IPv4 lan is rejected");
    let hosts_path = config_directory.join("hosts.yaml");
    assert_eq!(
        error.0,
        format!(
            "{}: $.hosts[1].lan: 'bad\"ip' is not a 'ipv4'",
            hosts_path.display()
        )
    );
}

/// Double-quotes an IPv4 value containing a single quote, like Python's repr.
#[test]
fn rejects_ipv4_value_containing_single_quote() {
    let (_directory, config_directory) =
        common::build_example_config(Some("invalid-ipv4-single-quote"));
    let error = load_config(&config_directory)
        .err()
        .expect("invalid IPv4 lan is rejected");
    let hosts_path = config_directory.join("hosts.yaml");
    assert_eq!(
        error.0,
        format!(
            "{}: $.hosts[1].lan: \"bad'ip\" is not a 'ipv4'",
            hosts_path.display()
        )
    );
}
