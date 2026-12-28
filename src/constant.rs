//! Every fixed key, name and format of one instance config, defined once.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// Error line prefix printed by the CLI, matching the Python engine.
pub const ERROR_PREFIX: &str = "ERROR:";
/// Binary and `--help` program name of the engine CLI.
pub const BINARY_NAME: &str = "otti-infra";
/// Subcommand validating one instance config directory.
pub const VALIDATE_COMMAND: &str = "validate";
/// Subcommand printing resolved deployment targets as JSON.
pub const LIST_TARGETS_COMMAND: &str = "list-targets";
/// CLI flag naming the instance config directory.
pub const CONFIG_FLAG: &str = "config";
/// CLI flag naming one workload project to deploy.
pub const PROJECT_FLAG: &str = "project";
/// CLI flag naming a host id or alias limiting the targets.
pub const HOST_FLAG: &str = "host";
/// CLI flag naming the ingress group to deploy.
pub const INGRESS_FLAG: &str = "ingress";
/// CLI flag selecting every pipeline workload.
pub const ALL_WORKLOADS_FLAG: &str = "all-workloads";
/// CLI flag excluding workload projects from the selection.
pub const EXCLUDE_PROJECT_FLAG: &str = "exclude-project";
/// CLI flag limiting the selection to one scope.
pub const SCOPE_FLAG: &str = "scope";
/// CLI flag allowing an explicitly named `manual` workload.
pub const INCLUDE_MANUAL_FLAG: &str = "include-manual";
/// CLI flag mapping one changed repository path to targets.
pub const CHANGED_FILE_FLAG: &str = "changed-file";
/// CLI flag reading changed repository paths from stdin.
pub const CHANGED_FILES_FROM_STDIN_FLAG: &str = "changed-files-from-stdin";
/// Placeholder for a workload project flag value.
pub const NAME_VALUE_NAME: &str = "NAME";
/// Placeholder for a host flag value.
pub const HOST_VALUE_NAME: &str = "HOST";
/// Placeholder for an ingress group flag value.
pub const GROUP_VALUE_NAME: &str = "GROUP";
/// Placeholder for a changed-file flag value.
pub const PATH_VALUE_NAME: &str = "PATH";
/// Line boundaries the Python engine splits changed-path stdin on.
pub const CHANGED_PATH_LINE_BREAKS: [char; 10] = [
    '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
];
/// Separator joining remote directory segments.
pub const PATH_SEPARATOR: &str = "/";
/// Config format version every instance document must declare.
pub const FORMAT_KEY: &str = "format";
/// Key of the `zone` value in `instance.yaml`.
pub const ZONE_KEY: &str = "zone";
/// Key of the `owner` value in `instance.yaml`.
pub const OWNER_KEY: &str = "owner";
/// Key of the `public_domain` fallback set from `zone` when absent.
pub const PUBLIC_DOMAIN_KEY: &str = "public_domain";
/// Key of the network CIDRs in `instance.yaml`.
pub const NETWORKS_KEY: &str = "networks";
/// Key of the host role map in `instance.yaml`.
pub const ROLES_KEY: &str = "roles";
/// Key of the blueprint overlay directories in `instance.yaml`.
pub const BLUEPRINT_DIRECTORIES_KEY: &str = "blueprint_directories";
/// Instance role naming the host that runs `otti-server`.
pub const ROLE_OTTI_SERVER: &str = "otti_server";
/// Instance role naming the host that runs the ingress edge.
pub const ROLE_INGRESS_EDGE: &str = "ingress_edge";
/// Instance role naming the host that runs ingress routing.
pub const ROLE_INGRESS_ROUTING: &str = "ingress_routing";
/// Address keys a host may carry, in canonical order.
pub const ADDRESS_KEYS: [&str; 3] = [PUBLIC_KEY, LAN_KEY, MESH_KEY];
/// The `public` document key.
pub const PUBLIC_KEY: &str = "public";
/// Key of a host's `lan` address.
pub const LAN_KEY: &str = "lan";
/// Key of a host's `mesh` address.
pub const MESH_KEY: &str = "mesh";
/// Key of the `hosts` list in `hosts.yaml`.
pub const HOSTS_KEY: &str = "hosts";
/// Key of the `routes` list in `routes.yaml`.
pub const ROUTES_KEY: &str = "routes";
/// Key of the `probes` list in `probes.yaml`.
pub const PROBES_KEY: &str = "probes";
/// Directory under the config holding one workload document per project.
pub const WORKLOADS_DIRECTORY: &str = "workloads";
/// File name of the instance document.
pub const INSTANCE_FILE: &str = "instance.yaml";
/// File name of the hosts document.
pub const HOSTS_FILE: &str = "hosts.yaml";
/// File name of the routes document.
pub const ROUTES_FILE: &str = "routes.yaml";
/// File name of the probes document.
pub const PROBES_FILE: &str = "probes.yaml";
/// Schema name for `instance.yaml`.
pub const SCHEMA_INSTANCE: &str = "instance";
/// Schema name for `hosts.yaml`.
pub const SCHEMA_HOSTS: &str = "hosts";
/// Schema name for `routes.yaml`.
pub const SCHEMA_ROUTES: &str = "routes";
/// Schema name for `probes.yaml`.
pub const SCHEMA_PROBES: &str = "probes";
/// Schema name for one `workloads/<project>.yaml`.
pub const SCHEMA_WORKLOAD: &str = "workload";
/// Default scheme for route targets and probes without one.
pub const DEFAULT_TARGET_SCHEME: &str = "http";
/// Default path for probes without one.
pub const DEFAULT_PROBE_PATH: &str = "/";
/// Route access mode requiring the login portal.
pub const ACCESS_BROWSER_MFA: &str = "browser-mfa";
/// Route access mode for natively authenticated services.
pub const ACCESS_NATIVE: &str = "native";
/// Route `via` value for the public Traefik edge.
pub const VIA_TRAEFIK: &str = "traefik";
/// Route `via` value for the single management route.
pub const VIA_TRAEFIK_MANAGEMENT: &str = "traefik_management";
/// Probe module for plain HTTP 2xx checks.
pub const MODULE_HTTP_2XX: &str = "http_2xx";
/// Probe module for bare TCP connects.
pub const MODULE_TCP_CONNECT: &str = "tcp_connect";
/// Workload mode applied when a workload document omits `mode`.
pub const WORKLOAD_MODE_PIPELINE: &str = "pipeline";
/// Workload mode that can be listed but never applied.
pub const WORKLOAD_MODE_SCAFFOLD: &str = "scaffold";
/// Workload mode applied only on explicit request.
pub const WORKLOAD_MODE_MANUAL: &str = "manual";
/// Target kind of a workload deployment.
pub const TARGET_KIND_WORKLOAD: &str = "workload";
/// Target kind of an ingress component deployment.
pub const TARGET_KIND_INGRESS: &str = "ingress";
/// Remote bundle directory segment for workloads.
pub const WORKLOAD_REMOTE_KIND: &str = "workloads";
/// Remote bundle directory segment for ingress components.
pub const INGRESS_REMOTE_KIND: &str = "ingress";
/// Ingress component names, in deterministic order.
pub const INGRESS_COMPONENTS: [&str; 3] = ["traefik", "caddy", "authelia"];
/// Ingress group that runs on the routing host.
pub const INGRESS_GROUP_ROUTING: &str = "routing";
/// Ingress group that runs on the edge host.
pub const INGRESS_GROUP_EDGE: &str = "edge";
/// Workload project that renders the observability stack.
pub const OBSERVABILITY_PROJECT: &str = "observability";
/// Ingress selection covering every group.
pub const INGRESS_GROUP_ALL: &str = "all";
/// Scope limiting targets to workloads.
pub const SCOPE_WORKLOADS: &str = "workloads";
/// Scope limiting targets to ingress components.
pub const SCOPE_INGRESS: &str = "ingress";
/// Ingress group values accepted by the CLI `--ingress` flag.
pub const INGRESS_GROUP_VALUES: [&str; 3] =
    [INGRESS_GROUP_ROUTING, INGRESS_GROUP_EDGE, INGRESS_GROUP_ALL];
