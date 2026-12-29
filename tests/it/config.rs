//! Config loading and validation through the public API.

use otti_infra::config::load_config;
use otti_infra::constant as keys;
use otti_infra::constant::{HOSTS_FILE, WORKLOADS_DIRECTORY};
use serde_json::Value;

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
    assert_eq!(
        error.0,
        common::get_hosts_document_error(
            &config_directory,
            common::constant::INVALID_IPV4_LAN_MESSAGE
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
    assert_eq!(
        error.0,
        common::get_hosts_document_error(
            &config_directory,
            common::constant::MISSING_HOST_ID_MESSAGE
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

/// Reports a duplicate YAML key using `serde_yaml`'s diagnostic.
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
            "{}: duplicate key \"format\" at line 2 column 1",
            instance_path.display()
        )
    );
}

/// Returns the normalized lan network of one config variant.
fn get_variant_lan(variant: &str) -> String {
    let (_directory, config_directory) = common::build_example_config(Some(variant));
    let config = load_config(&config_directory).expect("variant config loads");
    config
        .instance
        .get(otti_infra::constant::NETWORKS_KEY)
        .and_then(serde_json::Value::as_object)
        .and_then(|networks| networks.get(otti_infra::constant::LAN_KEY))
        .and_then(serde_json::Value::as_str)
        .expect("normalized lan network")
        .to_string()
}

/// Accepts a dotted netmask lan network and normalizes it to a prefix.
#[test]
fn accepts_dotted_netmask_lan() {
    assert_eq!(
        get_variant_lan(common::constant::NETMASK_LAN_VARIANT),
        "192.0.2.0/24"
    );
}

/// Accepts a dotted hostmask lan network and normalizes it to a prefix.
#[test]
fn accepts_dotted_hostmask_lan() {
    assert_eq!(
        get_variant_lan(common::constant::HOSTMASK_LAN_VARIANT),
        "192.0.2.0/24"
    );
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
    let workload_path = config_directory
        .join(WORKLOADS_DIRECTORY)
        .join(common::constant::BAD_WORKLOAD_FILE);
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

/// Reports a duplicate key that is not the mapping's first key using `serde_yaml`.
#[test]
fn rejects_duplicate_key_not_first_key() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::DUPLICATE_ZONE_KEY_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("duplicate zone key is rejected");
    let instance_path = config_directory.join(otti_infra::constant::INSTANCE_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: duplicate key \"zone\" at line 2 column 1",
            instance_path.display()
        )
    );
}

/// Rejects an array workload reason with Python's multi-type message.
#[test]
fn rejects_array_workload_reason() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::INVALID_REASON_ARRAY_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("array reason is rejected");
    let workload_path = config_directory
        .join(WORKLOADS_DIRECTORY)
        .join(common::constant::WORKER_AGENT_FILE);
    assert_eq!(
        error.0,
        format!(
            "{path}: $.reason: [1, 2] is not of type 'string'\n{path}: $.reason: [1, 2] is not of type 'string', 'null'",
            path = workload_path.display()
        )
    );
}

/// Rejects an object workload reason with Python repr spacing.
#[test]
fn rejects_object_workload_reason() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::INVALID_REASON_OBJECT_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("object reason is rejected");
    let workload_path = config_directory
        .join(WORKLOADS_DIRECTORY)
        .join(common::constant::WORKER_AGENT_FILE);
    assert_eq!(
        error.0,
        format!(
            "{path}: $.reason: {{'a': 1}} is not of type 'string'\n{path}: $.reason: {{'a': 1}} is not of type 'string', 'null'",
            path = workload_path.display()
        )
    );
}

/// Reports invalid UTF-8 with Python's `UnicodeDecodeError` diagnostic.
#[test]
fn rejects_invalid_utf8_hosts_file() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::INVALID_UTF8_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("invalid UTF-8 is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: 'utf-8' codec can't decode byte 0xff in position 10: invalid start byte",
            hosts_path.display()
        )
    );
}

/// Rejects a quoted-`true` workload reason without rewriting its repr.
#[test]
fn rejects_quoted_true_workload_reason() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::INVALID_REASON_QUOTED_TRUE_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("quoted true reason is rejected");
    let workload_path = config_directory
        .join(WORKLOADS_DIRECTORY)
        .join(common::constant::WORKER_AGENT_FILE);
    assert_eq!(
        error.0,
        format!(
            "{path}: $.reason: ['a true b'] is not of type 'string'\n{path}: $.reason: ['a true b'] is not of type 'string', 'null'",
            path = workload_path.display()
        )
    );
}

/// Reports a duplicate host `id` key after a sequence marker using `serde_yaml`.
#[test]
fn rejects_duplicate_host_id_key() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::DUPLICATE_HOST_ID_KEY_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("duplicate host id key is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: hosts[0]: duplicate key \"id\" at line 4 column 5",
            hosts_path.display()
        )
    );
}

/// Reports an input ending inside a UTF-8 sequence like Python.
#[test]
fn rejects_incomplete_utf8_hosts_file() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::INVALID_UTF8_INCOMPLETE_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("incomplete UTF-8 is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: 'utf-8' codec can't decode byte 0xc2 in position 10: unexpected end of data",
            hosts_path.display()
        )
    );
}

/// Reports a broken UTF-8 sequence with Python's plural byte range.
#[test]
fn rejects_broken_utf8_sequence() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::INVALID_UTF8_CONTINUATION_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("broken UTF-8 sequence is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: 'utf-8' codec can't decode bytes in position 10-11: invalid continuation byte",
            hosts_path.display()
        )
    );
}

