//! Config loading and validation through the public API.

use otti_infra::config::load_config;
use otti_infra::constant::{HOSTS_FILE, WORKLOADS_DIRECTORY};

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
        common::build_example_config(Some(common::constant::UNKNOWN_WORKLOAD_HOST_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("unknown workload host is rejected");
    let workload_path = config_directory
        .join(WORKLOADS_DIRECTORY)
        .join(common::constant::DEMO_WORKLOAD_FILE);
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
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::LATEST_IMAGE_TAG_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("latest image tag is rejected");
    let workload_path = config_directory
        .join(WORKLOADS_DIRECTORY)
        .join(common::constant::DEMO_WORKLOAD_FILE);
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
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::DUPLICATE_HOST_ID_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("duplicate host id is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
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
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::INVALID_IPV4_LAN_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("invalid IPv4 lan is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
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
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::MISSING_HOST_ID_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("missing host id is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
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
        common::build_example_config(Some(common::constant::INVALID_IPV4_DOUBLE_QUOTE_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("invalid IPv4 lan is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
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
        common::build_example_config(Some(common::constant::INVALID_IPV4_SINGLE_QUOTE_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("invalid IPv4 lan is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: $.hosts[1].lan: \"bad'ip\" is not a 'ipv4'",
            hosts_path.display()
        )
    );
}

/// Rejects a float instance format with the Python strict-integer message.
#[test]
fn rejects_float_instance_format() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::FLOAT_FORMAT_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("float format is rejected");
    let instance_path = config_directory.join(otti_infra::constant::INSTANCE_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: $.format: 1.0 is not of type 'integer'",
            instance_path.display()
        )
    );
}

/// Rejects a boolean instance format with Python's `True` repr.
#[test]
fn rejects_boolean_instance_format() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::BOOLEAN_FORMAT_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("boolean format is rejected");
    let instance_path = config_directory.join(otti_infra::constant::INSTANCE_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: $.format: 1 was expected\n{}: $.format: True is not of type 'integer'",
            instance_path.display(),
            instance_path.display()
        )
    );
}

/// Reports a duplicate YAML key with PyYAML's marked diagnostic.
#[test]
fn rejects_duplicate_yaml_key() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::DUPLICATE_KEY_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("duplicate key is rejected");
    let instance_path = config_directory.join(otti_infra::constant::INSTANCE_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: mapping\n  in \"<unicode string>\", line 2, column 1:\n    format: 1\n    ^\nduplicate key 'format'\n  in \"<unicode string>\", line 3, column 1:\n    format: 1\n    ^",
            instance_path.display()
        )
    );
}

/// Accepts a dotted netmask lan network and normalizes it to a prefix.
#[test]
fn accepts_dotted_netmask_lan() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::NETMASK_LAN_VARIANT));
    let config = load_config(&config_directory).expect("netmask lan loads");
    let lan = config
        .instance
        .get(otti_infra::constant::NETWORKS_KEY)
        .and_then(serde_json::Value::as_object)
        .and_then(|networks| networks.get(otti_infra::constant::LAN_KEY))
        .and_then(serde_json::Value::as_str)
        .expect("normalized lan network");
    assert_eq!(lan, "192.0.2.0/24");
}

/// Rejects host addresses outside a bare-address lan network (`/32`).
#[test]
fn rejects_host_outside_bare_lan_network() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::BARE_LAN_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("host outside the bare lan network is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: $.hosts[1].lan: `192.0.2.10` is outside networks.lan `192.0.2.0/32`",
            hosts_path.display()
        )
    );
}

/// Rejects a signed CIDR prefix length like Python's `IPv4Network`.
#[test]
fn rejects_signed_cidr_prefix() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::SIGNED_PREFIX_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("signed prefix is rejected");
    let instance_path = config_directory.join(otti_infra::constant::INSTANCE_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: $.networks.lan: invalid IPv4 CIDR `192.0.2.0/+24`",
            instance_path.display()
        )
    );
}

/// Attempts a directory named like a workload file, like Python's glob.
#[test]
fn rejects_workload_directory_entry() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::WORKLOAD_DIRECTORY_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("workload directory entry is rejected");
    let workload_path = config_directory.join(WORKLOADS_DIRECTORY).join("bad.yaml");
    assert_eq!(
        error.0,
        format!(
            "{}: [Errno 21] Is a directory: '{}'",
            workload_path.display(),
            workload_path.display()
        )
    );
}

/// Reports a missing hosts file with Python's `OSError` diagnostic.
#[test]
fn reports_missing_hosts_file_like_python() {
    let (_directory, config_directory) = common::build_example_config(None);
    let hosts_path = config_directory.join(HOSTS_FILE);
    std::fs::remove_file(&hosts_path).expect("remove hosts file");
    let error = load_config(&config_directory)
        .err()
        .expect("missing hosts file is rejected");
    assert_eq!(
        error.0,
        format!(
            "{}: [Errno 2] No such file or directory: '{}'",
            hosts_path.display(),
            hosts_path.display()
        )
    );
}