/// Scope values accepted by the CLI `--scope` flag.
pub const SCOPE_VALUES: [&str; 2] = [SCOPE_WORKLOADS, SCOPE_INGRESS];
/// Changed-path prefix of one workload document per project.
pub const CHANGED_WORKLOADS_PREFIX: &str = "config/workloads/";
/// Changed-path prefix of platform blueprint overlays.
pub const CHANGED_BLUEPRINTS_PREFIX: &str = "platform/blueprints/";
/// Changed path of the probes document.
pub const CHANGED_PROBES_PATH: &str = "config/probes.yaml";
/// Changed path of the routes document.
pub const CHANGED_ROUTES_PATH: &str = "config/routes.yaml";
/// Changed path of the hosts document.
pub const CHANGED_HOSTS_PATH: &str = "config/hosts.yaml";
/// Changed path of the instance document.
pub const CHANGED_INSTANCE_PATH: &str = "config/instance.yaml";
/// Changed path of the render engine directory itself.
pub const CHANGED_RENDER_DIRECTORY: &str = "platform/render";
/// Changed-path prefix under the render engine directory.
pub const CHANGED_RENDER_PREFIX: &str = "platform/render/";
/// Changed-path prefix of the Traefik ingress component.
pub const CHANGED_TRAEFIK_PREFIX: &str = "platform/ingress/traefik/";
/// Changed-path prefix of the Caddy ingress component.
pub const CHANGED_CADDY_PREFIX: &str = "platform/ingress/caddy/";
/// Changed-path prefix of the Authelia ingress component.
pub const CHANGED_AUTHELIA_PREFIX: &str = "platform/ingress/authelia/";
/// File suffix of workload documents in changed paths.
pub const YAML_SUFFIX: &str = ".yaml";
/// Ingress groups with the instance role naming each group's host.
pub const INGRESS_GROUP_ROLES: [(&str, &str); 2] = [
    (INGRESS_GROUP_ROUTING, ROLE_INGRESS_ROUTING),
    (INGRESS_GROUP_EDGE, ROLE_INGRESS_EDGE),
];
/// Windows path separator normalized out of changed paths.
pub const WINDOWS_PATH_SEPARATOR: char = '\\';
/// Prefix of a path relative to the current directory.
pub const CURRENT_DIRECTORY_PREFIX: &str = "./";
/// Placeholder replaced with a name in one-message templates.
pub const MESSAGE_PLACEHOLDER: &str = "{}";
/// Message rejecting an unknown host reference.
pub const UNKNOWN_HOST_MESSAGE: &str = "unknown host `{}`";
/// Message rejecting an unknown workload project.
pub const UNKNOWN_WORKLOAD_MESSAGE: &str = "unknown workload `{}`";
/// Message rejecting an unknown ingress group.
pub const UNKNOWN_INGRESS_GROUP_MESSAGE: &str = "unknown ingress group `{}`";
/// Message rejecting an unknown target scope.
pub const UNKNOWN_SCOPE_MESSAGE: &str = "unknown scope `{}`";
/// Message rejecting application of a scaffold workload.
pub const SCAFFOLD_WORKLOAD_MESSAGE: &str = "workload `{}` has mode scaffold and cannot be applied";
/// Message rejecting application of a manual workload without the flag.
pub const MANUAL_WORKLOAD_MESSAGE: &str =
    "workload `{}` has mode manual; pass --include-manual to deploy it";