/// Reports a duplicate host `id` key after a wide sequence marker using `serde_yaml`.
#[test]
fn rejects_duplicate_host_id_key_spaced() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::DUPLICATE_HOST_ID_KEY_SPACED_VARIANT));
    let error = load_config(&config_directory)
        .err()
        .expect("spaced duplicate host id key is rejected");
    let hosts_path = config_directory.join(HOSTS_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: hosts[0]: duplicate key \"id\" at line 3 column 7",
            hosts_path.display()
        )
    );
}

/// Rejects a host whose parent references an unknown host.
#[test]
fn rejects_dangling_parent_host() {
    let (_directory, config_directory) =
        common::build_example_config_with_edit(HOSTS_FILE, |document| {
            let hosts = document
                .get_mut(keys::HOSTS_KEY)
                .and_then(Value::as_array_mut)
                .expect("hosts list");
            let worker = hosts
                .iter_mut()
                .find(|host| {
                    host.get(keys::ID_KEY).and_then(Value::as_str)
                        == Some(common::constant::WORKER_HOST_ID)
                })
                .expect("worker host exists");
            worker[keys::PARENT_KEY] =
                Value::String(common::constant::MISSING_PARENT_HOST_ID.to_string());
        });
    let error = load_config(&config_directory)
        .err()
        .expect("dangling parent host is rejected");
    assert_eq!(error.0, common::constant::DANGLING_PARENT_HOST_ERROR);
}

/// Rejects routes when the instance has no ingress_routing role.
#[test]
fn rejects_routes_without_ingress_routing_role() {
    let (_directory, config_directory) =
        common::build_example_config_with_edit(keys::INSTANCE_FILE, |document| {
            document
                .get_mut(keys::ROLES_KEY)
                .and_then(Value::as_object_mut)
                .expect("instance roles")
                .remove(keys::ROLE_INGRESS_ROUTING);
        });
    let error = load_config(&config_directory)
        .err()
        .expect("missing ingress routing role is rejected");
    assert_eq!(error.0, common::constant::MISSING_INGRESS_ROUTING_ERROR);
}

/// Rejects a route hostname outside the instance zone.
#[test]
fn rejects_route_hostname_outside_zone() {
    let (_directory, config_directory) =
        common::build_example_config_with_edit(keys::ROUTES_FILE, |document| {
            let routes = document
                .get_mut(keys::ROUTES_KEY)
                .and_then(Value::as_array_mut)
                .expect("route entries");
            let app = routes
                .iter_mut()
                .find(|route| {
                    route.get(keys::NAME_KEY).and_then(Value::as_str)
                        == Some(common::constant::APP_ROUTE_NAME)
                })
                .expect("app route exists");
            app[keys::HOSTNAME_KEY] =
                Value::String(common::constant::INVALID_ROUTE_HOSTNAME.to_string());
        });
    let error = load_config(&config_directory)
        .err()
        .expect("invalid route hostname is rejected");
    let routes_path = config_directory.join(keys::ROUTES_FILE);
    assert_eq!(
        error.0,
        format!(
            "{}: {}[0].hostname: route `{}`: hostname must be one label under zone `{}`",
            routes_path.display(),
            keys::ROUTES_JSON_PATH,
            common::constant::INVALID_ROUTE_HOSTNAME,
            common::constant::EXAMPLE_ZONE
        )
    );
}

/// Keeps the workload block of a route in the normalized routes document.
#[test]
fn normalizes_workload_route() {
    let (_directory, config_directory) =
        common::build_example_config_with_route_entry(common::constant::WORKLOAD_ROUTE_ENTRY_NAME);
    let config = load_config(&config_directory).expect("workload route config loads");
    let routes = config.routes.as_ref().expect("routes configured");
    let route_entries = routes
        .get(keys::ROUTES_KEY)
        .and_then(Value::as_array)
        .expect("route entries configured");
    let expected = common::read_route_entry(common::constant::WORKLOAD_ROUTE_ENTRY_NAME);
    let expected_name = expected
        .get(keys::NAME_KEY)
        .and_then(Value::as_str)
        .expect("workload route entry name");
    let route = route_entries
        .iter()
        .find(|entry| entry.get(keys::NAME_KEY).and_then(Value::as_str) == Some(expected_name))
        .expect("workload route normalized");
    assert_eq!(
        route.get(keys::WORKLOAD_KEY),
        expected.get(keys::WORKLOAD_KEY)
    );
}

/// Keeps the example protected route fields in the normalized routes document.
#[test]
fn normalizes_example_protected_routes() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    let routes = config.routes.as_ref().expect("routes configured");
    let protected_routes = routes
        .get(keys::PROTECTED_ROUTES_KEY)
        .and_then(Value::as_array)
        .expect("protected routes configured");
    assert_eq!(protected_routes.len(), 1);
    let entry = protected_routes[0]
        .as_object()
        .expect("protected route normalized");
    assert_eq!(
        entry.get(keys::ROUTE_KEY).and_then(Value::as_str),
        Some(common::constant::DEMO_PROJECT)
    );
    assert_eq!(
        entry.get(keys::HOSTNAME_KEY).and_then(Value::as_str),
        Some(common::constant::DEMO_PROJECT)
    );
    assert_eq!(
        entry.get(keys::VIA_KEY).and_then(Value::as_str),
        Some(keys::VIA_TRAEFIK)
    );
    assert_eq!(
        entry.get(keys::ACCESS_KEY).and_then(Value::as_str),
        Some(keys::ACCESS_BROWSER_MFA)
    );
    assert_eq!(
        entry
            .get(keys::ALLOW_MFA_BYPASS_KEY)
            .and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(entry.get(keys::TARGET_KEY), Some(&Value::Null));
}