/// Message rejecting an ingress selection without configured ingress.
pub const INGRESS_NOT_CONFIGURED_MESSAGE: &str =
    "ingress is not configured (add config/routes.yaml and ingress roles to deploy ingress)";
/// Message rejecting a selection that names no targets.
pub const NO_TARGETS_SELECTED_MESSAGE: &str =
    "no targets selected; pass --project, --all-workloads, --ingress, --host or --changed-file";

/// Project that runs `otti-server`.
pub const OTTI_SERVER_PROJECT: &str = "otti-server";
/// The `host` document key.
pub const HOST_KEY: &str = "host";
/// The `compose` document key.
pub const COMPOSE_KEY: &str = "compose";
/// The `project` document key.
pub const PROJECT_KEY: &str = "project";
/// The `workload` document key.
pub const WORKLOAD_KEY: &str = "workload";
/// The `id` document key.
pub const ID_KEY: &str = "id";
/// The `alias` document key.
pub const ALIAS_KEY: &str = "alias";
/// The `kind` target JSON key.
pub const KIND_KEY: &str = "kind";
/// The `name` target JSON key.
pub const NAME_KEY: &str = "name";
/// The `group` target JSON key.
pub const GROUP_KEY: &str = "group";
/// The `host_alias` target JSON key.
pub const HOST_ALIAS_KEY: &str = "host_alias";
/// The `mode` target JSON key.
pub const MODE_KEY: &str = "mode";
/// The `remote_directory` target JSON key.
pub const REMOTE_DIRECTORY_KEY: &str = "remote_directory";
/// Number of bits in an IPv4 address, and its longest prefix length.
pub const IPV4_BITS: u32 = 32;
/// Schema `type` keyword name, overridden for strict integer checks.
pub const TYPE_KEYWORD: &str = "type";
/// Schema type name of an array instance.
pub const TYPE_ARRAY: &str = "array";
/// Schema type name of a boolean instance.
pub const TYPE_BOOLEAN: &str = "boolean";
/// Schema type name of an integer instance.
pub const TYPE_INTEGER: &str = "integer";
/// Schema type name of a null instance.
pub const TYPE_NULL: &str = "null";
/// Schema type name of a number instance.
pub const TYPE_NUMBER: &str = "number";
/// Schema type name of an object instance.
pub const TYPE_OBJECT: &str = "object";
/// Schema type name of a string instance.
pub const TYPE_STRING: &str = "string";
/// JSON scalar tokens and their Python reprs in schema messages.
pub const JSON_SCALAR_TOKENS: [(&str, &str); 3] =
    [("true", "True"), ("false", "False"), ("null", "None")];
/// Example digest suffix shown in image digest errors.
pub const SHA256_DIGEST_EXAMPLE: &str = "@sha256:<64 hex digits>";
/// JSON path prefix of host documents in error messages.
pub const HOSTS_JSON_PATH: &str = "$.hosts";
/// JSON path suffix of a host's SSH alias in error messages.
pub const HOST_SSH_ALIAS_SUFFIX: &str = ".ssh.alias";
/// JSON path prefix of protected route documents in error messages.
pub const PROTECTED_ROUTES_JSON_PATH: &str = "$.protected_routes";
/// JSON path prefix of OIDC client documents in error messages.
pub const OIDC_CLIENTS_JSON_PATH: &str = "$.oidc_clients";
/// JSON path prefix of route documents in error messages.
pub const ROUTES_JSON_PATH: &str = "$.routes";
/// JSON path prefix of probe documents in error messages.
pub const PROBES_JSON_PATH: &str = "$.probes";
/// JSON path prefix of the instance networks in error messages.
pub const NETWORKS_JSON_PATH: &str = "$.networks";
/// JSON path suffix of a host's native services in error messages.
pub const HOST_OTTI_NATIVE_SERVICES_PATH: &str = ".otti.native_services";
/// JSON path suffix of a host's alias in error messages.
pub const HOST_ALIAS_PATH_SUFFIX: &str = ".alias";
/// JSON path of a workload image field in error messages.
pub const IMAGE_JSON_PATH: &str = "$.image";
/// JSON path of the image env entry in error messages.
pub const ENV_IMAGE_JSON_PATH: &str = "$.env.IMAGE";
/// JSON path of the blueprint directories field in error messages.
pub const BLUEPRINT_DIRECTORIES_JSON_PATH: &str = "$.blueprint_directories";
/// Codec label of a UTF-8 decoding error, as in Python.
pub const UTF8_CODEC_LABEL: &str = "'utf-8' codec can't decode";
/// Decode reason for a byte that cannot start a character.
pub const INVALID_START_BYTE_REASON: &str = "invalid start byte";
/// Decode reason for a byte that cannot continue a character.
pub const INVALID_CONTINUATION_BYTE_REASON: &str = "invalid continuation byte";
/// Decode reason for input ending inside a character.
pub const UNEXPECTED_END_OF_DATA_REASON: &str = "unexpected end of data";

/// Error context label for the hosts document.
pub const HOSTS_DOCUMENT_LABEL: &str = "hosts document";
/// Error context label for the routes document.
pub const ROUTES_DOCUMENT_LABEL: &str = "routes document";
/// Error context label for the instance document.
pub const INSTANCE_DOCUMENT_LABEL: &str = "instance document";
/// Error context label for the probes document.
pub const PROBES_DOCUMENT_LABEL: &str = "probes document";
/// Error context label for the instance networks document.
pub const INSTANCE_NETWORKS_LABEL: &str = "instance networks";
/// Context word of a duplicate-key mapping in YAML diagnostics.
pub const YAML_MAPPING_CONTEXT: &str = "mapping";
/// YAML block sequence entry marker preceding a mapping key.
pub const SEQUENCE_ENTRY_MARKER: &str = "- ";
/// Source name shown in YAML diagnostic locations.
pub const YAML_SOURCE_NAME: &str = "<unicode string>";
/// Indent of a line in a YAML diagnostic snippet.
pub const YAML_SNIPPET_INDENT: &str = "    ";
/// Prefix of a YAML diagnostic location line.
pub const YAML_MARK_PREFIX: &str = "  in ";
/// Text introducing a duplicate key in YAML diagnostics.
pub const DUPLICATE_KEY_TEXT: &str = "duplicate key";
/// Separator introducing the line in a Rust YAML error location.
pub const YAML_LOCATION_SEPARATOR: &str = " at line ";
/// Separator introducing the column in a Rust YAML error location.
pub const YAML_COLUMN_SEPARATOR: &str = " column ";
/// Ellipsis marking a truncated YAML diagnostic snippet.
pub const YAML_SNIPPET_ELLIPSIS: &str = " ... ";
/// Maximum snippet width in YAML diagnostics, as in PyYAML.
pub const YAML_SNIPPET_MAX_LENGTH: usize = 75;
/// JSON pointer escape for a slash in a mapping key.
pub const JSON_POINTER_SLASH_ESCAPE: &str = "~1";
/// JSON pointer escape for a tilde in a mapping key.
pub const JSON_POINTER_TILDE_ESCAPE: &str = "~0";

/// The `access` document key.
pub const ACCESS_KEY: &str = "access";
/// The `access_scope` document key.
pub const ACCESS_SCOPE_KEY: &str = "access_scope";
/// The `addresses` document key.
pub const ADDRESSES_KEY: &str = "addresses";
/// The `address` document key.
pub const ADDRESS_KEY: &str = "address";
/// The `allow_groups` document key.
pub const ALLOW_GROUPS_KEY: &str = "allow_groups";
/// The `allow_mfa_bypass` document key.
pub const ALLOW_MFA_BYPASS_KEY: &str = "allow_mfa_bypass";
/// The `build_on` document key.
pub const BUILD_ON_KEY: &str = "build_on";
/// The `collectors` document key.
pub const COLLECTORS_KEY: &str = "collectors";
/// The `deploy` document key.
pub const DEPLOY_KEY: &str = "deploy";
/// The `designation` document key.
pub const DESIGNATION_KEY: &str = "designation";
/// The `env` document key.
pub const ENV_KEY: &str = "env";
/// The `forge` document key.
pub const FORGE_KEY: &str = "forge";
/// The `grafana` document key.
pub const GRAFANA_KEY: &str = "grafana";
/// The `hostname` document key.
pub const HOSTNAME_KEY: &str = "hostname";
/// The `identity_file` document key.
pub const IDENTITY_FILE_KEY: &str = "identity_file";
/// The `internal_target` document key.
pub const INTERNAL_TARGET_KEY: &str = "internal_target";
/// The `inventory` document key.
pub const INVENTORY_KEY: &str = "inventory";
/// The `labels` document key.
pub const LABELS_KEY: &str = "labels";
/// The `label` document key.
pub const LABEL_KEY: &str = "label";
/// The `mac_address` document key.
pub const MAC_ADDRESS_KEY: &str = "mac_address";
/// The `metadata` document key.
pub const METADATA_KEY: &str = "metadata";
/// The `metrics` document key.
pub const METRICS_KEY: &str = "metrics";
/// The `mfa_bypass_paths` document key.
pub const MFA_BYPASS_PATHS_KEY: &str = "mfa_bypass_paths";
/// The `module` document key.
pub const MODULE_KEY: &str = "module";
/// The `monitoring` document key.
pub const MONITORING_KEY: &str = "monitoring";
/// The `native_reason` document key.
pub const NATIVE_REASON_KEY: &str = "native_reason";
/// The `native_services` document key.
pub const NATIVE_SERVICES_KEY: &str = "native_services";
/// The `node_exporter_job_host` document key.
pub const NODE_EXPORTER_JOB_HOST_KEY: &str = "node_exporter_job_host";
/// The `note` document key.
pub const NOTE_KEY: &str = "note";
/// The `oidc_clients` document key.
pub const OIDC_CLIENTS_KEY: &str = "oidc_clients";
/// The `otti` document key.
pub const OTTI_KEY: &str = "otti";
/// The `parent` document key.
pub const PARENT_KEY: &str = "parent";
/// The `path` document key.
pub const PATH_KEY: &str = "path";
/// The `portal` document key.
pub const PORTAL_KEY: &str = "portal";
/// The `port` document key.
pub const PORT_KEY: &str = "port";
/// The `probe_module` document key.
pub const PROBE_MODULE_KEY: &str = "probe_module";
/// The `probe_path` document key.
pub const PROBE_PATH_KEY: &str = "probe_path";
/// The `probe_service` document key.
pub const PROBE_SERVICE_KEY: &str = "probe_service";
/// The `protected_routes` document key.
pub const PROTECTED_ROUTES_KEY: &str = "protected_routes";
/// The `reason` document key.
pub const REASON_KEY: &str = "reason";
/// The `registry` document key.
pub const REGISTRY_KEY: &str = "registry";
/// The `reserved_hostnames` document key.
pub const RESERVED_HOSTNAMES_KEY: &str = "reserved_hostnames";
/// The `route` document key.
pub const ROUTE_KEY: &str = "route";
/// The `scheme` document key.
pub const SCHEME_KEY: &str = "scheme";
/// The `scrape` document key.
pub const SCRAPE_KEY: &str = "scrape";
/// The `server` document key.
pub const SERVER_KEY: &str = "server";
/// The `service` document key.
pub const SERVICE_KEY: &str = "service";
/// The `ssh` document key.
pub const SSH_KEY: &str = "ssh";
/// The `target` document key.
pub const TARGET_KEY: &str = "target";
/// The `transport` document key.
pub const TRANSPORT_KEY: &str = "transport";
/// The `ttl_seconds` document key.
pub const TTL_SECONDS_KEY: &str = "ttl_seconds";
/// The `via` document key.
pub const VIA_KEY: &str = "via";
/// The `wildcard_cert` document key.
pub const WILDCARD_CERT_KEY: &str = "wildcard_cert";
/// The `workflow` document key.
pub const WORKFLOW_KEY: &str = "workflow";
/// The `IMAGE` environment variable name.
pub const IMAGE_ENVIRONMENT_KEY: &str = "IMAGE";
/// Host name treated as a local registry host.
pub const LOCALHOST: &str = "localhost";
/// Image tag that refers to a locally built image.
pub const LOCAL_IMAGE_TAG: &str = "local";
/// Unpinned image tag that validation rejects.
pub const LATEST_IMAGE_TAG: &str = "latest";
/// File extension of workload documents.
pub const YAML_EXTENSION: &str = "yaml";
/// Otti document kind of an inventory document.
pub const OTTI_INVENTORY_KIND: &str = "inventory";
/// Otti document kind of an agent host document.
pub const OTTI_AGENT_KIND: &str = "agent";
/// Default designation of an agent host document.
pub const DEFAULT_OTTI_DESIGNATION: &str = "host";
/// Default access scope of an agent host document.
pub const DEFAULT_OTTI_ACCESS_SCOPE: &str = "private";
/// The `lan_endpoint` document key.
pub const LAN_ENDPOINT_KEY: &str = "lan_endpoint";
/// The `lan_url` document key.
pub const LAN_URL_KEY: &str = "lan_url";
/// The `mesh_endpoint` document key.
pub const MESH_ENDPOINT_KEY: &str = "mesh_endpoint";
/// The `mesh_url` document key.
pub const MESH_URL_KEY: &str = "mesh_url";
/// JSON Schema document for `instance.yaml`, compiled into the binary.
pub const SCHEMA_INSTANCE_JSON: &str = include_str!("../schema/instance.schema.json");
/// JSON Schema document for `hosts.yaml`, compiled into the binary.
pub const SCHEMA_HOSTS_JSON: &str = include_str!("../schema/hosts.schema.json");
/// JSON Schema document for `routes.yaml`, compiled into the binary.
pub const SCHEMA_ROUTES_JSON: &str = include_str!("../schema/routes.schema.json");
/// JSON Schema document for `probes.yaml`, compiled into the binary.
pub const SCHEMA_PROBES_JSON: &str = include_str!("../schema/probes.schema.json");
/// JSON Schema document for one workload document, compiled into the binary.
pub const SCHEMA_WORKLOAD_JSON: &str = include_str!("../schema/workload.schema.json");
/// The image registry pattern from the Python engine.
pub const IMAGE_REGISTRY_PATTERN: &str = r"^[A-Za-z0-9.-]+(:[0-9]+)?$";
/// The image repository component pattern from the Python engine.
pub const IMAGE_REPOSITORY_COMPONENT_PATTERN: &str = r"^[a-z0-9]+([._-][a-z0-9]+)*$";
/// The image tag pattern from the Python engine.
pub const IMAGE_TAG_PATTERN: &str = r"^[A-Za-z0-9_][A-Za-z0-9._-]{0,127}$";
/// The image digest pattern from the Python engine.
pub const IMAGE_DIGEST_PATTERN: &str = r"^sha256:[0-9a-f]{64}$";
/// The workload file name pattern from the Python engine.
pub const PROJECT_NAME_PATTERN: &str = r"^[a-z0-9][a-z0-9._-]*$";
/// The hostname label pattern from the Python engine.
pub const HOSTNAME_LABEL_PATTERN: &str = r"^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$";
/// Traefik file names a route may not claim.
pub const RESERVED_TRAEFIK_FILE_NAMES: [&str; 2] = ["edge", "dashboard"];
/// Cache of compiled schema validators by schema name.
pub(crate) static SCHEMA_VALIDATORS: OnceLock<
    Mutex<BTreeMap<String, std::sync::Arc<jsonschema::Validator>>>,
> = OnceLock::new();
/// Cache of the compiled image registry pattern.
pub(crate) static IMAGE_REGISTRY_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Cache of the compiled image repository component pattern.
pub(crate) static IMAGE_REPOSITORY_COMPONENT_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Cache of the compiled image tag pattern.
pub(crate) static IMAGE_TAG_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Cache of the compiled image digest pattern.
pub(crate) static IMAGE_DIGEST_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Label for a workload's `build_on` host in error messages.
pub const BUILD_ON_HOST_LABEL: &str = "build_on host";
/// The `image` document key.
pub const IMAGE_KEY: &str = "image";
/// The `job` document key.
pub const JOB_KEY: &str = "job";
/// The `session_cookie` document key.
pub const SESSION_COOKIE_KEY: &str = "session_cookie";
/// The `traefik_label` document key.
pub const TRAEFIK_LABEL_KEY: &str = "traefik_label";
