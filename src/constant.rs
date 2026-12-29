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
pub const INGRESS_COMPONENTS: [&str; 3] = [
    VIA_TRAEFIK,
    INGRESS_CADDY_COMPONENT,
    INGRESS_AUTHELIA_COMPONENT,
];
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
/// Subcommand rendering one instance config into output artifacts.
pub const RENDER_COMMAND: &str = "render";
/// CLI flag naming the directory rendered artifacts are written into.
pub const OUT_FLAG: &str = "out";
/// Line ending every rendered artifact uses.
pub const LINE_ENDING: &str = "\n";
/// Text encoding every rendered artifact is written in.
pub const UTF8_ENCODING: &str = "utf-8";
/// Indent of rendered JSON documents.
pub const JSON_INDENT: usize = 2;
/// Separator joining `via` chain labels in one string.
pub const COMMA_SEPARATOR: &str = ", ";
/// Separator joining TSV fields.
pub const TSV_SEPARATOR: &str = "\t";
/// Separator joining `via` chain entries in TSV output.
pub const VIA_SEPARATOR: &str = ",";
/// Rendered outputs that are an empty YAML list.
pub const EMPTY_YAML_LIST: &str = "[]";
/// First line of every rendered artifact.
pub const RENDERED_COMMENT: &str = "# Rendered from config/; do not edit.";
/// Comment lines heading the rendered SSH config include.
pub const SSH_INCLUDE_COMMENT: [&str; 2] = [
    "# Use from ~/.ssh/config, above every Host block:",
    "#   Include <path-to-rendered-config>/ssh/config",
];
/// Prefix of one SSH `Host` directive line.
pub const HOST_DIRECTIVE_PREFIX: &str = "Host ";
/// Prefix of one SSH `HostName` directive line.
pub const HOSTNAME_DIRECTIVE_PREFIX: &str = "  HostName ";
/// Prefix of one SSH `User` directive line.
pub const USER_DIRECTIVE_PREFIX: &str = "  User ";
/// Prefix of one SSH `IdentityFile` directive line.
pub const IDENTITY_FILE_DIRECTIVE_PREFIX: &str = "  IdentityFile ";
/// The SSH `IdentitiesOnly yes` directive line.
pub const IDENTITIES_ONLY_DIRECTIVE: &str = "  IdentitiesOnly yes";
/// Python-style label format for one route alias part (`{alias}`, `{part}`).
pub const ROUTE_LABEL_ALIAS_FORMAT: &str = "io.otti.route.{alias}.{part}";
/// Prefix of the rendered note of a native-access route.
pub const ROUTE_NOTE_PREFIX: &str = "native access; ";
/// Node name of the Caddy ingress component.
pub const CADDY_NODE: &str = "caddy/caddy";
/// Node name of the Authelia ingress component.
pub const AUTHELIA_NODE: &str = "homelab-ingress-auth/authelia";
/// Node name of the Traefik ingress component.
pub const TRAEFIK_NODE: &str = "homelab-ingress-routing/traefik";
/// Python-style service node format (`{host}`, `{node}`).
pub const SERVICE_NODE_FORMAT: &str = "svc:{host}/{node}";
/// Line opening one probe entry in `targets.yml`.
pub const TARGETS_ENTRY_LINE: &str = "- targets:";
/// Prefix of one probe target item line.
pub const TARGET_ITEM_PREFIX: &str = "  - ";
/// Line opening the labels of one probe entry.
pub const LABELS_LINE: &str = "  labels:";
/// Python-style probe label line format (`{key}`, `{value}`).
pub const LABEL_LINE_FORMAT: &str = "    {key}: {value}";
/// Output path of the rendered SSH config.
pub const OUTPUT_SSH_CONFIG: &str = "ssh/config";
/// Output path of the deploy hosts JSON.
pub const OUTPUT_HOSTS_JSON: &str = "deploy/hosts.json";
/// Output path of the deploy sync hosts TSV.
pub const OUTPUT_SYNC_HOSTS_TSV: &str = "deploy/sync-hosts.tsv";
/// Output path of the routes JSON.
pub const OUTPUT_ROUTES_JSON: &str = "ingress/routes.json";
/// Output path of the ingress hosts TSV.
pub const OUTPUT_INGRESS_HOSTS_TSV: &str = "ingress/hosts.tsv";
/// Output path of the Prometheus targets YAML.
pub const OUTPUT_TARGETS_YML: &str = "prometheus/targets.yml";
/// Output directory of the per-host Otti agent documents.
pub const OUTPUT_OTTI_HOST_DIRECTORY: &str = "otti-agent/hosts";
/// Output path of the Otti inventory document.
pub const OUTPUT_OTTI_INVENTORY: &str = "otti-agent/inventory.yaml";
/// Output path of the rendered Caddyfile.
pub const OUTPUT_INGRESS_CADDYFILE: &str = "ingress/caddy/Caddyfile";
/// Output path of the fixed Traefik edge configuration.
pub const OUTPUT_TRAEFIK_EDGE: &str = "ingress/traefik/edge.yaml";
/// Output path of the fixed Traefik dashboard route.
pub const OUTPUT_TRAEFIK_DASHBOARD: &str = "ingress/traefik/dashboard.yaml";
/// Output path of the Traefik env file.
pub const OUTPUT_TRAEFIK_ENV: &str = "ingress/traefik/.env";
/// Output path of the Traefik Compose override.
pub const OUTPUT_TRAEFIK_COMPOSE_OVERRIDE: &str = "ingress/traefik/compose.override.yaml";
/// Output path of the Authelia configuration.
pub const OUTPUT_AUTHELIA_CONFIG: &str = "ingress/authelia/configuration.yml";
/// Output prefix of the per-route Traefik files.
pub const OUTPUT_TRAEFIK_ROUTE_PREFIX: &str = "ingress/traefik/";
/// Output prefix of the per-project ingress Compose overrides.
pub const OUTPUT_COMPOSE_OVERRIDE_PREFIX: &str = "ingress/compose/";
/// Output prefix of the per-workload rendered files.
pub const OUTPUT_WORKLOAD_PREFIX: &str = "workloads/";
/// Output prefix of the per-agent rendered files.
pub const OUTPUT_AGENT_PREFIX: &str = "agents/";
/// File name of one workload's rendered env file.
pub const OUTPUT_WORKLOAD_ENV_FILENAME: &str = ".env";
/// File name of one workload's rendered Compose override.
pub const OUTPUT_WORKLOAD_OVERRIDE_FILENAME: &str = "compose.override.yaml";
/// Output path of the rendered Prometheus configuration.
pub const OUTPUT_OBSERVABILITY_PROMETHEUS: &str =
    "workloads/observability/prometheus/prometheus.yml";
/// Output path of the edge public Alloy scrape config.
pub const OUTPUT_AGENT_PUBLIC_ALLOY: &str = "agents/observability-agent/hosts/public.alloy";
/// The Caddy HSTS header directive.
pub const HSTS_HEADER: &str = "header Strict-Transport-Security \"max-age=31536000\"";
/// The Caddy wildcard TLS certificate line.
pub const WILDCARD_TLS_LINE: &str =
    "tls /etc/caddy/homelab-wildcard/fullchain.pem /etc/caddy/homelab-wildcard/privkey.pem";
/// Name of the fixed Traefik management router.
pub const TRAEFIK_MANAGEMENT_ROUTER: &str = "admin-dashboard";
/// Placeholder replaced with the OIDC signing key in Authelia output.
pub const OIDC_JWK_PLACEHOLDER: &str = "OIDC_JWK_PLACEHOLDER";
/// Placeholder replaced with the SMTP password in Authelia output.
pub const SMTP_PASSWORD_PLACEHOLDER: &str = "SMTP_PASSWORD_PLACEHOLDER";
/// Claim names requested from every Authelia OIDC client.
pub const OIDC_CLAIM_NAMES: [&str; 4] = ["email", "name", "groups", "preferred_username"];
/// Scopes requested from every Authelia OIDC client.
pub const OIDC_SCOPES: [&str; 4] = ["openid", "profile", "email", "groups"];
/// The `lifespans` key of the Authelia OIDC provider document.
pub const OIDC_LIFESPANS_KEY: &str = "lifespans";
/// The `access_token` lifespan key of the OIDC provider document.
pub const OIDC_LIFESPAN_ACCESS_TOKEN_KEY: &str = "access_token";
/// The `authorize_code` lifespan key of the OIDC provider document.
pub const OIDC_LIFESPAN_AUTHORIZE_CODE_KEY: &str = "authorize_code";
/// The `id_token` lifespan key of the OIDC provider document.
pub const OIDC_LIFESPAN_ID_TOKEN_KEY: &str = "id_token";
/// The `refresh_token` lifespan key of the OIDC provider document.
pub const OIDC_LIFESPAN_REFRESH_TOKEN_KEY: &str = "refresh_token";
/// Lifespan of access and ID tokens in the OIDC provider document.
pub const OIDC_TOKEN_LIFESPAN: &str = "1h";
/// Lifespan of authorization codes in the OIDC provider document.
pub const OIDC_AUTHORIZE_CODE_LIFESPAN: &str = "1m";
/// Lifespan of refresh tokens in the OIDC provider document.
pub const OIDC_REFRESH_TOKEN_LIFESPAN: &str = "90m";
/// The `enable_client_debug_messages` key of the OIDC provider document.
pub const OIDC_DEBUG_MESSAGES_KEY: &str = "enable_client_debug_messages";
/// The `enforce_pkce` key of the OIDC provider document.
pub const OIDC_ENFORCE_PKCE_KEY: &str = "enforce_pkce";
/// PKCE enforcement mode of the OIDC provider document.
pub const OIDC_ENFORCE_PKCE_MODE: &str = "public_clients_only";
/// The `jwks` key of the OIDC provider document.
pub const OIDC_JWKS_KEY: &str = "jwks";
/// The `key_id` field key of one OIDC JWKS entry.
pub const OIDC_JWK_KEY_ID_FIELD_KEY: &str = "key_id";
/// Key ID of the OIDC JWKS entry.
pub const OIDC_JWK_KEY_ID: &str = "homelab";
/// The `algorithm` field key of one OIDC JWKS entry.
pub const OIDC_JWK_ALGORITHM_FIELD_KEY: &str = "algorithm";
/// Signing algorithm of the OIDC JWKS entry.
pub const OIDC_JWK_ALGORITHM: &str = "RS256";
/// The `use` field key of one OIDC JWKS entry.
pub const OIDC_JWK_USE_FIELD_KEY: &str = "use";
/// Intended use of the OIDC JWKS entry.
pub const OIDC_JWK_USE: &str = "sig";
/// The `key` field key of one OIDC JWKS entry.
pub const OIDC_JWK_MATERIAL_FIELD_KEY: &str = "key";
/// The `alloy` key of one host's monitoring document.
pub const MONITORING_ALLOY_KEY: &str = "alloy";
/// Monitoring alloy mode that runs the Docker collector.
pub const ALLOY_DOCKER: &str = "docker";
/// Label carrying the Otti server's mesh URL in Compose overrides.
pub const OTTI_SERVER_MESH_URL_LABEL: &str = "io.otti.metadata.mesh_url";
/// The `git_base` key of the instance forge document.
pub const GIT_BASE_KEY: &str = "git_base";
/// File name of one blueprint's service manifest.
pub const SERVICE_MANIFEST_FILENAME: &str = "service.yaml";
/// Compose file names probed in one blueprint directory, in order.
pub const BLUEPRINT_COMPOSE_FILENAMES: [&str; 2] = ["compose.yaml", "docker-compose.yml"];
/// Placeholder replaced with the escaped zone in the public Alloy template.
pub const ZONE_REGEX_PLACEHOLDER: &str = "__ZONE_REGEX__";
/// Dependency note for Loki's Alloy log source.
pub const ALLOY_LOKI_NOTE: &str = "logs from the alloy agent on every host";
/// Dependency note for Prometheus's Alloy metrics source.
pub const ALLOY_PROMETHEUS_NOTE: &str = "metrics from the alloy agent on every host";
/// Route note of a browser-MFA route without an explicit note.
pub const ROUTE_NOTE_BROWSER_MFA: &str = "browser-mfa route";
/// Template of the portal hostname env value (`{zone}`).
pub const PORTAL_HOST_FORMAT: &str = "login.{zone}";
/// Template of the Prometheus URL env value (`{ip}`).
pub const PROMETHEUS_URL_FORMAT: &str = "http://{ip}:9090";
/// Template of the Loki URL env value (`{ip}`).
pub const LOKI_URL_FORMAT: &str = "http://{ip}:3100";
/// Template of the Gitea root URL env value (`{host}`).
pub const GITEA_ROOT_URL_FORMAT: &str = "https://{host}/";
/// Template of the Grafana URL env values (`{host}`).
pub const GRAFANA_URL_FORMAT: &str = "https://{host}";
/// Template joining a registry host to an unqualified image (`{registry}`, `{image}`).
pub const REGISTRY_IMAGE_FORMAT: &str = "{registry}/{image}";
/// Template of the Otti server mesh URL label (`{mesh_ip}`, `{port}`).
pub const OTTI_SERVER_MESH_URL_FORMAT: &str = "http://{mesh_ip}:{port}/";
/// Template of the Otti server mesh port mapping (`{mesh_ip}`, `{port}`).
pub const OTTI_SERVER_PORT_MAPPING_FORMAT: &str = "{mesh_ip}:{port}:{port}";
/// Template of one workload output path (`{prefix}`, `{project}`, `{filename}`).
pub const WORKLOAD_OUTPUT_PATH_FORMAT: &str = "{prefix}{project}/{filename}";
/// Template of one workload env template-reference context (`{project}`, `{key}`, `{reference}`).
pub const TEMPLATE_REFERENCE_CONTEXT_FORMAT: &str =
    "workload `{project}` env `{key}` reference `{{reference}}`";
/// Message rejecting a host without a required address.
pub const REQUIRE_ADDRESS_MESSAGE: &str = "{purpose}: host `{host}` has no {address} address";
/// Message rejecting an instance without a zone.
pub const REQUIRE_ZONE_MESSAGE: &str = "{purpose}: instance.yaml has no {zone_key}";
/// Message rejecting an instance without a role host.
pub const REQUIRE_ROLE_MESSAGE: &str = "{purpose}: instance.yaml has no role `{role_key}`";
/// Message rejecting a missing workload project.
pub const MISSING_WORKLOAD_MESSAGE: &str = "missing workload `{project}`";
/// Message rejecting a route lookup without configured routes.
pub const MISSING_ROUTE_NOT_CONFIGURED_MESSAGE: &str =
    "missing route `{key}` (routes.yaml is not configured)";
/// Message rejecting an unresolvable observability host.
pub const OBSERVABILITY_HOST_MESSAGE: &str =
    "cannot resolve observability host: no observability workload or role";
/// Message rejecting an unknown workload env template reference.
pub const TEMPLATE_UNKNOWN_REFERENCE_MESSAGE: &str = "{context}: unknown reference";
/// Message rejecting a template reference to an unknown host.
pub const TEMPLATE_UNKNOWN_HOST_MESSAGE: &str = "{context}: unknown host `{host}`";
/// Message rejecting a template reference to an unknown workload.
pub const TEMPLATE_UNKNOWN_WORKLOAD_MESSAGE: &str = "{context}: unknown workload `{workload}`";
/// Message rejecting a template reference to an unknown role.
pub const TEMPLATE_UNKNOWN_ROLE_MESSAGE: &str = "{context}: unknown role `{role}`";
/// Message rejecting a missing forge git base URL.
pub const TEMPLATE_NO_FORGE_GIT_BASE_MESSAGE: &str =
    "{context}: instance.yaml has no forge.git_base";
/// Message rejecting a malformed workload env template.
pub const MALFORMED_TEMPLATE_MESSAGE: &str =
    "workload `{project}` env `{key}` has malformed template `{template}`";
/// Message wrapping a service manifest read failure.
pub const SERVICE_MANIFEST_READ_MESSAGE: &str = "{path}: cannot read service manifest: {error}";
/// Message rejecting a non-mapping service manifest.
pub const SERVICE_MANIFEST_MAPPING_MESSAGE: &str = "{path}: service manifest must be a mapping";
/// Message rejecting a non-mapping blueprint env section.
pub const BLUEPRINT_ENV_MAPPING_MESSAGE: &str =
    "{path}: env must be a mapping of KEY to template string";
/// Message rejecting an invalid blueprint env key.
pub const BLUEPRINT_ENV_KEY_MESSAGE: &str = "{path}: invalid env key `{key}`";
/// Message rejecting a non-string blueprint env value.
pub const BLUEPRINT_ENV_VALUE_MESSAGE: &str = "{path}: env `{key}` must be a string";
/// Message rejecting a workload without an image.
pub const WORKLOAD_NO_IMAGE_MESSAGE: &str =
    "cannot resolve image: workload has no image configured";
/// Message rejecting an unqualified image without a configured registry.
pub const IMAGE_NOT_REGISTRY_QUALIFIED_MESSAGE: &str =
    "workload image `{image}` is not registry-qualified and instance.yaml has no forge.registry";
/// Message rejecting an IMAGE reference from a workload without an image.
pub const IMAGE_REFERENCED_MESSAGE: &str =
    "workload `{project}` references IMAGE but declares no image";
/// Message rejecting a route without a label alias.
pub const ROUTE_NO_LABEL_ALIAS_MESSAGE: &str = "route `{hostname}` has no label alias";
/// Message rejecting a built-in env value whose workload is missing.
pub const MISSING_WORKLOAD_FOR_KEY_MESSAGE: &str = "{key}: missing workload `{project}`";
/// Message wrapping a blueprint file read failure.
pub const PATH_ERROR_MESSAGE: &str = "{path}: {error}";
/// Message wrapping a template-reference resolution failure with its context.
pub const TEMPLATE_ERROR_MESSAGE: &str = "{context}: {error}";
/// Template naming a workload scrape address purpose (`{project}`).
pub const SCRAPE_PURPOSE_FORMAT: &str = "{project} workload scrape";
/// Template of one workload scrape target (`{ip}`, `{port}`).
pub const SCRAPE_TARGET_FORMAT: &str = "{ip}:{port}";
/// Template of one node-exporter scrape target (`{ip}`).
pub const NODE_EXPORTER_TARGET_FORMAT: &str = "{ip}:9100";
/// Pattern of required env references in blueprint Compose files.
pub const REQUIRED_ENV_REFERENCE_PATTERN: &str = r"\$\{([A-Za-z_][A-Za-z0-9_]*):\?";
/// Cache of the compiled required-env-reference pattern.
pub(crate) static REQUIRED_ENV_REFERENCE_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Pattern of template references in workload env values.
pub const TEMPLATE_REFERENCE_PATTERN: &str = r"\{([^{}]+)\}";
/// Cache of the compiled template-reference pattern.
pub(crate) static TEMPLATE_REFERENCE_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Pattern of valid workload env keys.
pub const ENV_KEY_PATTERN: &str = r"^[A-Za-z_][A-Za-z0-9_]*$";
/// Cache of the compiled env-key pattern.
pub(crate) static ENV_KEY_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Template of the Caddy session-cookie filter line (`{indent}`, `{escaped}`).
pub const COOKIE_FILTER_FORMAT: &str =
    "{indent}request_header Cookie \"(^|;[ \\t]*){escaped}=[^;]*\" \"\"";
/// Template opening a Caddy reverse-proxy block (`{indent}`, `{upstream}`).
pub const CADDY_PROXY_OPEN_FORMAT: &str = "{indent}reverse_proxy {upstream} {";
/// Template of the Caddy stream-close-delay line (`{indent}`).
pub const CADDY_STREAM_CLOSE_DELAY_FORMAT: &str = "{indent}    stream_close_delay 5m";
/// Template closing one indented Caddy block (`{indent}`).
pub const CADDY_BLOCK_CLOSE_FORMAT: &str = "{indent}}";
/// Template opening one Caddy site block (`{hostname}`).
pub const CADDY_SITE_OPEN_FORMAT: &str = "{hostname} {";
/// Template of the Caddy MFA-bypass path matcher (`{paths}`).
pub const CADDY_MFA_BYPASS_FORMAT: &str = "    @mfa_bypass path {paths}";
/// Template opening a Caddy zone block (`{zone}`).
pub const CADDY_ZONE_OPEN_FORMAT: &str = "{zone} {";
/// Template of the Caddy zone access-log line (`{zone}`).
pub const CADDY_ZONE_LOG_FORMAT: &str = "        output file /var/log/caddy/{zone}.log";
/// Template opening the Caddy portal block (`{zone}`).
pub const CADDY_PORTAL_OPEN_FORMAT: &str = "login.{zone} {";
/// Template of the Traefik edge source-range entry (`{edge_ip}`).
pub const TRAEFIK_EDGE_SOURCE_RANGE_FORMAT: &str = "{edge_ip}/32";
/// Template of the Traefik dashboard router rule (`{host}`).
pub const TRAEFIK_DASHBOARD_RULE_FORMAT: &str = "Host(`{host}`) && (Path(`/dashboard`) || PathPrefix(`/dashboard/`) || PathPrefix(`/api/`)) && (Method(`GET`) || Method(`HEAD`))";
/// Template of the Traefik management route `via` chain (`{edge_host}`, `{caddy}`, `{authelia}`).
pub const TRAEFIK_VIA_FORMAT: &str = "svc:{edge_host}/{caddy},svc:{edge_host}/{authelia}";
/// Template of a Traefik host router rule (`{host}`).
pub const TRAEFIK_HOST_RULE_FORMAT: &str = "Host(`{host}`)";
/// Template of the Traefik env ingress bind line (`{routing_ip}`).
pub const INGRESS_BIND_IP_FORMAT: &str = "INGRESS_BIND_IP={routing_ip}";
/// Template of the Traefik env ingress edge line (`{edge_ip}`).
pub const INGRESS_EDGE_IP_FORMAT: &str = "INGRESS_EDGE_IP={edge_ip}";
/// Template of the Traefik env ingress edge host line (`{edge_host_id}`).
pub const INGRESS_EDGE_HOST_FORMAT: &str = "INGRESS_EDGE_HOST={edge_host_id}";
/// Template of the Traefik env management host line (`{host}`).
pub const TRAEFIK_HOST_ENV_FORMAT: &str = "TRAEFIK_HOST={host}";
/// Template of the Traefik env managed-label line (`{label}`).
pub const INGRESS_MANAGED_LABEL_FORMAT: &str = "INGRESS_MANAGED_LABEL={label}";
/// Template naming one client's group-scoped OIDC authorization policy (`{client_id}`).
pub const OIDC_POLICY_NAME_FORMAT: &str = "{client_id}-groups";
/// Message rejecting an OIDC client that names an unknown route.
pub const MISSING_ROUTE_MESSAGE: &str = "missing route `{}`";
/// Template of one OIDC client redirect URI (`{host}`, `{redirect_path}`).
pub const OIDC_REDIRECT_URI_FORMAT: &str = "https://{host}{redirect_path}";
/// Template of the Authelia portal URL (`{zone}`).
pub const AUTHELIA_URL_FORMAT: &str = "https://login.{zone}";
/// Template of the owner user subject criterion (`{owner}`).
pub const USER_SUBJECT_FORMAT: &str = "user:{owner}";
/// Template of the zone wildcard access-rule domain (`{zone}`).
pub const ZONE_WILDCARD_FORMAT: &str = "*.{zone}";
/// Template of a route's Traefik router rule label (`{router}`).
pub const TRAEFIK_ROUTER_RULE_LABEL_FORMAT: &str = "traefik.http.routers.{router}.rule";
/// Template of a route's Traefik router entrypoints label (`{router}`).
pub const TRAEFIK_ROUTER_ENTRYPOINTS_LABEL_FORMAT: &str =
    "traefik.http.routers.{router}.entrypoints";
/// Template of a service's Traefik port label (`{router}`).
pub const TRAEFIK_SERVICE_PORT_LABEL_FORMAT: &str =
    "traefik.http.services.{router}.loadbalancer.server.port";
/// Message rejecting a duplicate ingress output path.
pub const DUPLICATE_INGRESS_OUTPUT_MESSAGE: &str =
    "duplicate output path `{}` produced by ingress emitters";
/// Template of one fixed Traefik route output path (`{prefix}`, `{name}`).
pub const TRAEFIK_ROUTE_PATH_FORMAT: &str = "{prefix}{name}.yaml";
/// Template of one Compose override output path (`{prefix}`, `{project}`).
pub const COMPOSE_OVERRIDE_PATH_FORMAT: &str = "{prefix}{project}.json";
/// Note of the fixed Traefik management route.
pub const TRAEFIK_ROUTE_NOTE: &str = "browser-mfa route to the fixed Traefik management listener";
/// Python-style Alloy target format (`{host}`).
pub const ALLOY_TARGET_FORMAT: &str = "svc:{host}/observability-agent/alloy";
/// Python-style Alloy dependency label format (`{host}`, `{part}`).
pub const ALLOY_DEPENDENCY_KEY_FORMAT: &str = "io.otti.depends_on.alloy-{host}.{part}";
/// Repository-relative directory of the generic blueprint overlays.
pub const PLATFORM_BLUEPRINTS_PATH: &str = "platform/blueprints";
/// Repository-relative path of the observability public Alloy template.
pub const OBSERVABILITY_TEMPLATE_PATH: &str =
    "platform/agents/observability-agent/hosts/public.alloy.tmpl";
/// File name of the managed-files manifest in a live bundle directory.
pub const MANAGED_MANIFEST_FILENAME: &str = ".managed-files";
/// Prefix of staged upload files excluded from diffs.
pub const STAGE_PREFIX: &str = ".stage.";
/// Format version stamped into rendered Otti agent documents.
pub const FORMAT_VERSION: i64 = 1;
/// Port of the Otti server on the designated server host.
pub const OTTI_SERVER_PORT: i64 = 8787;
/// State directory stamped into rendered Otti agent documents.
pub const OTTI_STATE_DIR: &str = "/var/lib/otti-agent";
/// Port of the fixed Traefik traffic listener.
pub const TRAEFIK_LISTENER_PORT: i64 = 18080;
/// Port of the fixed Traefik management listener.
pub const TRAEFIK_MANAGEMENT_PORT: i64 = 18081;
/// The `checkout` field of one deploy hosts entry.
pub const CHECKOUT_FIELD_KEY: &str = "checkout";
/// The `upstream` field of one routes manifest entry.
pub const UPSTREAM_KEY: &str = "upstream";
/// Probe kind of a probe defined in `probes.yaml`.
pub const KIND_LOCAL: &str = "local";
/// Probe kind of a probe derived from a route.
pub const KIND_EXTERNAL: &str = "external";
/// Probe module asserting an authenticated browser-MFA page.
pub const MODULE_HTTP_MFA: &str = "http_mfa";
/// Label keys of one probe entry, in rendered order.
pub const PROBE_LABEL_KEYS: [&str; 4] = [KIND_KEY, MODULE_KEY, ROUTE_KEY, SERVICE_KEY];
/// The `devices` key of the Otti inventory document.
pub const DEVICES_KEY: &str = "devices";
/// The `type` key of one inventory transport document.
pub const TYPE_KEY: &str = "type";
/// The `destination` key of one inventory transport document.
pub const DESTINATION_KEY: &str = "destination";
/// Field keys kept, in order, from one inventory transport document.
pub const INVENTORY_TRANSPORT_FIELD_KEYS: [&str; 5] =
    [TYPE_KEY, TARGET_KEY, DESTINATION_KEY, ADDRESS_KEY, PORT_KEY];
/// The `user` key of one host deploy or SSH document.
pub const USER_KEY: &str = "user";
/// The `server_url` key of one Otti agent document.
pub const SERVER_URL_KEY: &str = "server_url";
/// The `state_dir` key of one Otti agent document.
pub const STATE_DIR_KEY: &str = "state_dir";
/// Plain YAML scalar pattern from the Python engine.
pub const PLAIN_YAML_SCALAR_PATTERN: &str = r"^[A-Za-z0-9._~:/@?&=%+-]+$";
/// Cache of the compiled plain YAML scalar pattern.
pub(crate) static PLAIN_YAML_SCALAR_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Column width PyYAML folds long YAML scalars at.
pub const YAML_WRAP_WIDTH: usize = 80;
/// Group assumed when a route or client names no allow groups.
pub const ADMIN_GROUP: &str = "admin";
/// Prefix of one Authelia group subject criterion.
pub const GROUP_SUBJECT_PREFIX: &str = "group:";
/// Authelia policy requiring two-factor authentication.
pub const POLICY_TWO_FACTOR: &str = "two_factor";
/// Authelia deny policy.
pub const POLICY_DENY: &str = "deny";
/// Key of the optional SMTP notifier settings in `instance.yaml`.
pub const NOTIFIER_SMTP_KEY: &str = "notifier_smtp";
/// The `username` key of the SMTP notifier settings.
pub const USERNAME_KEY: &str = "username";
/// The `sender` key of the SMTP notifier settings.
pub const SENDER_KEY: &str = "sender";
/// The `password` key of the rendered Authelia SMTP notifier.
pub const PASSWORD_KEY: &str = "password";
/// The `require_pkce` key of one OIDC client document.
pub const REQUIRE_PKCE_KEY: &str = "require_pkce";
/// The `secret_hash` key of one OIDC client document.
pub const SECRET_HASH_KEY: &str = "secret_hash";
/// The `redirect_path` key of one OIDC client document.
pub const REDIRECT_PATH_KEY: &str = "redirect_path";
/// Namespace selecting an instance role in workload env templates.
pub const TEMPLATE_ROLE_NAMESPACE: &str = "role";
/// Template reference naming the instance forge git base URL.
pub const FORGE_GIT_BASE_REFERENCE: &str = "forge.git_base";
/// Workload project running the Gitea forge.
pub const GITEA_PROJECT: &str = "gitea";
/// Route name of the Vaultwarden service.
pub const VAULTWARDEN_PROJECT: &str = "vaultwarden";
/// Built-in env key holding the workload host LAN address.
pub const ENV_HOST_LAN_IP: &str = "HOST_LAN_IP";
/// Built-in env key holding the workload host mesh address.
pub const ENV_HOST_MESH_IP: &str = "HOST_MESH_IP";
/// Built-in env key holding the instance zone.
pub const ENV_ZONE: &str = "ZONE";
/// Built-in env key holding the login portal hostname.
pub const ENV_PORTAL_HOST: &str = "PORTAL_HOST";
/// Built-in env key holding the ingress edge host id.
pub const ENV_INGRESS_EDGE_HOST: &str = "INGRESS_EDGE_HOST";
/// Built-in env key holding the ingress edge mesh address.
pub const ENV_INGRESS_EDGE_IP: &str = "INGRESS_EDGE_IP";
/// Built-in env key holding the Otti server host id.
pub const ENV_OTTI_SERVER_HOST: &str = "OTTI_SERVER_HOST";
/// Built-in env key holding the observability host id.
pub const ENV_OBSERVABILITY_HOST: &str = "OBSERVABILITY_HOST";
/// Built-in env key holding the Gitea workload host id.
pub const ENV_GITEA_HOST: &str = "GITEA_HOST";
/// Built-in env key holding the Prometheus base URL.
pub const ENV_PROMETHEUS_URL: &str = "PROMETHEUS_URL";
/// Built-in env key holding the Loki base URL.
pub const ENV_LOKI_URL: &str = "LOKI_URL";
/// Built-in env key holding the Gitea root URL.
pub const ENV_GITEA_ROOT_URL: &str = "GITEA_ROOT_URL";
/// Built-in env key holding the Gitea hostname.
pub const ENV_GITEA_DOMAIN: &str = "GITEA_DOMAIN";
/// Built-in env key holding the Vaultwarden hostname.
pub const ENV_VAULT_DOMAIN: &str = "VAULT_DOMAIN";
/// Built-in env key holding the Grafana base URL.
pub const ENV_GRAFANA_URL: &str = "GRAFANA_URL";
/// Built-in env key holding the Grafana root URL.
pub const ENV_GRAFANA_ROOT_URL: &str = "GRAFANA_ROOT_URL";
/// Built-in env key holding the Grafana hostname.
pub const ENV_GRAFANA_DOMAIN: &str = "GRAFANA_DOMAIN";
/// Top-level Compose override key holding service specs.
pub const SERVICES_KEY: &str = "services";
/// Service spec key holding published port mappings.
pub const PORTS_KEY: &str = "ports";
/// Prometheus scrape config key naming one job.
pub const JOB_NAME_KEY: &str = "job_name";
/// Prometheus scrape config key naming the metrics path.
pub const METRICS_PATH_KEY: &str = "metrics_path";
/// Prometheus config key naming the scrape interval.
pub const SCRAPE_INTERVAL_KEY: &str = "scrape_interval";
/// Prometheus scrape config key naming file target files.
pub const FILE_SD_CONFIGS_KEY: &str = "file_sd_configs";
/// Prometheus file config key listing target files.
pub const FILES_KEY: &str = "files";
/// Prometheus scrape config key naming static targets.
pub const STATIC_CONFIGS_KEY: &str = "static_configs";
/// Prometheus static config key listing scrape targets.
pub const TARGETS_KEY: &str = "targets";
/// Prometheus scrape config key naming relabel rules.
pub const RELABEL_CONFIGS_KEY: &str = "relabel_configs";
/// Prometheus relabel rule key naming source labels.
pub const SOURCE_LABELS_KEY: &str = "source_labels";
/// Prometheus relabel rule key naming the target label.
pub const TARGET_LABEL_KEY: &str = "target_label";
/// Prometheus relabel rule key naming the replacement.
pub const REPLACEMENT_KEY: &str = "replacement";
/// Prometheus document key holding global timing settings.
pub const GLOBAL_KEY: &str = "global";
/// Prometheus document key listing rule files.
pub const RULE_FILES_KEY: &str = "rule_files";
/// Prometheus document key listing scrape jobs.
pub const SCRAPE_CONFIGS_KEY: &str = "scrape_configs";
/// Prometheus global key naming the scrape timeout.
pub const SCRAPE_TIMEOUT_KEY: &str = "scrape_timeout";
/// Prometheus global key naming the evaluation interval.
pub const EVALUATION_INTERVAL_KEY: &str = "evaluation_interval";
/// Prometheus job name probing external targets.
pub const BLACKBOX_JOB_NAME: &str = "blackbox";
/// Prometheus job and service name of Prometheus itself.
pub const PROMETHEUS_JOB_NAME: &str = "prometheus";
/// Prometheus job and service name of Loki.
pub const LOKI_JOB_NAME: &str = "loki";
/// Prometheus job name of node-exporter targets.
pub const UNIX_JOB_NAME: &str = "integrations/unix";
/// Metrics path scraped by the blackbox exporter.
pub const PROBE_METRICS_PATH: &str = "/probe";
/// Default Prometheus scrape and evaluation interval.
pub const PROMETHEUS_SCRAPE_INTERVAL: &str = "30s";
/// Default Prometheus scrape timeout.
pub const PROMETHEUS_SCRAPE_TIMEOUT: &str = "10s";
/// Prometheus label carrying the probe target address.
pub const BLACKBOX_ADDRESS_LABEL: &str = "__address__";
/// Prometheus label carrying the blackbox target parameter.
pub const PARAM_TARGET_LABEL: &str = "__param_target";
/// Prometheus label carrying the blackbox module parameter.
pub const PARAM_MODULE_LABEL: &str = "__param_module";
/// Blackbox exporter address replacing probe targets.
pub const BLACKBOX_REPLACEMENT: &str = "blackbox:9115";
/// File holding blackbox probe targets.
pub const PROMETHEUS_TARGETS_FILE: &str = "/etc/prometheus/targets.yml";
/// File holding Prometheus alert rules.
pub const PROMETHEUS_RULES_FILE: &str = "/etc/prometheus/rules.yml";
/// Static target of Prometheus scraping itself.
pub const LOCALHOST_PROMETHEUS_TARGET: &str = "localhost:9090";
/// Static target of Prometheus scraping Loki.
pub const LOKI_PROMETHEUS_TARGET: &str = "loki:3100";
/// Static target of Prometheus scraping Grafana.
pub const GRAFANA_PROMETHEUS_TARGET: &str = "grafana:3000";
/// Template of one workload env line (`{key}`, `{value}`).
pub const WORKLOAD_ENV_LINE_FORMAT: &str = "{key}={value}";
/// Separator splitting template references and hostnames.
pub const DOT: &str = ".";
/// Escape sequence replacing one dot in the public Alloy zone regex.
pub const ESCAPED_DOT: &str = "\\\\.";
/// Python representation of a boolean true key.
pub const PYTHON_TRUE_VALUE: &str = "True";
/// Python representation of a boolean false key.
pub const PYTHON_FALSE_VALUE: &str = "False";
/// Python representation of a null key.
pub const PYTHON_NONE_VALUE: &str = "None";
/// Python representation of an infinite float key.
pub const PYTHON_INF_VALUE: &str = "inf";
/// Python representation of a NaN float key.
pub const PYTHON_NAN_VALUE: &str = "nan";
/// Separator between a Python dict repr key and value.
pub const COLON_SPACE: &str = ": ";
/// Suffix spelling a UTC zone in a Python datetime.
pub const UTC_TIMESTAMP_SUFFIX: &str = " +00:00";
/// Prefix joining a float mantissa to its Python exponent.
pub const PYTHON_EXPONENT_PREFIX: &str = "e+";
/// Quote character of a Python string representation.
pub const SINGLE_QUOTE: &str = "'";
/// Sign marking a negative manifest number.
pub const NEGATIVE_SIGN: &str = "-";
/// Sign marking a positive manifest number.
pub const POSITIVE_SIGN: &str = "+";
/// Opening bracket of a Python list representation.
pub const OPEN_BRACKET: &str = "[";
/// Closing bracket of a Python list representation.
pub const CLOSE_BRACKET: &str = "]";
/// Opening brace of a Python dict representation.
pub const OPEN_BRACE: &str = "{";
/// Closing brace of a Python dict representation.
pub const CLOSE_BRACE: &str = "}";
/// Prefix of a Python bytes representation.
pub const PYTHON_BYTES_PREFIX: &str = "b'";
/// Core-schema tag suffix resolving a scalar as boolean.
pub const YAML_TAG_BOOL_SUFFIX: &str = "bool";
/// Core-schema tag suffix resolving a scalar as integer.
pub const YAML_TAG_INT_SUFFIX: &str = "int";
/// Core-schema tag suffix resolving a scalar as float.
pub const YAML_TAG_FLOAT_SUFFIX: &str = "float";
/// Core-schema tag suffix resolving a scalar as string.
pub const YAML_TAG_STR_SUFFIX: &str = "str";
/// Core-schema tag suffix resolving a scalar as timestamp.
pub const YAML_TAG_TIMESTAMP_SUFFIX: &str = "timestamp";
/// Core-schema tag suffix resolving a scalar as bytes.
pub const YAML_TAG_BINARY_SUFFIX: &str = "binary";
/// Core-schema tag suffix of a sequence node.
pub const YAML_TAG_SEQ_SUFFIX: &str = "seq";
/// Core-schema tag suffix of a mapping node.
pub const YAML_TAG_MAP_SUFFIX: &str = "map";
/// Plain spellings PyYAML resolves as boolean true.
pub const MANIFEST_TRUE_WORDS: [&str; 9] = [
    "true", "True", "TRUE", "yes", "Yes", "YES", "on", "On", "ON",
];
/// Plain spellings PyYAML resolves as boolean false.
pub const MANIFEST_FALSE_WORDS: [&str; 9] = [
    "false", "False", "FALSE", "no", "No", "NO", "off", "Off", "OFF",
];
/// Plain spellings PyYAML resolves as null.
pub const MANIFEST_NULL_WORDS: [&str; 5] = ["", "~", "null", "Null", "NULL"];
/// Message rejecting a manifest scalar whose tag value is invalid.
pub const INVALID_TAGGED_MANIFEST_SCALAR_MESSAGE: &str =
    "invalid tagged manifest scalar `{text}` for tag `{suffix}`";
/// Message rejecting a manifest collection tag of the wrong kind.
pub const INVALID_MANIFEST_NODE_TAG_MESSAGE: &str =
    "manifest node tag `{suffix}` does not match its kind";
/// Radix prefix of a binary manifest integer.
pub const BINARY_INT_PREFIX: &str = "0b";
/// Radix prefix of a hexadecimal manifest integer.
pub const HEX_INT_PREFIX: &str = "0x";
/// Radix prefix of an octal manifest integer.
pub const OCTAL_PREFIX: &str = "0o";
/// Quote character of a double-quoted Python representation.
pub const DOUBLE_QUOTE: &str = "\"";
/// Prefix of a double-quoted Python bytes representation.
pub const PYTHON_BYTES_DOUBLE_PREFIX: &str = "b\"";
/// Escape spelling of a newline byte in a Python bytes representation.
pub const BYTE_ESCAPE_NEWLINE: &str = "\\n";
/// Escape spelling of a carriage-return byte in a Python bytes representation.
pub const BYTE_ESCAPE_CARRIAGE: &str = "\\r";
/// Escape spelling of a tab byte in a Python bytes representation.
pub const BYTE_ESCAPE_TAB: &str = "\\t";
/// Escape spelling of a backslash byte in a Python bytes representation.
pub const BYTE_ESCAPE_BACKSLASH: &str = "\\\\";
/// Escape prefix of a non-printable byte in a Python bytes representation.
pub const BYTE_ESCAPE_HEX_PREFIX: &str = "\\x";
/// Prefix of a Python `\\u` unicode escape in a repr.
pub const BYTE_ESCAPE_UNICODE_PREFIX: &str = "\\u";
/// Prefix of a Python `\\U` long unicode escape in a repr.
pub const BYTE_ESCAPE_LONG_UNICODE_PREFIX: &str = "\\U";
/// First codepoint needing a `\\u` escape rather than `\\x` in a repr.
pub const PYTHON_HEX_ESCAPE_LIMIT: u32 = 0x100;
/// First codepoint needing a `\\U` escape rather than `\\u` in a repr.
pub const PYTHON_UNICODE_ESCAPE_LIMIT: u32 = 0x10000;
/// Plain spellings PyYAML resolves as an infinite float.
pub const MANIFEST_INF_WORDS: [&str; 3] = [".inf", ".Inf", ".INF"];
/// Plain spellings PyYAML resolves as a NaN float.
pub const MANIFEST_NAN_WORDS: [&str; 3] = [".nan", ".NaN", ".NAN"];
/// Template wrapping a Base64 decode failure (`{error}`).
pub const BASE64_DECODE_ERROR_MESSAGE: &str = "failed to decode base64 data: {error}";
/// Base64 failure for a wrongly padded stream.
pub const BASE64_INCORRECT_PADDING_MESSAGE: &str = "Incorrect padding";
/// Template of a Base64 failure for a lone trailing data character (`{count}`).
pub const BASE64_INVALID_LENGTH_MESSAGE: &str = "Invalid base64-encoded string: number of data characters ({count}) cannot be 1 more than a multiple of 4";
/// One backslash character escaping a quote byte.
pub const SINGLE_BACKSLASH: &str = "\\";
/// Message rejecting a symlinked output path.
pub const OUTPUT_PATH_SYMLINK_MESSAGE: &str = "{path}: output path is a symlink";
/// Message rejecting an output path that is not a directory.
pub const OUTPUT_PATH_NOT_DIRECTORY_MESSAGE: &str = "{path}: output path is not a directory";
/// Message rejecting a non-empty output directory.
pub const OUTPUT_DIRECTORY_NOT_EMPTY_MESSAGE: &str = "{path}: output directory is not empty";
/// Message wrapping an output directory creation failure.
pub const CANNOT_CREATE_OUTPUT_DIRECTORY_MESSAGE: &str =
    "{path}: cannot create output directory: {error}";
/// Message rejecting an unsafe relative output path.
pub const INVALID_OUTPUT_PATH_MESSAGE: &str = "{path}: invalid output path `{relative_path}`";
/// Message refusing to write through a symlinked parent directory.
pub const REFUSING_SYMLINK_WRITE_MESSAGE: &str = "{path}: refusing to write through a symlink";
/// Message wrapping an output subdirectory creation failure.
pub const CANNOT_CREATE_DIRECTORY_MESSAGE: &str = "{path}: cannot create directory: {error}";
/// Message rejecting an already existing output file.
pub const OUTPUT_PATH_EXISTS_MESSAGE: &str = "{path}: output path already exists";
/// Message wrapping an output file write failure.
pub const CANNOT_WRITE_OUTPUT_MESSAGE: &str = "{path}: cannot write output: {error}";
/// Message rejecting a duplicate emitter output path.
pub const DUPLICATE_EMITTER_OUTPUT_MESSAGE: &str =
    "duplicate output path `{}` produced by emitters";
/// Template of one written-output CLI line (`{path}`).
pub const WROTE_OUTPUT_FORMAT: &str = "wrote: {path}";
/// Diff header path of an added or removed file.
pub const DEV_NULL_PATH: &str = "/dev/null";
/// Template of a diff source file label (`{path}`).
pub const DIFF_FROM_FILE_FORMAT: &str = "a/{path}";
/// Template of a diff target file label (`{path}`).
pub const DIFF_TO_FILE_FORMAT: &str = "b/{path}";
/// Template of a binary-files-differ diff line (`{from_file}`, `{to_file}`).
pub const DIFF_BINARY_FORMAT: &str = "Binary files {from_file} and {to_file} differ\n";
/// Template of a unified diff source header line (`{from_file}`).
pub const DIFF_HEADER_FROM_FORMAT: &str = "--- {from_file}\n";
/// Template of a unified diff target header line (`{to_file}`).
pub const DIFF_HEADER_TO_FORMAT: &str = "+++ {to_file}\n";
/// Template of a unified diff hunk header line (`{a_range}`, `{b_range}`).
pub const DIFF_HUNK_HEADER_FORMAT: &str = "@@ -{a_range} +{b_range} @@\n";
/// Prefix marking an unchanged unified diff line.
pub const DIFF_LINE_PREFIX_SPACE: &str = " ";
/// Context lines kept around unified diff changes.
pub const UNIFIED_DIFF_CONTEXT_LINES: usize = 3;
/// Minimum new-side length for difflib autojunk exclusion.
pub const DIFF_AUTOJUNK_MINIMUM_LENGTH: usize = 200;
/// Divisor of the difflib autojunk popularity threshold.
pub const DIFF_AUTOJUNK_DIVISOR: usize = 100;
/// Default remote bundle root directory of the deployment runner.
pub const DEFAULT_REMOTE_DIR: &str = "/opt/homelab";
/// Placeholder shown instead of a bearer token in debug output.
pub const REDACTED_TOKEN_TEXT: &str = "<redacted>";
/// Rendered env file name inside a bundle.
pub const ENV_RENDERED_FILENAME: &str = ".env.rendered";
/// Staged manifest name carried inside a bundle tar.
pub const MANAGED_MANIFEST_STAGE_NAME: &str = ".managed-files.new";
/// Mode of a plain bundle file.
pub const BUNDLE_FILE_MODE: u32 = 0o644;
/// Mode of a bundle file whose source was executable.
pub const BUNDLE_EXECUTABLE_MODE: u32 = 0o755;
/// Mask applied to every bundle file mode.
pub const BUNDLE_MODE_MASK: u32 = 0o777;
/// Mask detecting any executable permission bit.
pub const SOURCE_ANY_EXECUTABLE_MASK: u32 = 0o111;
/// Prefix of host-only workload data directories.
pub const DATA_DIRECTORY_PREFIX: &str = "/data/";
/// Bundle path of the observability Prometheus config.
pub const PROMETHEUS_BUNDLE_PATH: &str = "prometheus/prometheus.yml";
/// Bundle prefix of staged Traefik dynamic route files.
pub const DYNAMIC_ROUTES_PREFIX: &str = "dynamic/";
/// Bundle path of the staged Caddyfile.
pub const CADDYFILE_FILENAME: &str = "Caddyfile";
/// Bundle path of the staged Authelia configuration.
pub const AUTHELIA_BUNDLE_CONFIG_FILENAME: &str = "configuration.yml";
/// Rendered-output key of the Caddy compose override.
pub const CADDY_COMPOSE_OVERRIDE_KEY: &str = "ingress/caddy/compose.override.yaml";
/// Rendered-output key of the Authelia compose override.
pub const AUTHELIA_COMPOSE_OVERRIDE_KEY: &str = "ingress/authelia/compose.override.yaml";
/// Repository-relative ingress component directory.
pub const PLATFORM_INGRESS_PATH: &str = "platform/ingress";
/// Ingress component name of the Caddy edge proxy.
pub const INGRESS_CADDY_COMPONENT: &str = "caddy";
/// Ingress component name of the Authelia portal.
pub const INGRESS_AUTHELIA_COMPONENT: &str = "authelia";
/// Path segment naming the parent directory.
pub const PARENT_DIRECTORY_SEGMENT: &str = "..";
/// Carriage return character.
pub const CARRIAGE_RETURN: &str = "\r";
/// Service manifest key holding deploy hook settings.
pub const HOOKS_KEY: &str = "hooks";
/// Service manifest key listing required env keys.
pub const ENV_KEYS_KEY: &str = "env_keys";
/// Separator between an env key and its value.
pub const ENV_EQUALS_SIGN: &str = "=";
/// Message rejecting an empty bundle path.
pub const BUNDLE_PATH_EMPTY_MESSAGE: &str = "bundle path must be a non-empty string";
/// Template rejecting a bundle path with a line break (`{path}` is a Python repr).
pub const BUNDLE_PATH_LINE_BREAK_MESSAGE: &str = "bundle path contains a line break: {path}";
/// Template rejecting an unsafe bundle path (`{path}`).
pub const BUNDLE_PATH_UNSAFE_MESSAGE: &str = "unsafe bundle path `{path}`";
/// Template rejecting a duplicate bundle path.
pub const BUNDLE_DUPLICATE_PATH_MESSAGE: &str =
    "target `{target}` has duplicate bundle path `{path}`";
/// Template for a bundle file that is not valid UTF-8 text.
pub const BUNDLE_FILE_NOT_UTF8_MESSAGE: &str = "bundle path `{path}` is not valid UTF-8: {error}";
/// Template for a missing blueprint or ingress source directory.
pub const SOURCE_DIRECTORY_MISSING_MESSAGE: &str =
    "target `{target}` has no source directory `{directory}`";
/// Template rejecting a symlink in a bundle source directory.
pub const SOURCE_SYMLINK_MESSAGE: &str = "target `{target}` source contains a symlink `{path}`";
/// Template rejecting a non-file in a bundle source directory.
pub const SOURCE_NON_FILE_MESSAGE: &str = "target `{target}` source contains a non-file `{path}`";
/// Template for a source file that cannot be read.
pub const SOURCE_FILE_READ_MESSAGE: &str =
    "target `{target}` cannot read source file `{path}`: {error}";
/// Template for a rendered output the bundle requires.
pub const RENDERED_OUTPUT_MISSING_MESSAGE: &str =
    "renderer did not emit `{source_key}` for target `{target}`";
/// Template for a pipeline workload without rendered env.
pub const WORKLOAD_ENV_MISSING_MESSAGE: &str =
    "renderer did not emit `{env_key}` for workload `{project}`";
/// Template wrapping a manual-mode env render failure.
pub const WORKLOAD_ENV_RENDER_MESSAGE: &str = "cannot render env for workload `{project}`: {error}";
/// Template for an unknown ingress bundle component.
pub const UNKNOWN_INGRESS_COMPONENT_MESSAGE: &str = "unknown ingress component `{component}`";
/// Template for a bundle target of unknown kind.
pub const UNKNOWN_TARGET_KIND_MESSAGE: &str = "unknown target kind `{kind}`";
/// Template rejecting an invalid service.yaml compose setting.
pub const SERVICE_COMPOSE_MESSAGE: &str =
    "target `{target}` service.yaml compose must be a non-empty string";
/// Template for a configured compose file missing from the bundle.
pub const COMPOSE_NOT_IN_BUNDLE_MESSAGE: &str =
    "target `{target}` compose file `{compose}` is not in the bundle";
/// Template for a bundle without any conventional compose file.
pub const COMPOSE_MISSING_MESSAGE: &str =
    "target `{target}` has no compose.yaml or docker-compose.yml";
/// Template rejecting an invalid service.yaml hook setting.
pub const HOOK_CONFIG_MESSAGE: &str = "target `{target}` hooks.{phase} must be a path";
/// Template for a configured hook missing from the bundle.
pub const HOOK_NOT_IN_BUNDLE_MESSAGE: &str = "target `{target}` hook `{hook}` is not in the bundle";
/// Template of the conventional bundle hook path.
pub const HOOK_PATH_TEMPLATE: &str = "hooks/{phase}-deploy.sh";
/// Template rejecting an invalid service.yaml env_keys setting.
pub const ENV_KEYS_MESSAGE: &str =
    "target `{target}` service.yaml env_keys must be a list of strings";
/// Template of an env line without an equals sign.
pub const ENV_LINE_MESSAGE: &str = "invalid .env line {line}: expected KEY=VALUE";
/// Template of an invalid env key.
pub const ENV_KEY_MESSAGE: &str = "invalid .env key on line {line}";
/// Template of an unterminated quoted env value.
pub const ENV_UNTERMINATED_MESSAGE: &str = "unterminated quoted .env value on line {line}";
/// Template of a missing or empty required env key.
pub const ENV_REQUIRED_MESSAGE: &str = "required env key `{key}` is missing or empty in .env";
/// Size of one tar block in bytes.
pub const TAR_BLOCK_SIZE: usize = 512;
/// Blocking record size of a Python tarfile archive.
pub const TAR_RECORD_SIZE: usize = 10240;
/// Size of the tar name field in bytes.
pub const TAR_NAME_FIELD_SIZE: usize = 100;
/// Size of the short tar numeric fields in bytes.
pub const TAR_SHORT_FIELD_SIZE: usize = 8;
/// Size of the long tar numeric fields in bytes.
pub const TAR_LONG_FIELD_SIZE: usize = 12;
/// Smallest file size needing a PAX size record (8 to the 11th).
pub const TAR_PAX_SIZE_THRESHOLD: usize = 8_589_934_592;
/// Offset of the tar mode field.
pub const TAR_MODE_OFFSET: usize = TAR_NAME_FIELD_SIZE;
/// Offset of the tar uid field.
pub const TAR_UID_OFFSET: usize = TAR_MODE_OFFSET + TAR_SHORT_FIELD_SIZE;
/// Offset of the tar gid field.
pub const TAR_GID_OFFSET: usize = TAR_UID_OFFSET + TAR_SHORT_FIELD_SIZE;
/// Offset of the tar size field.
pub const TAR_SIZE_OFFSET: usize = TAR_GID_OFFSET + TAR_SHORT_FIELD_SIZE;
/// Offset of the tar mtime field.
pub const TAR_MTIME_OFFSET: usize = TAR_SIZE_OFFSET + TAR_LONG_FIELD_SIZE;
/// Offset of the tar checksum field.
pub const TAR_CHECKSUM_OFFSET: usize = TAR_MTIME_OFFSET + TAR_LONG_FIELD_SIZE;
/// Offset of the tar type flag.
pub const TAR_TYPE_OFFSET: usize = TAR_CHECKSUM_OFFSET + TAR_SHORT_FIELD_SIZE;
/// Offset of the tar magic field.
pub const TAR_MAGIC_OFFSET: usize = 257;
/// Tar type flag of a regular file.
pub const TAR_TYPE_REGULAR: u8 = b'0';
/// Tar type flag of a PAX extended header.
pub const TAR_TYPE_PAX: u8 = b'x';
/// Name field of a Python tarfile PAX extended header.
pub const TAR_PAX_HEADER_NAME: &str = "././@PaxHeader";
/// Magic field of a POSIX ustar tar header.
pub const TAR_MAGIC: &[u8; 8] = b"ustar\x0000";
/// Keyword of the PAX size record for files exceeding the ustar size field.
pub const TAR_PAX_SIZE_KEYWORD: &[u8] = b"size";
/// Codepoint ranges Python `repr` escapes: format, private-use and noncharacter ranges.
pub const PYTHON_NONPRINTABLE_RANGES: [(u32, u32); 42] = [
    (0xAD, 0xAD),
    (0x600, 0x605),
    (0x61C, 0x61C),
    (0x6DD, 0x6DD),
    (0x70F, 0x70F),
    (0x890, 0x891),
    (0x8E2, 0x8E2),
    (0x180E, 0x180E),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0xFEFF, 0xFEFF),
    (0xFFF9, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0001, 0xE0001),
    (0xE0020, 0xE007F),
    (0xE000, 0xF8FF),
    (0xF0000, 0xFFFFD),
    (0x100000, 0x10FFFD),
    (0xFDD0, 0xFDEF),
    (0xFFFE, 0xFFFF),
    (0x1FFFE, 0x1FFFF),
    (0x2FFFE, 0x2FFFF),
    (0x3FFFE, 0x3FFFF),
    (0x4FFFE, 0x4FFFF),
    (0x5FFFE, 0x5FFFF),
    (0x6FFFE, 0x6FFFF),
    (0x7FFFE, 0x7FFFF),
    (0x8FFFE, 0x8FFFF),
    (0x9FFFE, 0x9FFFF),
    (0xAFFFE, 0xAFFFF),
    (0xBFFFE, 0xBFFFF),
    (0xCFFFE, 0xCFFFF),
    (0xDFFFE, 0xDFFFF),
    (0xEFFFE, 0xEFFFF),
    (0xFFFFE, 0xFFFFF),
    (0x10FFFE, 0x10FFFF),
];
/// Program name of the OpenSSH client.
pub const SSH_PROGRAM: &str = "ssh";
/// Option flag of the OpenSSH client.
pub const SSH_OPTION_FLAG: &str = "-o";
/// Identity file flag of the OpenSSH client.
pub const SSH_IDENTITY_FLAG: &str = "-i";
/// Batch mode ssh option disabling password prompts.
pub const SSH_BATCH_MODE_OPTION: &str = "BatchMode=yes";
/// Connection timeout ssh option in seconds.
pub const SSH_CONNECT_TIMEOUT_OPTION: &str = "ConnectTimeout=15";
/// Host key acceptance ssh option.
pub const SSH_STRICT_HOST_KEY_OPTION: &str = "StrictHostKeyChecking=accept-new";
/// Separator between user and address in an ssh destination.
pub const SSH_DESTINATION_SEPARATOR: &str = "@";
/// Home directory prefix expanded in ssh identity paths.
pub const TILDE_HOME_PREFIX: &str = "~/";
/// Home directory designator expanded in ssh identity paths.
pub const CURRENT_HOME_DIRECTORY: &str = "~";
/// Characters Python shlex.quote leaves unquoted.
pub const SHELL_SAFE_CHARACTERS: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_@%+=:,./-";
/// Placeholder replacing secrets in sanitized error text.
pub const REDACTED_TEXT: &str = "[REDACTED]";
/// Maximum length of a transport error detail.
pub const TRANSPORT_ERROR_DETAIL_LIMIT: usize = 2000;
/// Suffix marking a truncated transport error detail.
pub const TRANSPORT_ERROR_DETAIL_SUFFIX: &str = "...";
/// Separator between a transport error message and its detail.
pub const TRANSPORT_ERROR_DETAIL_SEPARATOR: &str = ": ";
/// Template of a transport failure message.
pub const TRANSPORT_ERROR_MESSAGE: &str = "{action} failed on host `{host}` (exit {code}){suffix}";
/// Action label of a failed remote command.
pub const REMOTE_COMMAND_ACTION: &str = "remote command";
/// Action label of a failed bundle staging.
pub const BUNDLE_STAGING_ACTION: &str = "bundle staging";
/// Action label of a failed remote file collection.
pub const REMOTE_FILE_COLLECTION_ACTION: &str = "remote file collection";
/// Action label of a failed remote file read.
pub const REMOTE_FILE_READ_ACTION: &str = "remote file read";
/// Action label of a failed remote file write.
pub const REMOTE_FILE_WRITE_ACTION: &str = "remote file write";
/// Default mode of a remotely written file.
pub const DEFAULT_REMOTE_FILE_MODE: &str = "0600";
/// Accepted digit counts of a remote file mode.
pub const REMOTE_FILE_MODE_LENGTHS: [usize; 2] = [3, 4];
/// Template rejecting a malformed remote file mode.
pub const INVALID_REMOTE_FILE_MODE_MESSAGE: &str = "invalid remote file mode `{mode}`";
/// Message rejecting an empty managed manifest path.
pub const MANAGED_MANIFEST_EMPTY_MESSAGE: &str = "managed manifest path must be non-empty";
/// Message rejecting a managed manifest path with a line break.
pub const MANAGED_MANIFEST_LINE_BREAK_MESSAGE: &str = "managed manifest path contains a line break";
/// Template rejecting an unsafe managed manifest path.
pub const MANAGED_MANIFEST_UNSAFE_MESSAGE: &str = "unsafe managed manifest path `{path}`";
/// Template for a managed manifest that is not valid UTF-8.
pub const MANIFEST_NOT_UTF8_MESSAGE: &str = "managed manifest is not valid UTF-8: {error}";
/// Template for an unreadable remote tar archive.
pub const REMOTE_ARCHIVE_ERROR_MESSAGE: &str =
    "cannot read remote file archive from host `{host}`: {error}";
/// Template for a remote file that is not UTF-8 text.
pub const REMOTE_FILE_NOT_UTF8_MESSAGE: &str = "remote file `{path}` on host `{host}` is not UTF-8";
/// Template for a host without ssh endpoint config.
pub const HOST_NO_DEPLOY_CONFIG_MESSAGE: &str = "host `{host}` has neither deploy nor ssh config";
/// Template for a host missing a named address.
pub const HOST_NO_ADDRESS_MESSAGE: &str = "host `{host}` has no `{address}` address";
/// Template for a host without an ssh user.
pub const HOST_NO_USER_MESSAGE: &str = "host `{host}` has no user in deploy or ssh config";
/// Template for a process that cannot be started or awaited.
pub const PROCESS_SPAWN_ERROR_MESSAGE: &str = "cannot run process `{program}`: {error}";
/// Template for a process exceeding its timeout.
pub const PROCESS_TIMEOUT_MESSAGE: &str = "process `{program}` timed out after {seconds} seconds";
/// Poll interval in milliseconds while awaiting a timed process.
pub const PROCESS_WAIT_POLL_MILLIS: u64 = 10;
/// Chunk size in bytes read or written per process IO step.
pub const PROCESS_IO_CHUNK_BYTES: usize = 8192;
/// Extraction budget in bytes for one remote tar archive, applied per
/// sparse member and cumulatively across all extracted members.
pub const TAR_EXTRACTION_LIMIT_BYTES: usize = 268_435_456;
/// Offset of the tar prefix field.
pub const TAR_PREFIX_OFFSET: usize = 345;
/// Error detail of a tar header with a bad checksum.
pub const TAR_BAD_CHECKSUM_MESSAGE: &str = "bad checksum";
/// Error detail of a truncated tar header.
pub const TAR_TRUNCATED_HEADER_MESSAGE: &str = "truncated header";
/// Error detail of truncated tar member data.
pub const TAR_TRUNCATED_DATA_MESSAGE: &str = "unexpected end of data";
/// Error detail of a malformed PAX extended header record.
pub const TAR_INVALID_PAX_RECORD_MESSAGE: &str = "invalid PAX record";
/// Replacement for a single quote inside a shlex-quoted value.
pub const SHELL_QUOTE_ESCAPE: &str = "'\"'\"'";
/// Shell-quoted form of the empty string.
pub const SHELL_EMPTY_QUOTED_VALUE: &str = "''";
/// Pattern of an Authorization bearer credential in error text.
pub const AUTHORIZATION_BEARER_PATTERN: &str = r"(?i)(Authorization\s*:\s*Bearer\s+)\S+";
/// Pattern of a secret assignment in error text.
pub const SECRET_ASSIGNMENT_PATTERN: &str =
    r#"(?i)(\b[A-Z0-9_]*(?:token|password|secret|key)\b\s*=\s*)(?:"[^"]*"|'[^']*'|\S+)"#;
/// Pattern of secret-bearing env key names.
pub const SECRET_KEY_NAME_PATTERN: &str = "(?i)(token|password|secret|key|auth|webhook|pass|cred)";
/// Tar type flag of a GNU long name entry.
pub const TAR_TYPE_GNU_LONGNAME: u8 = b'L';
/// Tar type flag of a GNU long link entry.
pub const TAR_TYPE_GNU_LONGLINK: u8 = b'K';
/// Tar type flag of a PAX global extended header.
pub const TAR_TYPE_PAX_GLOBAL: u8 = b'g';
/// Placeholder of the forced-sudo flag in the remote preamble template.
pub const FORCE_PLACEHOLDER: &str = "{force}";
/// Placeholder of the remote preamble in remote script templates.
pub const PREAMBLE_PLACEHOLDER: &str = "{preamble}";
/// Placeholder of the quoted target directory in remote script templates.
pub const DIRECTORY_PLACEHOLDER: &str = "{directory}";
/// Placeholder of the quoted remote file path in remote script templates.
pub const PATH_PLACEHOLDER: &str = "{path}";
/// Placeholder of the quoted parent directory in the write-file script template.
pub const PARENT_PLACEHOLDER: &str = "{parent}";
/// Placeholder of the file mode in the write-file script template.
pub const MODE_PLACEHOLDER: &str = "{mode}";
/// Placeholder of the action in transport error messages.
pub const ACTION_PLACEHOLDER: &str = "{action}";
/// Placeholder of the host id in templated messages.
pub const HOST_PLACEHOLDER: &str = "{host}";
/// Placeholder of the exit code in transport error messages.
pub const CODE_PLACEHOLDER: &str = "{code}";
/// Placeholder of the error detail suffix in transport error messages.
pub const SUFFIX_PLACEHOLDER: &str = "{suffix}";
/// Placeholder of the address key in host endpoint messages.
pub const ADDRESS_PLACEHOLDER: &str = "{address}";
/// Placeholder of the program name in process messages.
pub const PROGRAM_PLACEHOLDER: &str = "{program}";
/// Placeholder of the timeout seconds in process messages.
pub const SECONDS_PLACEHOLDER: &str = "{seconds}";
/// Placeholder of a wrapped error in templated messages.
pub const ERROR_PLACEHOLDER: &str = "{error}";
/// POSIX shell preamble template defining PRIV, DOCKER and invoker ids.
pub const REMOTE_PREAMBLE_TEMPLATE: &str = "set -eu\nINVOKER_UID=$(id -u)\nINVOKER_GID=$(id -g)\nif [ \"$(id -u)\" -eq 0 ]; then\n  PRIV=\nelse\n  PRIV=sudo\nfi\nif [ \"$(id -u)\" -eq 0 ] || docker info >/dev/null 2>&1; then\n  DOCKER=docker\nelse\n  DOCKER=\"sudo docker\"\nfi\nif [ \"{force}\" = 1 ] && [ \"$(id -u)\" -ne 0 ]; then\n  DOCKER=\"sudo docker\"\nfi\n";
/// Remote script template atomically staging a bundle.
pub const STAGE_BUNDLE_SCRIPT_TEMPLATE: &str = "{preamble}umask 022\ndir={directory}\nif $PRIV test -L \"$dir\"; then\n  echo 'refusing symlink target directory' >&2\n  exit 2\nfi\n$PRIV mkdir -p -- \"$dir\"\nif $PRIV test -L \"$dir\"; then\n  echo 'refusing symlink target directory' >&2\n  exit 2\nfi\ncheck_rel_path() {\n  rel=$1\n  [ -n \"$rel\" ] || {\n    echo 'unsafe managed path: empty' >&2; exit 2\n  }\n  case \"$rel\" in\n    /*|*/|*//*|*\\\\*)\n      echo \"unsafe managed path: $rel\" >&2; exit 2 ;;\n  esac\n  remaining=$rel\n  prefix=$dir\n  while [ -n \"$remaining\" ]; do\n    case \"$remaining\" in\n      */*) segment=${remaining%%/*}; remaining=${remaining#*/} ;;\n      *) segment=$remaining; remaining= ;;\n    esac\n    case \"$segment\" in\n      ''|.|..)\n        echo \"unsafe managed path: $rel\" >&2; exit 2 ;;\n    esac\n    prefix=\"$prefix/$segment\"\n    if $PRIV test -L \"$prefix\"; then\n      echo \"refusing symlink in managed path: $rel\" >&2\n      exit 2\n    fi\n  done\n}\nstage=$($PRIV mktemp -d -- \"$dir/.stage.XXXXXX\")\ncleanup() { $PRIV rm -rf -- \"$stage\"; }\ntrap cleanup EXIT\n$PRIV tar -C \"$stage\" -xf -\nnew_list=\"$stage/.managed-files.new\"\nold_list=\"$dir/.managed-files\"\n$PRIV test -f \"$new_list\" || {\n  echo 'bundle is missing .managed-files.new' >&2\n  exit 2\n}\nnew_content=$($PRIV cat -- \"$new_list\")\nif $PRIV test -f \"$old_list\"; then\n  old_content=$($PRIV cat -- \"$old_list\" || true)\n  while IFS= read -r rel; do\n    [ -n \"$rel\" ] || continue\n    check_rel_path \"$rel\"\n    if ! printf '%s\\n' \"$new_content\" | grep -Fqx -- \"$rel\"; then\n      $PRIV rm -f -- \"$dir/$rel\"\n    fi\n  done <<EOF\n$old_content\nEOF\nfi\nwhile IFS= read -r rel; do\n  [ -n \"$rel\" ] || continue\n  check_rel_path \"$rel\"\n  parent=$(dirname -- \"$rel\")\n  $PRIV mkdir -p -- \"$dir/$parent\"\n  $PRIV mv -f -- \"$stage/$rel\" \"$dir/$rel\"\ndone <<EOF\n$new_content\nEOF\n$PRIV mv -f -- \"$new_list\" \"$old_list\"\n$PRIV chmod 0644 -- \"$old_list\"\n";
/// Remote script template collecting current bundle files.
pub const READ_CURRENT_FILES_SCRIPT_TEMPLATE: &str = "{preamble}dir={directory}\nif ! $PRIV test -d \"$dir\"; then\n  exit 0\nfi\numask 022\n$PRIV tar -C \"$dir\" --exclude='./.env' --exclude='./.stage.*' -cf - .\n";
/// Remote script template reading one remote file.
pub const READ_REMOTE_FILE_SCRIPT_TEMPLATE: &str = "{preamble}path={path}\nif $PRIV test -f \"$path\"; then\n  $PRIV cat -- \"$path\"\nelse\n  exit 3\nfi\n";
/// Remote script template atomically writing one remote file.
pub const WRITE_REMOTE_FILE_SCRIPT_TEMPLATE: &str = "{preamble}umask 077\npath={path}\nparent={parent}\nif $PRIV test -L \"$parent\"; then\n  echo 'refusing symlink parent directory' >&2\n  exit 2\nfi\nif $PRIV test -L \"$path\"; then\n  echo 'refusing symlink destination path' >&2\n  exit 2\nfi\n$PRIV mkdir -p -- \"$parent\"\nif $PRIV test -L \"$parent\"; then\n  echo 'refusing symlink parent directory' >&2\n  exit 2\nfi\ntmp=$($PRIV mktemp -- \"$parent/.tmp.XXXXXX\")\ncleanup() { $PRIV rm -f -- \"$tmp\"; }\ntrap cleanup EXIT\n$PRIV chmod {mode} -- \"$tmp\"\n$PRIV sh -c 'cat > \"$1\"' _ \"$tmp\"\nif [ \"$INVOKER_UID\" -ne 0 ]; then\n  $PRIV chown \"$INVOKER_UID:$INVOKER_GID\" -- \"$tmp\"\nfi\n$PRIV mv -f -- \"$tmp\" \"$path\"\ntrap - EXIT\n";
/// Compiled Authorization bearer pattern cache.
pub static AUTHORIZATION_BEARER_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Compiled secret assignment pattern cache.
pub static SECRET_ASSIGNMENT_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Compiled secret key name pattern cache.
pub static SECRET_KEY_NAME_CACHE: OnceLock<regex::Regex> = OnceLock::new();
/// Host id placeholder when a host document has no `id`.
pub const UNKNOWN_HOST_ID: &str = "?";
/// Environment variable naming the local home directory.
pub const HOME_ENVIRONMENT_VARIABLE: &str = "HOME";
/// Exit code reporting a missing remote file.
pub const REMOTE_FILE_MISSING_RETURNCODE: i32 = 3;
/// Tar type flag of a legacy regular file entry.
pub const TAR_TYPE_LEGACY_REGULAR: u8 = 0;
/// Error detail of a tar header with an invalid field.
pub const TAR_INVALID_HEADER_MESSAGE: &str = "invalid header";
/// Error detail of an empty tar archive.
pub const TAR_EMPTY_FILE_MESSAGE: &str = "empty file";
/// Tar type flag of a contiguous regular file entry.
pub const TAR_TYPE_CONTIGUOUS: u8 = b'7';
/// Tar type flag of a GNU sparse file entry.
pub const TAR_TYPE_GNU_SPARSE: u8 = b'S';
/// Tar type flag of a Solaris extended PAX header entry.
pub const TAR_TYPE_PAX_SOLARIS: u8 = b'X';
/// Tar type flag of a directory entry.
pub const TAR_TYPE_DIRECTORY: u8 = b'5';
/// Tar type flags carrying no ustar prefix reconstruction.
pub const TAR_GNU_TYPE_FLAGS: &[u8] = b"LKS";
/// Tar type flags CPython tarfile treats as supported entry kinds.
pub const TAR_SUPPORTED_TYPE_FLAGS: &[u8] = b"0\x001256734LKS";
/// Offset of the link name field in a tar header block.
pub const TAR_LINKNAME_OFFSET: usize = 157;
/// Offset of the user name field in a tar header block.
pub const TAR_UNAME_OFFSET: usize = 265;
/// Offset of the group name field in a tar header block.
pub const TAR_GNAME_OFFSET: usize = 297;
/// Offset of the major device field in a tar header block.
pub const TAR_DEVMAJOR_OFFSET: usize = 329;
/// Offset of the minor device field in a tar header block.
pub const TAR_DEVMINOR_OFFSET: usize = 337;
/// Width of the link name field in a tar header block.
pub const TAR_LINKNAME_FIELD_SIZE: usize = 100;
/// Width of the user name field in a tar header block.
pub const TAR_UNAME_FIELD_SIZE: usize = 32;
/// Width of the group name field in a tar header block.
pub const TAR_GNAME_FIELD_SIZE: usize = 32;
/// Width of the device fields in a tar header block.
pub const TAR_DEVICE_FIELD_SIZE: usize = 8;
/// Width of the prefix field in a tar header block.
pub const TAR_PREFIX_FIELD_SIZE: usize = 155;
/// Offset of the first GNU sparse structure in a tar header block.
pub const TAR_SPARSE_STRUCT_OFFSET: usize = 386;
/// Count of GNU sparse structures in the base tar header block.
pub const TAR_SPARSE_STRUCT_COUNT: usize = 4;
/// Width of one old GNU sparse structure field pair member.
pub const TAR_SPARSE_FIELD_SIZE: usize = 12;
/// Offset of the GNU sparse extension flag in a tar header block.
pub const TAR_SPARSE_EXTENDED_OFFSET: usize = 482;
/// Offset of the GNU sparse original size in a tar header block.
pub const TAR_SPARSE_ORIGINAL_SIZE_OFFSET: usize = 483;
/// Width of the GNU sparse original size field.
pub const TAR_SPARSE_ORIGINAL_SIZE_FIELD_SIZE: usize = 12;
/// Count of GNU sparse structures in one extension tar block.
pub const TAR_SPARSE_EXTENSION_STRUCT_COUNT: usize = 21;
/// Offset of the extension flag in a GNU sparse extension tar block.
pub const TAR_SPARSE_EXTENSION_FLAG_OFFSET: usize = 504;
/// Maximum digits in one PAX record length prefix.
pub const TAR_PAX_LENGTH_MAX_DIGITS: usize = 20;
/// Minimum length of one PAX record.
pub const TAR_PAX_MIN_RECORD_LENGTH: usize = 5;
/// PAX keyword overriding the sparse member name.
pub const TAR_PAX_SPARSE_NAME_KEYWORD: &str = "GNU.sparse.name";
/// PAX keyword declaring the member's real sparse size.
pub const TAR_PAX_SPARSE_SIZE_KEYWORD: &str = "GNU.sparse.size";
/// PAX keyword declaring the member's real sparse size, alternate spelling.
pub const TAR_PAX_SPARSE_REALSIZE_KEYWORD: &str = "GNU.sparse.realsize";
/// PAX keyword carrying the version 0.1 sparse map.
pub const TAR_PAX_SPARSE_MAP_KEYWORD: &str = "GNU.sparse.map";
/// PAX keyword declaring sparse object version 1.0 major number.
pub const TAR_PAX_SPARSE_MAJOR_KEYWORD: &str = "GNU.sparse.major";
/// PAX keyword declaring sparse object version 1.0 minor number.
pub const TAR_PAX_SPARSE_MINOR_KEYWORD: &str = "GNU.sparse.minor";
/// PAX keyword carrying one version 0.0 sparse segment offset.
pub const TAR_PAX_SPARSE_OFFSET_KEYWORD: &str = "GNU.sparse.offset";
/// PAX keyword carrying one version 0.0 sparse segment byte count.
pub const TAR_PAX_SPARSE_NUMBYTES_KEYWORD: &str = "GNU.sparse.numbytes";
/// Base-256 tar number marker for positive values.
pub const TAR_BASE256_POSITIVE_MARKER: u8 = 0x80;
/// Base-256 tar number marker for negative values.
pub const TAR_BASE256_NEGATIVE_MARKER: u8 = 0xff;
/// Error detail of the end-of-file tar header.
pub const TAR_END_OF_FILE_MESSAGE: &str = "end of file header";
/// Error detail of an empty tar header read.
pub const TAR_EMPTY_HEADER_MESSAGE: &str = "empty header";
/// GNU sparse format 1.0 major version text.
pub const TAR_SPARSE_VERSION_10_MAJOR: &str = "1";
/// GNU sparse format 1.0 minor version text.
pub const TAR_SPARSE_VERSION_10_MINOR: &str = "0";
/// Default timeout in seconds for Otti API requests.
pub const DEFAULT_TIMEOUT_SECONDS: u64 = 30;
/// Path of the Otti changes collection endpoint.
pub const OTTI_CHANGES_PATH: &str = "/v1/changes";
/// Suffix of the Otti change close endpoint path.
pub const OTTI_CHANGE_CLOSE_SUFFIX: &str = "/close";
/// Default actor recorded when opening Otti changes.
pub const OTTI_DEFAULT_ACTOR: &str = "homelab-apply";
/// JSON media type used for Otti API requests and responses.
pub const OTTI_JSON_CONTENT_TYPE: &str = "application/json";
/// Authorization header name of Otti API requests.
pub const HTTP_AUTHORIZATION_HEADER: &str = "Authorization";
/// Content type header name of Otti API requests.
pub const HTTP_CONTENT_TYPE_HEADER: &str = "Content-Type";
/// Accept header name of Otti API requests.
pub const HTTP_ACCEPT_HEADER: &str = "Accept";
/// Bearer scheme prefix of Otti API authorization headers.
pub const HTTP_BEARER_PREFIX: &str = "Bearer ";
/// HTTP POST method name.
pub const HTTP_METHOD_POST: &str = "POST";
/// HTTP GET method name.
pub const HTTP_METHOD_GET: &str = "GET";
/// JSON payload key carrying the change intent.
pub const INTENT_KEY: &str = "intent";
/// JSON payload key carrying the change actor.
pub const ACTOR_KEY: &str = "actor";
/// JSON payload key carrying the touched resources.
pub const TOUCHES_KEY: &str = "touches";
/// JSON response key carrying a nested change document.
pub const CHANGE_KEY: &str = "change";
/// JSON error document key carrying a human-readable error.
pub const ERROR_KEY: &str = "error";
/// JSON error document key carrying a machine-readable code.
pub const CODE_KEY: &str = "code";
/// JSON error document key carrying a human-readable message.
pub const MESSAGE_KEY: &str = "message";
/// JSON error document key carrying detail text.
pub const DETAIL_KEY: &str = "detail";
/// JSON error document key carrying conflict entries.
pub const CONFLICTS_KEY: &str = "conflicts";
/// Server URL validation message of the Otti client.
pub const OTTI_SERVER_URL_REQUIRED_MESSAGE: &str = "Otti server URL is required";
/// Token validation message of the Otti client.
pub const OTTI_TOKEN_REQUIRED_MESSAGE: &str = "Otti write token is required";
/// Change-conflict message template of the Otti client.
pub const OTTI_CONFLICT_MESSAGE: &str =
    "Otti change conflict (409 change_conflict) on {method} {path}: {detail}";
/// Request failure message template of the Otti client.
pub const OTTI_REQUEST_FAILED_MESSAGE: &str =
    "Otti request {method} {path} failed with HTTP {code}: {detail}";
/// Unreachable-server message template of the Otti client.
pub const OTTI_UNREACHABLE_MESSAGE: &str = "cannot reach Otti at {server}: {error}";
/// Invalid-JSON response message template of the Otti client.
pub const OTTI_INVALID_JSON_MESSAGE: &str =
    "Otti response for {method} {path} is not valid JSON: {error}";
/// Open-change response shape message of the Otti client.
pub const OTTI_OPEN_NOT_OBJECT_MESSAGE: &str = "Otti open change response must be a JSON object";
/// Open-change missing-id message of the Otti client.
pub const OTTI_OPEN_MISSING_ID_MESSAGE: &str =
    "Otti open change response did not include a change id";
/// Description of an empty HTTP response body.
pub const EMPTY_RESPONSE_BODY_MESSAGE: &str = "empty response body";
/// Description of a non-JSON HTTP response body.
pub const NON_JSON_RESPONSE_MESSAGE: &str = "non-JSON response";
/// Description template of a non-JSON response with a status.
pub const HTTP_NON_JSON_RESPONSE_MESSAGE: &str = "HTTP {status} non-JSON response";
/// Prefix of the rendered conflicts part of an error description.
pub const CONFLICTS_PART_PREFIX: &str = "conflicts=";
/// Maximum characters in one rendered response-body description.
pub const OTTI_RESPONSE_DETAIL_LIMIT: usize = 1000;
/// Percent sign introducing one percent-encoded byte.
pub const PERCENT_SIGN: &str = "%";
/// Uppercase hex digits used by percent encoding.
pub const UPPERCASE_HEX_DIGITS: &str = "0123456789ABCDEF";
/// Largest codepoint written literally in ASCII-escaped JSON text.
pub const JSON_ASCII_LITERAL_MAX: u32 = 0x7e;
/// First codepoint needing a surrogate pair in JSON escape output.
pub const JSON_SUPPLEMENTARY_PLANE_START: u32 = 0x10000;
/// High surrogate range start offset from the supplementary plane origin.
pub const JSON_HIGH_SURROGATE_START: u32 = 0xd800;
/// Low surrogate range start offset from the supplementary plane origin.
pub const JSON_LOW_SURROGATE_START: u32 = 0xdc00;
/// Bit shift splitting a supplementary codepoint into surrogate halves.
pub const JSON_SURROGATE_SHIFT: u32 = 10;
/// Mask of the low surrogate bits of a supplementary codepoint.
pub const JSON_SURROGATE_MASK: u32 = 0x3ff;
/// Range width of one UTF-16 surrogate half.
pub const JSON_SURROGATE_RANGE: u32 = 0x400;
/// HTTP status code reporting an Otti change conflict.
pub const HTTP_CONFLICT_STATUS: u16 = 409;
/// First HTTP status code treated as a request failure.
pub const HTTP_ERROR_STATUS_MINIMUM: u16 = 400;
/// Last HTTP status code treated as a request failure.
pub const HTTP_ERROR_STATUS_MAXIMUM: u16 = 599;
/// Unsupported-method message template of the system HTTP requester.
pub const OTTI_UNSUPPORTED_METHOD_MESSAGE: &str = "unsupported HTTP method `{method}`";
/// Lowercase hex digits used by JSON unicode escapes.
pub const JSON_LOWERCASE_HEX_DIGITS: &str = "0123456789abcdef";
/// Placeholder of the HTTP method in Otti client message templates.
pub const METHOD_PLACEHOLDER: &str = "{method}";
/// Placeholder of the error detail in Otti client message templates.
pub const DETAIL_PLACEHOLDER: &str = "{detail}";
/// Placeholder of the Otti server URL in Otti client message templates.
pub const SERVER_PLACEHOLDER: &str = "{server}";
/// Placeholder of the status code in non-JSON response descriptions.
pub const STATUS_PLACEHOLDER: &str = "{status}";
/// JSON escape of the backspace character.
pub const JSON_ESCAPE_BACKSPACE: &str = "\\b";
/// JSON escape of the form feed character.
pub const JSON_ESCAPE_FORM_FEED: &str = "\\f";
/// JSON escape of the double quote character.
pub const JSON_ESCAPE_DOUBLE_QUOTE: &str = "\\\"";

/// Ordered response-body keys preferred in Otti error descriptions.
pub const OTTI_RESPONSE_DETAIL_KEYS: [&str; 4] = [ERROR_KEY, CODE_KEY, MESSAGE_KEY, DETAIL_KEY];
/// Mask of one hexadecimal nibble in JSON unicode escapes.
pub const JSON_HEX_NIBBLE_MASK: u32 = 0x0f;
/// Bit shifts emitting the four digits of one JSON unicode escape.
pub const JSON_UNICODE_ESCAPE_SHIFTS: [u32; 4] = [12, 8, 4, 0];
/// JSON compact object key separator (Python separators without spaces).
pub const JSON_COMPACT_COLON_SEPARATOR: &str = ":";
/// Python repr float text of zero.
pub const PYTHON_FLOAT_ZERO_TEXT: &str = "0.0";
/// Lowest decimal-point position still rendered in decimal float form.
pub const PYTHON_FLOAT_FIXED_MIN_DECPT: i32 = -4;
/// Highest decimal-point position still rendered in decimal float form.
pub const PYTHON_FLOAT_FIXED_MAX_DECPT: i32 = 16;
/// Python json text of positive infinity.
pub const PYTHON_JSON_INFINITY_VALUE: &str = "Infinity";
/// Python json text of not-a-number.
pub const PYTHON_JSON_NAN_VALUE: &str = "NaN";
/// Prefix of Python utf-8 decode error messages.
pub const UTF8_DECODE_ERROR_PREFIX: &str = "'utf-8' codec can't decode ";
/// Single-byte decode error prefix with the byte value following.
pub const UTF8_DECODE_BYTE_PREFIX: &str = "byte 0x";
/// Byte-range decode error prefix with the range following.
pub const UTF8_DECODE_BYTES_PREFIX: &str = "bytes in position ";
/// Position separator of Python utf-8 decode error messages.
pub const UTF8_DECODE_POSITION_SEPARATOR: &str = " in position ";
/// Reason of an undecodable utf-8 lead byte.
pub const UTF8_INVALID_START_BYTE_REASON: &str = "invalid start byte";
/// Reason of a broken utf-8 continuation sequence.
pub const UTF8_INVALID_CONTINUATION_BYTE_REASON: &str = "invalid continuation byte";
/// Reason of a truncated utf-8 sequence at the end of the data.
pub const UTF8_UNEXPECTED_END_REASON: &str = "unexpected end of data";
/// Lead bytes of two-byte utf-8 sequences.
pub const UTF8_TWO_BYTE_LEAD_RANGE: std::ops::RangeInclusive<u8> = 0xC2..=0xDF;
/// Lead bytes of three-byte utf-8 sequences.
pub const UTF8_THREE_BYTE_LEAD_RANGE: std::ops::RangeInclusive<u8> = 0xE0..=0xEF;
/// Lead bytes of four-byte utf-8 sequences.
pub const UTF8_FOUR_BYTE_LEAD_RANGE: std::ops::RangeInclusive<u8> = 0xF0..=0xF4;
/// Continuation bytes of utf-8 sequences.
pub const UTF8_CONTINUATION_RANGE: std::ops::RangeInclusive<u8> = 0x80..=0xBF;
/// Second bytes allowed after a 0xE0 lead byte.
pub const UTF8_E0_SECOND_RANGE: std::ops::RangeInclusive<u8> = 0xA0..=0xBF;
/// Second bytes allowed after a 0xED lead byte.
pub const UTF8_ED_SECOND_RANGE: std::ops::RangeInclusive<u8> = 0x80..=0x9F;
/// Second bytes allowed after a 0xF0 lead byte.
pub const UTF8_F0_SECOND_RANGE: std::ops::RangeInclusive<u8> = 0x90..=0xBF;
/// Second bytes allowed after a 0xF4 lead byte.
pub const UTF8_F4_SECOND_RANGE: std::ops::RangeInclusive<u8> = 0x80..=0x8F;
/// Python json error when a value was expected.
pub const PYTHON_JSON_EXPECTING_VALUE_MESSAGE: &str = "Expecting value";
/// Python json error when an object key was expected.
pub const PYTHON_JSON_EXPECTING_PROPERTY_NAME_MESSAGE: &str =
    "Expecting property name enclosed in double quotes";
/// Python json error when a colon delimiter was expected.
pub const PYTHON_JSON_EXPECTING_COLON_MESSAGE: &str = "Expecting ':' delimiter";
/// Python json error when a comma delimiter was expected.
pub const PYTHON_JSON_EXPECTING_COMMA_MESSAGE: &str = "Expecting ',' delimiter";
/// Python json error for trailing content after the document.
pub const PYTHON_JSON_EXTRA_DATA_MESSAGE: &str = "Extra data";
/// Python json error for a string reaching the end of the input.
pub const PYTHON_JSON_UNTERMINATED_STRING_MESSAGE: &str = "Unterminated string starting at";
/// Python json error for an invalid string escape.
pub const PYTHON_JSON_INVALID_ESCAPE_MESSAGE: &str = "Invalid \\escape";
/// Python json error for an invalid unicode string escape.
pub const PYTHON_JSON_INVALID_UNICODE_ESCAPE_MESSAGE: &str = "Invalid \\uXXXX escape";
/// Python json error for a control character inside a string.
pub const PYTHON_JSON_INVALID_CONTROL_MESSAGE: &str = "Invalid control character at";
/// Python json error for a trailing comma in an array.
pub const PYTHON_JSON_TRAILING_COMMA_ARRAY_MESSAGE: &str =
    "Illegal trailing comma before end of array";
/// Python json error for a trailing comma in an object.
pub const PYTHON_JSON_TRAILING_COMMA_OBJECT_MESSAGE: &str =
    "Illegal trailing comma before end of object";
/// Rendering template of Python json decode errors.
pub const PYTHON_JSON_ERROR_TEMPLATE: &str =
    "{message}: line {line} column {column} (char {position})";
/// Python json text of true.
pub const JSON_TRUE_VALUE: &str = "true";
/// Python json text of false.
pub const JSON_FALSE_VALUE: &str = "false";
/// Placeholder of the json error message text.
pub const JSON_ERROR_MESSAGE_PLACEHOLDER: &str = "{message}";
/// Placeholder of the json error line number.
pub const JSON_ERROR_LINE_PLACEHOLDER: &str = "{line}";
/// Placeholder of the json error column number.
pub const JSON_ERROR_COLUMN_PLACEHOLDER: &str = "{column}";
/// Placeholder of the json error character position.
pub const JSON_ERROR_POSITION_PLACEHOLDER: &str = "{position}";

/// Maximum nesting depth of the Python-compatible JSON parser.
pub const PYTHON_JSON_MAX_DEPTH: usize = 256;
/// Python json error when nesting exceeds the parser depth bound.
pub const PYTHON_JSON_DEPTH_EXCEEDED_MESSAGE: &str = "maximum recursion depth exceeded";
/// Python json error for a byte order mark at the document start.
pub const PYTHON_JSON_UNEXPECTED_BOM_MESSAGE: &str =
    "Unexpected UTF-8 BOM (decode using utf-8-sig)";
/// JSON integer token for negative zero before normalization.
pub const JSON_NEGATIVE_ZERO_TEXT: &str = "-0";
/// JSON integer token for zero.
pub const JSON_ZERO_TEXT: &str = "0";
/// Exponent marker of Python float reprs.
pub const PYTHON_FLOAT_EXPONENT_TEXT: &str = "e";
/// Decimal point of Python float reprs.
pub const PYTHON_FLOAT_DECIMAL_POINT_TEXT: &str = ".";
/// Maximum significant digits ever needed to round-trip an f64.
pub const PYTHON_FLOAT_SHORTEST_MAX_DIGITS: usize = 17;
/// Base of the exact decimal digit arithmetic for float shortest forms.
pub const DECIMAL_BASE: u32 = 10;
/// Base of hexadecimal digit accumulation in unicode escapes.
pub const JSON_HEX_BASE: u32 = 16;
/// Number of hex digits in one unicode escape quad.
pub const JSON_HEX_QUAD_DIGITS: usize = 4;
/// CPython default limit for integer string conversion digits.
pub const PYTHON_INT_MAX_DIGITS: usize = 4300;
/// CPython integer conversion limit error template.
pub const PYTHON_JSON_INT_LIMIT_MESSAGE: &str = "Exceeds the limit ({limit} digits) for integer string conversion: value has {digits} digits; use sys.set_int_max_str_digits() to increase the limit";
/// Placeholder of the integer conversion digit limit.
pub const JSON_ERROR_LIMIT_PLACEHOLDER: &str = "{limit}";
/// Placeholder of the offending integer digit count.
pub const JSON_ERROR_DIGITS_PLACEHOLDER: &str = "{digits}";
/// Uppercase exponent marker of JSON float tokens.
pub const PYTHON_FLOAT_EXPONENT_UPPERCASE_TEXT: &str = "E";
/// First byte value above the ASCII range in utf-8.
pub const UTF8_ASCII_BOUNDARY: u8 = 0x80;
/// Number of fraction bits in an f64 bit pattern.
pub const PYTHON_FLOAT_FRACTION_BITS: u32 = 52;
/// Mask of the exponent field in an f64 bit pattern.
pub const PYTHON_FLOAT_EXPONENT_FIELD_MASK: u64 = 0x7ff;
/// Binary exponent adjustment of a subnormal f64.
pub const PYTHON_FLOAT_SUBNORMAL_EXPONENT: i32 = -1074;
/// Binary exponent adjustment of a normal f64 (bias plus fraction bits).
pub const PYTHON_FLOAT_NORMAL_EXPONENT_ADJUSTMENT: i32 = -1075;
/// Decimal multiplier expanding a positive binary exponent exactly.
pub const EXACT_DECIMAL_POSITIVE_EXPONENT_FACTOR: u8 = 2;
/// Decimal multiplier expanding a negative binary exponent exactly.
pub const EXACT_DECIMAL_NEGATIVE_EXPONENT_FACTOR: u8 = 5;
/// Largest single decimal digit value.
pub const DECIMAL_MAX_DIGIT: u8 = 9;
/// Python json text of negative infinity.
pub const PYTHON_JSON_NEGATIVE_INFINITY_VALUE: &str = "-Infinity";

/// `apply` subcommand name.
pub const APPLY_COMMAND: &str = "apply";
/// `--remote-dir` flag name.
pub const REMOTE_DIR_FLAG: &str = "remote-dir";
/// `--diff` flag name.
pub const DIFF_FLAG: &str = "diff";
/// `--dry-run` flag name.
pub const DRY_RUN_FLAG: &str = "dry-run";
/// `--pull` flag name.
pub const PULL_FLAG: &str = "pull";
/// `--no-pull` flag name.
pub const NO_PULL_FLAG: &str = "no-pull";
/// `--recreate` flag name.
pub const RECREATE_FLAG: &str = "recreate";
/// `--otti-token-file` flag name.
pub const OTTI_TOKEN_FILE_FLAG: &str = "otti-token-file";
/// `--otti-actor` flag name.
pub const OTTI_ACTOR_FLAG: &str = "otti-actor";
/// `--no-otti` flag name.
pub const NO_OTTI_FLAG: &str = "no-otti";
/// `--close-on-error` flag name.
pub const CLOSE_ON_ERROR_FLAG: &str = "close-on-error";
/// `--ssh-key` flag name.
pub const SSH_KEY_FLAG: &str = "ssh-key";
/// `--ssh-option` flag name.
pub const SSH_OPTION_CLI_FLAG: &str = "ssh-option";
/// `--sudo` flag name.
pub const SUDO_FLAG: &str = "sudo";
/// Environment variable holding the Otti write token.
pub const OTTI_TOKEN_ENV: &str = "OTTI_WRITE_TOKEN";
/// Environment variable holding the Otti server URL.
pub const OTTI_SERVER_ENV: &str = "OTTI_SERVER";
/// Environment variable holding the Otti actor name.
pub const OTTI_ACTOR_ENV: &str = "OTTI_ACTOR";
/// Default `service.yaml` wait timeout in seconds.
pub const DEFAULT_WAIT_SECONDS: i64 = 120;
/// Default compose pull policy flag.
pub const DEFAULT_PULL_FLAG: &str = "--policy";
/// Default compose pull policy value.
pub const DEFAULT_PULL_POLICY: &str = "missing";
/// Default mode of a `service.yaml` data directory.
pub const DEFAULT_DATA_MODE: &str = "0755";
/// Timeout in seconds of the git short-revision lookup.
pub const GIT_SHORT_SHA_TIMEOUT_SECONDS: u64 = 5;
/// Program of the git short-revision lookup.
pub const GIT_PROGRAM: &str = "git";
/// `rev-parse` argument of the git short-revision lookup.
pub const GIT_REV_PARSE_ARG: &str = "rev-parse";
/// `--short` argument of the git short-revision lookup.
pub const GIT_SHORT_ARG: &str = "--short";
/// `HEAD` argument of the git short-revision lookup.
pub const GIT_HEAD_ARG: &str = "HEAD";
/// Live Traefik dynamic configuration directory on hosts.
pub const TRAEFIK_DYNAMIC_DIRECTORY: &str = "/data/homelab-ingress/traefik";
/// Authelia state directory on hosts.
pub const AUTHELIA_STATE_DIRECTORY: &str = "/data/homelab-ingress/authelia";
/// Numeric owner of the rendered Authelia configuration.
pub const AUTHELIA_OWNER: &str = "65532:65532";
/// Marker printed when the Authelia configuration changed.
pub const AUTHELIA_CHANGED_MARKER: &str = "authelia-config: changed";
/// Marker printed when the Authelia configuration is unchanged.
pub const AUTHELIA_UNCHANGED_MARKER: &str = "authelia-config: unchanged";
/// Bare changed line also accepted from the Authelia render script.
pub const AUTHELIA_CHANGED_LINE: &str = "changed";
/// Caddy live configuration directory on hosts.
pub const CADDY_ETC_DIRECTORY: &str = "/data/caddy/etc";
/// Lock file serializing Caddyfile installs on hosts.
pub const CADDY_LOCK_FILENAME: &str = ".ingress.lock";
/// `data` key of a `service.yaml` document.
pub const SERVICE_DATA_KEY: &str = "data";
/// `require` key of a `service.yaml` document.
pub const SERVICE_REQUIRE_KEY: &str = "require";
/// `paths` key of a `service.yaml` require block.
pub const SERVICE_PATHS_KEY: &str = "paths";
/// `wait` key of a `service.yaml` document.
pub const SERVICE_WAIT_KEY: &str = "wait";
/// Pre-deploy hook phase name.
pub const PRE_HOOK_PHASE: &str = "pre";
/// Post-deploy hook phase name.
pub const POST_HOOK_PHASE: &str = "post";
/// Pull policy value suppressing the compose pull step.
pub const PULL_NEVER_VALUE: &str = "never";
/// `--quiet` compose flag.
pub const COMPOSE_QUIET_FLAG: &str = "--quiet";
/// `up` compose subcommand.
pub const COMPOSE_UP_COMMAND: &str = "up";
/// `-d` compose flag.
pub const COMPOSE_DETACH_FLAG: &str = "-d";
/// `--wait` compose flag.
pub const COMPOSE_WAIT_FLAG: &str = "--wait";
/// `--wait-timeout` compose flag.
pub const COMPOSE_WAIT_TIMEOUT_FLAG: &str = "--wait-timeout";
/// `--remove-orphans` compose flag.
pub const COMPOSE_REMOVE_ORPHANS_FLAG: &str = "--remove-orphans";
/// `--force-recreate` compose flag.
pub const COMPOSE_FORCE_RECREATE_FLAG: &str = "--force-recreate";
/// `ps` compose subcommand.
pub const COMPOSE_PS_COMMAND: &str = "ps";
/// `--format` compose flag.
pub const COMPOSE_FORMAT_FLAG: &str = "--format";
/// `json` compose format value.
pub const COMPOSE_JSON_FORMAT: &str = "json";
/// `-f` compose flag.
pub const COMPOSE_FILE_FLAG: &str = "-f";
/// `Name` key of a `docker compose ps` entry.
pub const PS_NAME_KEY: &str = "Name";
/// `Service` key of a `docker compose ps` entry.
pub const PS_SERVICE_KEY: &str = "Service";
/// `State` key of a `docker compose ps` entry.
pub const PS_STATE_KEY: &str = "State";
/// `Status` key of a `docker compose ps` entry.
pub const PS_STATUS_KEY: &str = "Status";
/// `Health` key of a `docker compose ps` entry.
pub const PS_HEALTH_KEY: &str = "Health";
/// Running container state value.
pub const CONTAINER_RUNNING_STATE: &str = "running";
/// Healthy container health value.
pub const CONTAINER_HEALTHY_VALUE: &str = "healthy";
/// No-health-check container health value.
pub const CONTAINER_NO_HEALTH_VALUE: &str = "none";
/// `unhealthy` word of a container status.
pub const CONTAINER_UNHEALTHY_TEXT: &str = "unhealthy";
/// `exited` word of a container status.
pub const CONTAINER_EXITED_TEXT: &str = "exited";
/// `(unhealthy)` marker of a container status.
pub const CONTAINER_UNHEALTHY_MARKER: &str = "(unhealthy)";
/// `(health: starting)` marker of a container status.
pub const CONTAINER_STARTING_MARKER: &str = "(health: starting)";
/// Placeholder of an instance role name in templated messages.
pub const ROLE_PLACEHOLDER: &str = "{role}";
/// Placeholder of a target name in templated messages.
pub const TARGET_PLACEHOLDER: &str = "{target}";
/// Placeholder of a target label in templated messages.
pub const LABEL_PLACEHOLDER: &str = "{label}";
/// Placeholder of an Otti change id in templated messages.
pub const CHANGE_PLACEHOLDER: &str = "{change}";
/// Placeholder of an owner in templated messages.
pub const OWNER_PLACEHOLDER: &str = "{owner}";
/// Placeholder of a hook path in templated messages.
pub const HOOK_PLACEHOLDER: &str = "{hook}";
/// Placeholder of compose arguments in templated messages.
pub const ARGS_PLACEHOLDER: &str = "{args}";
/// Placeholder of a compose command in templated messages.
pub const COMMAND_PLACEHOLDER: &str = "{command}";
/// Placeholder of a revision in templated messages.
pub const REVISION_PLACEHOLDER: &str = "{revision}";
/// Placeholder of a container name in templated messages.
pub const NAME_PLACEHOLDER: &str = "{name}";
/// Placeholder of a container state in templated messages.
pub const STATE_PLACEHOLDER: &str = "{state}";
/// Placeholder of a container health value in templated messages.
pub const HEALTH_PLACEHOLDER: &str = "{health}";
/// Placeholder of a diff location in templated messages.
pub const LOCATION_PLACEHOLDER: &str = "{location}";
/// Placeholder of a target kind in templated messages.
pub const KIND_PLACEHOLDER: &str = "{kind}";
/// Placeholder of an inner script in templated messages.
pub const INNER_PLACEHOLDER: &str = "{inner}";
/// Placeholder of an etc directory in templated messages.
pub const ETC_PLACEHOLDER: &str = "{etc}";
/// Placeholder of a lock path in templated messages.
pub const LOCK_PLACEHOLDER: &str = "{lock}";
/// Placeholder of a config path in templated messages.
pub const CONFIG_PATH_PLACEHOLDER: &str = "{config_path}";
/// Placeholder of a state directory in templated messages.
pub const STATE_DIRECTORY_PLACEHOLDER: &str = "{state_directory}";
/// Placeholder of a changed marker in templated messages.
pub const CHANGED_MARKER_PLACEHOLDER: &str = "{changed_marker}";
/// Placeholder of an unchanged marker in templated messages.
pub const UNCHANGED_MARKER_PLACEHOLDER: &str = "{unchanged_marker}";
/// Error when the Otti token file is empty after stripping.
pub const OTTI_TOKEN_FILE_EMPTY_MESSAGE: &str = "Otti token file `{path}` is empty";
/// Error when the Otti token file cannot be read.
pub const OTTI_TOKEN_FILE_READ_MESSAGE: &str = "cannot read Otti token file `{path}`: {error}";
/// Error when no Otti write token is available for an apply.
pub const APPLY_OTTI_TOKEN_REQUIRED_MESSAGE: &str =
    "Otti write token is required: pass --otti-token-file, set OTTI_WRITE_TOKEN, or pass --no-otti";
/// Error when the otti-server role host has no lan address.
pub const OTTI_SERVER_URL_MISSING_LAN_MESSAGE: &str = "cannot derive Otti server URL: role `{role}` host `{host}` has no lan address; pass --otti-server or OTTI_SERVER";
/// Error when a `service.yaml` data entry is not a mapping.
pub const SERVICE_DATA_ENTRIES_MESSAGE: &str = "service.yaml data entries must be mappings";
/// Error when a `service.yaml` data path is not an absolute safe path.
pub const SERVICE_DATA_PATH_MESSAGE: &str =
    "service.yaml data path `{path}` must be an absolute path";
/// Error when a `service.yaml` data mode is not an octal mode.
pub const SERVICE_DATA_MODE_MESSAGE: &str =
    "service.yaml data mode `{mode}` for `{path}` is invalid";
/// Error when a `service.yaml` require block is not a mapping.
pub const SERVICE_REQUIRE_MESSAGE: &str =
    "target `{target}` service.yaml require must be a mapping";
/// Error when a `service.yaml` require.paths value is not a list.
pub const SERVICE_REQUIRE_PATHS_MESSAGE: &str =
    "target `{target}` service.yaml require.paths must be a list";
/// Error when a `service.yaml` required path is not an absolute safe path.
pub const SERVICE_REQUIRED_PATH_MESSAGE: &str =
    "service.yaml required path `{path}` must be absolute";
/// Error when a `service.yaml` wait value is not an integer.
pub const SERVICE_WAIT_INTEGER_MESSAGE: &str =
    "target `{target}` service.yaml wait must be an integer";
/// Error when a `service.yaml` wait value is not positive.
pub const SERVICE_WAIT_POSITIVE_MESSAGE: &str =
    "target `{target}` service.yaml wait must be positive";
/// Error when `docker compose ps` prints nothing.
pub const COMPOSE_PS_EMPTY_MESSAGE: &str = "docker compose ps returned no output";
/// Error when `docker compose ps` output cannot be parsed as JSON.
pub const COMPOSE_PS_PARSE_MESSAGE: &str = "cannot parse docker compose ps JSON: {error}";
/// Error when `docker compose ps` JSON is neither object nor array.
pub const COMPOSE_PS_SHAPE_MESSAGE: &str = "docker compose ps JSON must be an object or array";
/// Error when `docker compose ps` reports no containers.
pub const COMPOSE_PS_NONE_MESSAGE: &str = "docker compose ps reported no containers";
/// Error when a `docker compose ps` entry is not an object.
pub const COMPOSE_PS_ENTRY_MESSAGE: &str = "docker compose ps entry must be a JSON object";
/// Error when a container is not in the running state.
pub const COMPOSE_NOT_RUNNING_STATE_MESSAGE: &str =
    "container `{name}` is not running (state `{state}`)";
/// Error when a container status does not show it running.
pub const COMPOSE_NOT_RUNNING_STATUS_MESSAGE: &str =
    "container `{name}` is not running (status `{status}`)";
/// Error when a container health value is not healthy.
pub const COMPOSE_NOT_HEALTHY_HEALTH_MESSAGE: &str =
    "container `{name}` is not healthy (health `{health}`)";
/// Error when a container status shows it unhealthy or starting.
pub const COMPOSE_NOT_HEALTHY_STATUS_MESSAGE: &str =
    "container `{name}` is not healthy (status `{status}`)";
/// Wrapped error template for one failed apply target.
pub const APPLY_FAILED_MESSAGE: &str = "apply failed for {label}: {error}";
/// Wrapped error template for one failed diff target.
pub const DIFF_FAILED_MESSAGE: &str = "diff failed for {label}: {error}";
/// Confirmation printed when an Otti change opens.
pub const OTTI_OPENED_CHANGE_MESSAGE: &str = "otti: opened change {change}";
/// Confirmation printed when an Otti change closes.
pub const OTTI_CLOSED_CHANGE_MESSAGE: &str = "otti: closed change {change}";
/// Confirmation printed when an Otti change closes after a failure.
pub const OTTI_CLOSED_AFTER_FAILURE_MESSAGE: &str = "otti: closed change {change} after failure";
/// Warning printed when an Otti change stays open after a failure.
pub const OTTI_LEFT_OPEN_MESSAGE: &str = "OTTI change {change} left open after failure; inspect host and close with otti change close {change}";
/// Warning printed when an Otti change stays open and closing it failed.
pub const OTTI_LEFT_OPEN_CLOSE_FAILED_MESSAGE: &str = "OTTI change {change} left open after failure; inspect host and close with otti change close {change} (close failed: {error})";
/// Success line printed when an apply resolves no targets.
pub const OK_NO_TARGETS_MESSAGE: &str = "ok: no targets";
/// Prefix of an Otti change intent.
pub const CHANGE_INTENT_PREFIX: &str = "homelab apply";
/// Prefix of the workload part of an Otti change intent.
pub const WORKLOADS_INTENT_PREFIX: &str = "workloads=";
/// Prefix of the ingress part of an Otti change intent.
pub const INGRESS_INTENT_PREFIX: &str = "ingress=";
/// Suffix template appending a revision to an Otti change intent.
pub const INTENT_REVISION_TEMPLATE: &str = " ({revision})";
/// Label template of one deployment target.
pub const TARGET_LABEL_TEMPLATE: &str = "{kind}:{name}";
/// Location template of one diff target.
pub const DIFF_LOCATION_TEMPLATE: &str = "{label} on {host}:{directory}";
/// Header template of a changed diff target.
pub const DIFF_HEADER_TEMPLATE: &str = "=== {location}\n";
/// Line template of an unchanged diff target.
pub const DIFF_UNCHANGED_TEMPLATE: &str = "ok: {location} (no changes)\n";
/// Echo template for a missing required host path.
pub const REQUIRED_PATH_MISSING_TEMPLATE: &str = "required host path is missing: {path}";
/// Remote script template running one docker compose command.
pub const COMPOSE_SCRIPT_TEMPLATE: &str =
    "{preamble}cd {directory}\n$DOCKER compose {args} {command}\n";
/// Remote script template executing one bundle hook.
pub const HOOK_SCRIPT_TEMPLATE: &str = "{preamble}\ncd {directory}\nsh {hook}\n";
/// Remote script line creating one data directory.
pub const DATA_MKDIR_TEMPLATE: &str = "$PRIV mkdir -p -- {path}";
/// Remote script line setting one data directory mode.
pub const DATA_CHMOD_TEMPLATE: &str = "$PRIV chmod {mode} -- {path}";
/// Remote script line setting one data directory owner.
pub const DATA_CHOWN_TEMPLATE: &str = "$PRIV chown {owner} -- {path}";
/// Remote script block checking one required host path.
pub const REQUIRED_PATH_BLOCK_TEMPLATE: &str =
    "if ! $PRIV test -e {path}; then\n  echo {message} >&2\n  exit 2\nfi";
/// Remote script template syncing staged Traefik dynamic files.
pub const TRAEFIK_DYNAMIC_SCRIPT_TEMPLATE: &str =
    include_str!("templates/traefik_dynamic_script.sh");
/// Remote script template rendering the Authelia configuration.
pub const AUTHELIA_CONFIG_SCRIPT_TEMPLATE: &str =
    include_str!("templates/authelia_config_script.sh");
/// Remote script template installing a staged Caddyfile under lock.
pub const CADDYFILE_INSTALL_SCRIPT_TEMPLATE: &str =
    include_str!("templates/caddyfile_install_script.sh");
/// Remote script template reloading Caddy with a staged Caddyfile under lock.
pub const CADDYFILE_RELOAD_SCRIPT_TEMPLATE: &str =
    include_str!("templates/caddyfile_reload_script.sh");
/// Inner script validating a staged Caddyfile and installing it when absent.
pub const CADDYFILE_INSTALL_INNER_SCRIPT: &str =
    include_str!("templates/caddyfile_install_inner.sh");
/// Inner script validating a staged Caddyfile, reloading Caddy and replacing it.
pub const CADDYFILE_RELOAD_INNER_SCRIPT: &str = include_str!("templates/caddyfile_reload_inner.sh");
/// Fallback container name in compose ps health errors.
pub const CONTAINER_FALLBACK_NAME: &str = "container";
/// Placeholder of a port in templated messages.
pub const PORT_PLACEHOLDER: &str = "{port}";
/// URL template of the Otti server derived from a host lan address.
pub const OTTI_SERVER_URL_TEMPLATE: &str = "http://{address}:{port}";
/// Rust io error suffix marker carrying the OS error number.
pub const IO_OS_ERROR_TEXT_PREFIX: &str = " (os error ";
/// Placeholder of an ssh option value name.
pub const OPT_VALUE_NAME: &str = "OPT";

/// First codepoint of each Unicode decimal-digit block (category Nd), whose
/// ten codepoints carry digit values zero through nine in order.
pub const UNICODE_DECIMAL_DIGIT_ZERO_STARTS: [u32; 68] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650,
    0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50, 0x16a60, 0x16ac0,
    0x16b50, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e950,
    0x1fbf0,
];

/// `teardown` command name.
pub const TEARDOWN_COMMAND: &str = "teardown";
/// `--data-disposition` flag name.
pub const DATA_DISPOSITION_FLAG: &str = "data-disposition";
/// Data disposition retaining the data directory.
pub const RETAIN_VALUE: &str = "retain";
/// Data disposition deleting the data directory.
pub const PURGE_VALUE: &str = "purge";
/// Accepted `--data-disposition` values.
pub const DATA_DISPOSITION_VALUES: [&str; 2] = [RETAIN_VALUE, PURGE_VALUE];
/// Display name of the data disposition argument.
pub const DISPOSITION_VALUE_NAME: &str = "DISPOSITION";
/// Change intent prefix of one teardown run.
pub const TEARDOWN_INTENT_PREFIX: &str = "homelab teardown";
/// Wrapped error template for one failed teardown target.
pub const TEARDOWN_FAILED_MESSAGE: &str = "teardown failed for {label}: {error}";
/// Error when no explicit data disposition was given.
pub const TEARDOWN_DISPOSITION_REQUIRED_MESSAGE: &str =
    "data disposition is required: pass --data-disposition retain or purge";
/// Error when a teardown target is an ingress component.
pub const TEARDOWN_REFUSE_INGRESS_MESSAGE: &str =
    "refusing to tear down ingress component `{name}`";
/// Error when a teardown target is a protected workload.
pub const TEARDOWN_REFUSE_PROTECTED_MESSAGE: &str =
    "refusing to tear down protected workload `{name}`";
/// Placeholder of the data directory in templated scripts.
pub const DATA_DIRECTORY_PLACEHOLDER: &str = "{data_directory}";
/// Placeholder of the data removal step in the teardown script.
pub const DATA_REMOVAL_PLACEHOLDER: &str = "{data_removal}";
/// Script step deleting the data directory of one torn-down workload.
pub const TEARDOWN_DATA_PURGE_COMMAND: &str = "$PRIV rm -rf -- \"$data\"";
/// Script step retaining the data directory of one torn-down workload.
pub const TEARDOWN_DATA_RETAIN_COMMAND: &str = ": data directory retained";
/// Remote script tearing down one workload with symlink guards.
pub const TEARDOWN_SCRIPT_TEMPLATE: &str = include_str!("templates/teardown_script.sh");
/// `down` compose subcommand.
pub const COMPOSE_DOWN_COMMAND: &str = "down";

/// Placeholder of the remote bundle root in templated scripts.
pub const REMOTE_ROOT_PLACEHOLDER: &str = "{remote_root}";
/// Placeholder of the workloads root in templated scripts.
pub const WORKLOADS_ROOT_PLACEHOLDER: &str = "{workloads_root}";
/// Placeholder of the data root in templated scripts.
pub const DATA_ROOT_PLACEHOLDER: &str = "{data_root}";
/// Placeholder of the primary compose file name in templated scripts.
pub const PRIMARY_COMPOSE_FILE_PLACEHOLDER: &str = "{primary_compose_file}";
/// Placeholder of the secondary compose file name in templated scripts.
pub const SECONDARY_COMPOSE_FILE_PLACEHOLDER: &str = "{secondary_compose_file}";
/// Error when a teardown target name is not a safe project name.
pub const TEARDOWN_INVALID_NAME_MESSAGE: &str =
    "refusing to tear down target with invalid project name `{name}`";
/// Error when a teardown target kind is neither workload nor ingress.
pub const TEARDOWN_REFUSE_KIND_MESSAGE: &str =
    "refusing to tear down target `{name}` with unknown kind `{kind}`";
/// Placeholder of the bundle directory name in templated scripts.
pub const BUNDLE_NAME_PLACEHOLDER: &str = "{bundle_name}";
/// Placeholder of the workloads directory name in templated scripts.
pub const WORKLOADS_NAME_PLACEHOLDER: &str = "{workloads_name}";

/// JSON field name of one op log entry sequence number.
pub const OP_LOG_SEQUENCE_KEY: &str = "sequence";
/// JSON field name of one op log entry hash.
pub const OP_LOG_HASH_KEY: &str = "hash";
/// JSON field name of one op log entry previous-hash link.
pub const OP_LOG_PREVIOUS_HASH_KEY: &str = "previous_hash";
/// JSON field name of one op log record timestamp.
pub const OP_LOG_TIMESTAMP_KEY: &str = "timestamp";
/// JSON field name of one op log record operation.
pub const OP_LOG_OPERATION_KEY: &str = "operation";
/// JSON field name of one op log record plan id.
pub const OP_LOG_PLAN_ID_KEY: &str = "plan_id";
/// JSON field name of one op log record git reference.
pub const OP_LOG_REFERENCE_KEY: &str = "reference";
/// JSON field name of one op log record result.
pub const OP_LOG_RESULT_KEY: &str = "result";
/// Previous hash of the first op log entry.
pub const OP_LOG_FIRST_PREVIOUS_HASH: &str = "";
/// Placeholder of the expected value in templated op log messages.
pub const EXPECTED_PLACEHOLDER: &str = "{expected}";
/// Placeholder of the actual value in templated op log messages.
pub const ACTUAL_PLACEHOLDER: &str = "{actual}";
/// Placeholder of the sequence in templated op log messages.
pub const SEQUENCE_PLACEHOLDER: &str = "{sequence}";
/// Placeholder of the field name in templated op log messages.
pub const FIELD_PLACEHOLDER: &str = "{field}";
/// Error template when the op log cannot be read.
pub const OP_LOG_READ_MESSAGE: &str = "{path}: cannot read op log: {error}";
/// Error template when the op log cannot be written.
pub const OP_LOG_WRITE_MESSAGE: &str = "{path}: cannot write op log: {error}";
/// Error template when one op log line cannot be parsed.
pub const OP_LOG_INVALID_LINE_MESSAGE: &str =
    "{path}: invalid op log entry at line {line}: {error}";
/// Error when an op log entry is not a JSON object.
pub const OP_LOG_NOT_OBJECT_MESSAGE: &str = "op log entry must be a JSON object";
/// Error template when an op log entry field is missing or mistyped.
pub const OP_LOG_INVALID_FIELD_MESSAGE: &str =
    "op log entry field `{field}` is missing or has the wrong type";
/// Error template when op log sequence numbers are not consecutive from 1.
pub const OP_LOG_SEQUENCE_MISMATCH_MESSAGE: &str =
    "{path}: op log sequence mismatch: expected {expected}, found {actual}";
/// Error template when an op log entry previous-hash link is broken.
pub const OP_LOG_PREVIOUS_HASH_MISMATCH_MESSAGE: &str =
    "{path}: op log previous hash mismatch at sequence {sequence}";
/// Error template when an op log entry hash does not match its content.
pub const OP_LOG_HASH_MISMATCH_MESSAGE: &str =
    "{path}: op log hash mismatch at sequence {sequence}";
/// Error template when an op log entry cannot be serialized.
pub const OP_LOG_SERIALIZE_MESSAGE: &str = "cannot serialize op log entry: {error}";
/// Error template when a content artifact cannot be written.
pub const OP_LOG_CONTENT_WRITE_MESSAGE: &str = "{path}: cannot write content artifact: {error}";
/// Error template when a content artifact cannot be read back.
pub const OP_LOG_CONTENT_READ_MESSAGE: &str = "{path}: cannot read content artifact: {error}";
/// Error template when stored content does not match its address.
pub const OP_LOG_CONTENT_CONFLICT_MESSAGE: &str =
    "{path}: stored content does not match its content address";

/// Error when the final op log line has no terminating newline.
pub const OP_LOG_UNTERMINATED_LINE_MESSAGE: &str = "unterminated final line";
/// Error template when an op log entry carries an unrecognized field.
pub const OP_LOG_UNKNOWN_FIELD_MESSAGE: &str = "op log entry field `{field}` is not recognized";

/// Fields every op log entry carries, in stored order.
pub const OP_LOG_ENTRY_FIELDS: [&str; 10] = [
    OP_LOG_SEQUENCE_KEY,
    OP_LOG_PREVIOUS_HASH_KEY,
    OP_LOG_HASH_KEY,
    OP_LOG_TIMESTAMP_KEY,
    ACTOR_KEY,
    OP_LOG_OPERATION_KEY,
    OP_LOG_PLAN_ID_KEY,
    OP_LOG_REFERENCE_KEY,
    OP_LOG_RESULT_KEY,
    DETAIL_KEY,
];

/// Path of the service health endpoint.
pub const SERVE_HEALTH_PATH: &str = "/health";
/// Path of the declared topology endpoint.
pub const SERVE_TOPOLOGY_PATH: &str = "/topology";
/// Path of the declared config validation endpoint.
pub const SERVE_VALIDATE_PATH: &str = "/validate";
/// JSON field name of a health response status.
pub const SERVE_STATUS_KEY: &str = "status";
/// JSON field name of a validate response validity flag.
pub const SERVE_VALID_KEY: &str = "valid";
/// Health response status value.
pub const SERVE_OK_VALUE: &str = "ok";
/// Error message of an unauthenticated serve request.
pub const SERVE_UNAUTHORIZED_MESSAGE: &str = "unauthorized";
/// Error message of an unknown serve route.
pub const SERVE_NOT_FOUND_MESSAGE: &str = "not found";
/// Error message of a known serve route called with another method.
pub const SERVE_METHOD_NOT_ALLOWED_MESSAGE: &str = "method not allowed";
/// Error message of a malformed serve HTTP request.
pub const SERVE_BAD_REQUEST_MESSAGE: &str = "bad request";
/// Error message of a serve response that cannot be serialized.
pub const SERVE_INTERNAL_ERROR_MESSAGE: &str = "internal error";
/// HTTP status of a successful response.
pub const HTTP_OK_STATUS: u16 = 200;
/// HTTP status of an unauthenticated serve request.
pub const SERVE_HTTP_UNAUTHORIZED: u16 = 401;
/// HTTP status of an unknown serve route.
pub const SERVE_HTTP_NOT_FOUND: u16 = 404;
/// HTTP status of a known serve route called with another method.
pub const SERVE_HTTP_METHOD_NOT_ALLOWED: u16 = 405;
/// HTTP status of an unserializable serve response.
pub const SERVE_HTTP_INTERNAL_ERROR: u16 = 500;
/// Reason phrase of HTTP 200.
pub const SERVE_REASON_OK: &str = "OK";
/// Reason phrase of HTTP 400.
pub const SERVE_REASON_BAD_REQUEST: &str = "Bad Request";
/// Reason phrase of HTTP 401.
pub const SERVE_REASON_UNAUTHORIZED: &str = "Unauthorized";
/// Reason phrase of HTTP 404.
pub const SERVE_REASON_NOT_FOUND: &str = "Not Found";
/// Reason phrase of HTTP 405.
pub const SERVE_REASON_METHOD_NOT_ALLOWED: &str = "Method Not Allowed";
/// Reason phrase of HTTP 500.
pub const SERVE_REASON_INTERNAL_ERROR: &str = "Internal Server Error";
/// Reason phrase of any other HTTP status.
pub const SERVE_REASON_UNKNOWN: &str = "Unknown";
/// HTTP version token of serve responses.
pub const SERVE_HTTP_VERSION: &str = "HTTP/1.1";
/// Line ending of serve HTTP wire text.
pub const SERVE_CRLF: &str = "\r\n";
/// Byte sequence ending the serve request header block.
pub const SERVE_HEADER_TERMINATOR: &[u8] = b"\r\n\r\n";
/// Name of the serve response content-length header.
pub const SERVE_CONTENT_LENGTH_HEADER: &str = "Content-Length";
/// Lowercase name of the serve request content-length header.
pub const SERVE_CONTENT_LENGTH_HEADER_NAME: &str = "content-length";
/// Name of the serve response connection header.
pub const SERVE_CONNECTION_HEADER: &str = "Connection";
/// Value asking the client to close the serve connection.
pub const SERVE_CONNECTION_CLOSE_VALUE: &str = "close";
/// Bytes read per serve socket read.
pub const SERVE_SOCKET_READ_CHUNK_BYTES: usize = 4096;
/// Largest serve request header block accepted.
pub const SERVE_MAX_REQUEST_HEADER_BYTES: usize = 65536;
/// Largest serve request body accepted.
pub const SERVE_MAX_REQUEST_BODY_BYTES: usize = 1048576;
/// Error template when the serve listener cannot bind.
pub const SERVE_BIND_MESSAGE: &str = "{address}: cannot bind serve listener: {error}";

/// Separator between a serve request path and its query string.
pub const SERVE_QUERY_SEPARATOR: &str = "?";
/// Separator between serve request query parameters.
pub const SERVE_QUERY_PARAMETER_SEPARATOR: &str = "&";
/// Separator between a serve request query parameter name and value.
pub const SERVE_QUERY_ASSIGNMENT: &str = "=";

/// HTTP version token of HTTP/1.0 serve requests.
pub const SERVE_HTTP_VERSION_10: &str = "HTTP/1.0";
/// Lowercase name of the serve request transfer-encoding header.
pub const SERVE_TRANSFER_ENCODING_HEADER_NAME: &str = "transfer-encoding";
/// Error template when the serve listener cannot accept a connection.
pub const SERVE_ACCEPT_MESSAGE: &str = "cannot accept serve connections: {error}";
/// Error reported when the serve server thread cannot be joined.
pub const SERVE_THREAD_FAILED_MESSAGE: &str = "cannot join serve server thread";
/// Milliseconds a finished serve connection drains leftover input.
pub const SERVE_DRAIN_TIMEOUT_MILLIS: u64 = 250;
/// Milliseconds the serve listener waits between accept polls.
pub const SERVE_ACCEPT_POLL_MILLIS: u64 = 10;

/// Git `clone` subcommand.
pub const GIT_CLONE_ARG: &str = "clone";
/// Git `fetch` subcommand.
pub const GIT_FETCH_ARG: &str = "fetch";
/// Git `worktree` subcommand.
pub const GIT_WORKTREE_ARG: &str = "worktree";
/// Git `add` subcommand (also the worktree add subcommand).
pub const GIT_ADD_ARG: &str = "add";
/// Git `remove` subcommand (also the worktree remove subcommand).
pub const GIT_REMOVE_ARG: &str = "remove";
/// Git `prune` subcommand (also the worktree prune subcommand).
pub const GIT_PRUNE_ARG: &str = "prune";
/// Git `init` subcommand.
pub const GIT_INIT_ARG: &str = "init";
/// Git `commit` subcommand.
pub const GIT_COMMIT_ARG: &str = "commit";
/// Git `-m` message flag.
pub const GIT_MESSAGE_ARG: &str = "-m";
/// Git `-c` configuration flag.
pub const GIT_CONFIG_FLAG: &str = "-c";
/// Git `-C` directory flag.
pub const GIT_CWD_ARG: &str = "-C";
/// Git `--force` flag.
pub const GIT_FORCE_FLAG: &str = "--force";
/// Git `--all` flag.
pub const GIT_ALL_FLAG: &str = "--all";
/// Git `--prune` flag.
pub const GIT_PRUNE_FLAG: &str = "--prune";
/// Git `--verify` flag.
pub const GIT_VERIFY_FLAG: &str = "--verify";
/// Git `--detach` flag.
pub const GIT_DETACH_FLAG: &str = "--detach";
/// Suffix resolving a reference to its commit id.
pub const GIT_COMMIT_SUFFIX: &str = "^{commit}";
/// Default remote name of a cloned repository.
pub const GIT_DEFAULT_REMOTE: &str = "origin";
/// Marker entry of a git repository directory.
pub const GIT_REPOSITORY_MARKER: &str = ".git";
/// Git user name configuration key.
pub const GIT_USER_NAME_KEY: &str = "user.name";
/// Git user email configuration key.
pub const GIT_USER_EMAIL_KEY: &str = "user.email";
/// Seconds a git clone may take in the service.
pub const GIT_CLONE_TIMEOUT_SECONDS: u64 = 300;
/// Seconds a git fetch or checkout may take in the service.
pub const GIT_SYNC_TIMEOUT_SECONDS: u64 = 120;
/// Placeholder of a git reference in a templated message.
pub const REFERENCE_PLACEHOLDER: &str = "{reference}";
/// Error message of an invalid git reference.
pub const GIT_SYNC_INVALID_REFERENCE_MESSAGE: &str = "invalid git reference `{reference}`";
/// Error template when cloning the instance repository fails.
pub const GIT_SYNC_CLONE_FAILED_MESSAGE: &str = "cannot clone repository `{path}`: {detail}";
/// Error template when fetching the instance repository fails.
pub const GIT_SYNC_FETCH_FAILED_MESSAGE: &str = "cannot fetch repository `{path}`: {detail}";
/// Error template when resolving a git reference fails.
pub const GIT_SYNC_RESOLVE_FAILED_MESSAGE: &str =
    "cannot resolve reference `{reference}`: {detail}";
/// Error template when checking out a git reference fails.
pub const GIT_SYNC_CHECKOUT_FAILED_MESSAGE: &str =
    "cannot check out reference `{reference}`: {detail}";
/// Error template when preparing a checkout destination fails.
pub const GIT_SYNC_PREPARE_FAILED_MESSAGE: &str =
    "cannot prepare checkout directory `{path}`: {detail}";

/// Path of the Otti graph read endpoint.
pub const OTTI_GRAPH_PATH: &str = "/v1/graph";
/// Node kind reported for managed containers.
pub const GRAPH_NODE_KIND_CONTAINER: &str = "container";
/// Node state of a running node.
pub const GRAPH_NODE_STATE_ALIVE: &str = "alive";
/// Node state of a node reported not running.
pub const GRAPH_NODE_STATE_STOPPED: &str = "stopped";
/// Error template when the Otti graph request cannot be sent.
pub const DRIFT_GRAPH_FETCH_FAILED_MESSAGE: &str = "cannot fetch Otti graph at `{path}`: {detail}";
/// Error template when the Otti graph endpoint answers with an error status.
pub const DRIFT_GRAPH_STATUS_FAILED_MESSAGE: &str =
    "cannot fetch Otti graph at `{path}`: HTTP {status}";
/// Error template when the Otti graph body cannot be parsed.
pub const DRIFT_GRAPH_PARSE_FAILED_MESSAGE: &str =
    "cannot parse Otti graph from `{path}`: {detail}";
/// Path of the declared-versus-live status endpoint.
pub const SERVE_STATUS_PATH: &str = "/status";
/// Path of the reference-versus-reference diff endpoint.
pub const SERVE_DIFF_PATH: &str = "/diff";
/// JSON key of the declared target labels in the status response.
pub const SERVE_DECLARED_KEY: &str = "declared";
/// JSON key of the applied target labels in the status response.
pub const SERVE_APPLIED_KEY: &str = "applied";
/// JSON key of declared labels not yet applied in the status response.
pub const SERVE_PENDING_KEY: &str = "pending";
/// JSON key of applied labels no longer declared in the status response.
pub const SERVE_ORPHANED_KEY: &str = "orphaned";
/// JSON key of labels with a live node in the status response.
pub const SERVE_ALIVE_KEY: &str = "alive";
/// JSON key of labels with a stopped node in the status response.
pub const SERVE_STOPPED_KEY: &str = "stopped";
/// JSON key of the Otti reachability flag in the status response.
pub const SERVE_OTTI_AVAILABLE_KEY: &str = "otti_available";
/// JSON key and query parameter of the source reference in the diff response.
pub const SERVE_FROM_KEY: &str = "from";
/// JSON key and query parameter of the target reference in the diff response.
pub const SERVE_TO_KEY: &str = "to";
/// JSON key of the changed output paths in the diff response.
pub const SERVE_CHANGED_FILES_KEY: &str = "changed_files";
/// JSON key of the unified diff text in the diff response.
pub const SERVE_DIFF_KEY: &str = "diff";
/// Error message when the diff endpoint lacks from or to parameters.
pub const SERVE_DIFF_PARAMETERS_MESSAGE: &str = "diff requires from and to query parameters";
/// Error template when a checkout holds no instance configuration.
pub const SERVE_DIFF_NO_INSTANCE_MESSAGE: &str =
    "checkout `{path}` has no instance.yaml in a config subdirectory or at its root";
/// Subdirectory holding the instance configuration in a checkout.
pub const SERVE_CONFIG_DIRECTORY_NAME: &str = "config";
/// State subdirectory holding per-commit checkouts.
pub const SERVE_CHECKOUTS_DIRECTORY_NAME: &str = "checkouts";
/// Offset of hexadecimal letter digits (`a`/`A` = 10) in digit values.
pub const JSON_HEX_LETTER_OFFSET: u32 = 10;
/// Git subcommand reading the working tree status.
pub const GIT_STATUS_ARG: &str = "status";
/// Git flag rendering status as stable machine-readable lines.
pub const GIT_PORCELAIN_FLAG: &str = "--porcelain";
/// JSON key of the human id of one graph node document.
pub const GRAPH_NODE_PUBLIC_ID_KEY: &str = "public_id";
/// JSON key of the liveness state of one graph node document.
pub const GRAPH_NODE_STATE_KEY: &str = "state";
/// HTTP status of a response without a body.
pub const HTTP_NO_CONTENT_STATUS: u16 = 204;
/// Path prefix of the repository endpoints of the git host API.
pub const WORKFLOW_API_REPOSITORIES_PREFIX: &str = "/repos/";
/// Path segment of the workflow endpoints below one repository.
pub const WORKFLOW_API_WORKFLOWS_PATH: &str = "/actions/workflows/";
/// Path suffix dispatching one workflow.
pub const WORKFLOW_API_DISPATCHES_SUFFIX: &str = "/dispatches";
/// Path suffix listing the runs of one workflow.
pub const WORKFLOW_API_RUNS_SUFFIX: &str = "/runs";
/// Path prefix of the single-run endpoint below one repository.
pub const WORKFLOW_API_RUN_PREFIX: &str = "/actions/runs/";
/// JSON key of the reference of one workflow dispatch request.
pub const WORKFLOW_DISPATCH_REF_KEY: &str = "ref";
/// JSON key of the inputs of one workflow dispatch request.
pub const WORKFLOW_DISPATCH_INPUTS_KEY: &str = "inputs";
/// JSON key of the run list of one workflow runs document.
pub const WORKFLOW_RUNS_KEY: &str = "workflow_runs";
/// JSON key of the conclusion of one workflow run document.
pub const WORKFLOW_RUN_CONCLUSION_KEY: &str = "conclusion";
/// JSON key of the plan id dispatch input.
pub const WORKFLOW_INPUT_PROJECTS_KEY: &str = "projects";
/// JSON key of the base reference dispatch input.
pub const WORKFLOW_INPUT_BASE_REFERENCE_KEY: &str = "base_reference";
/// JSON key of the dry-run dispatch input.
pub const WORKFLOW_INPUT_DRY_RUN_KEY: &str = "dry_run";
/// JSON key of the data disposition dispatch input.
pub const WORKFLOW_INPUT_DATA_DISPOSITION_KEY: &str = "data_disposition";
/// JSON key of the ingress group dispatch input.
pub const WORKFLOW_INPUT_INGRESS_KEY: &str = "ingress";
/// Run status word of a run accepted but not started yet.
pub const WORKFLOW_RUN_STATUS_QUEUED: &str = "queued";
/// Run status word of a run waiting on approval or capacity.
pub const WORKFLOW_RUN_STATUS_PENDING: &str = "pending";
/// Run status word of a run requested but not scheduled.
pub const WORKFLOW_RUN_STATUS_REQUESTED: &str = "requested";
/// Run status word of a run waiting before its first job.
pub const WORKFLOW_RUN_STATUS_WAITING: &str = "waiting";
/// Run status word of a run executing on a runner.
pub const WORKFLOW_RUN_STATUS_IN_PROGRESS: &str = "in_progress";
/// Run status word of a run that reached its conclusion.
pub const WORKFLOW_RUN_STATUS_COMPLETED: &str = "completed";
/// Run conclusion word of a successful run.
pub const WORKFLOW_RUN_CONCLUSION_SUCCESS: &str = "success";
/// Run conclusion word of a failed run.
pub const WORKFLOW_RUN_CONCLUSION_FAILURE: &str = "failure";
/// Run conclusion word of a cancelled run.
pub const WORKFLOW_RUN_CONCLUSION_CANCELLED: &str = "cancelled";
/// Run conclusion word of a run skipped by its conditions.
pub const WORKFLOW_RUN_CONCLUSION_SKIPPED: &str = "skipped";
/// Message placeholder of the workflow name in workflow errors.
pub const WORKFLOW_PLACEHOLDER: &str = "{workflow}";
/// Message placeholder of the repository in workflow errors.
pub const REPOSITORY_PLACEHOLDER: &str = "{repository}";
/// Message placeholder of the run conclusion in workflow errors.
pub const CONCLUSION_PLACEHOLDER: &str = "{conclusion}";
/// Error template when the configured repository is not `owner/repository`.
pub const WORKFLOW_INVALID_REPOSITORY_MESSAGE: &str = "invalid workflow repository `{repository}`";
/// Error template when a workflow dispatch request cannot be sent.
pub const WORKFLOW_DISPATCH_FAILED_MESSAGE: &str =
    "cannot dispatch workflow `{workflow}` at `{path}`: {detail}";
/// Error template when a workflow dispatch answers with an error status.
pub const WORKFLOW_DISPATCH_STATUS_FAILED_MESSAGE: &str =
    "cannot dispatch workflow `{workflow}` at `{path}`: HTTP {status}";
/// Error template when the runs list request cannot be sent.
pub const WORKFLOW_RUNS_LIST_FAILED_MESSAGE: &str =
    "cannot list workflow runs at `{path}`: {detail}";
/// Error template when a workflow request answers with an error status.
pub const WORKFLOW_REQUEST_STATUS_FAILED_MESSAGE: &str =
    "workflow request at `{path}` failed: HTTP {status}";
/// Error template when the runs list body cannot be parsed.
pub const WORKFLOW_RUNS_PARSE_FAILED_MESSAGE: &str =
    "cannot parse workflow runs from `{path}`: {detail}";
/// Error template when a dispatch created no new run.
pub const WORKFLOW_RUN_NOT_CREATED_MESSAGE: &str =
    "dispatch of workflow `{workflow}` created no run at `{path}`";
/// Error template when one run cannot be fetched.
pub const WORKFLOW_RUN_STATUS_FAILED_MESSAGE: &str =
    "cannot fetch workflow run at `{path}`: {detail}";
/// Error template when one run body cannot be parsed.
pub const WORKFLOW_RUN_PARSE_FAILED_MESSAGE: &str =
    "cannot parse workflow run from `{path}`: {detail}";
/// Error template when one run reports an unrecognized status.
pub const WORKFLOW_RUN_UNKNOWN_STATUS_MESSAGE: &str =
    "unknown workflow run status `{status}` with conclusion `{conclusion}` at `{path}`";
/// Message placeholder of a counted quantity in workflow errors.
pub const COUNT_PLACEHOLDER: &str = "{count}";
/// Error template when one dispatch created several new runs.
pub const WORKFLOW_RUN_AMBIGUOUS_MESSAGE: &str = "dispatch of workflow `{workflow}` created {count} new runs at `{path}`; cannot correlate the dispatched run";
/// HTTP status of a request accepted for asynchronous processing.
pub const HTTP_ACCEPTED_STATUS: u16 = 202;
/// HTTP status of a failed upstream call.
pub const HTTP_BAD_GATEWAY_STATUS: u16 = 502;
/// HTTP status of a service that is not configured to serve the request.
pub const HTTP_SERVICE_UNAVAILABLE_STATUS: u16 = 503;
/// Reason phrase of an accepted response.
pub const SERVE_REASON_ACCEPTED: &str = "Accepted";
/// Reason phrase of a conflict response.
pub const SERVE_REASON_CONFLICT: &str = "Conflict";
/// Reason phrase of a bad-gateway response.
pub const SERVE_REASON_BAD_GATEWAY: &str = "Bad Gateway";
/// Reason phrase of a service-unavailable response.
pub const SERVE_REASON_SERVICE_UNAVAILABLE: &str = "Service Unavailable";
/// Path of the plan-bound apply endpoint.
pub const SERVE_APPLY_PATH: &str = "/apply";
/// JSON key of the target selection of an apply request.
pub const SERVE_SELECTION_KEY: &str = "selection";
/// JSON key of the removal labels of an apply plan.
pub const SERVE_REMOVALS_KEY: &str = "removals";
/// JSON key of the workflow run id of an apply response.
pub const SERVE_RUN_ID_KEY: &str = "run_id";
/// JSON key of the missing decision of a decision-required response.
pub const SERVE_DECISION_KEY: &str = "decision";
/// Error code word of a decision-required response.
pub const SERVE_DECISION_REQUIRED_CODE: &str = "decision_required";
/// Op log result word of an accepted apply.
pub const SERVE_RESULT_ACCEPTED: &str = "accepted";
/// Op log result word of a dispatched apply.
pub const SERVE_RESULT_DISPATCHED: &str = "dispatched";
/// Op log result word of a succeeded apply.
pub const SERVE_RESULT_SUCCEEDED: &str = "succeeded";
/// Op log result word of a failed apply.
pub const SERVE_RESULT_FAILED: &str = "failed";
/// Error template when an apply request body cannot be parsed.
pub const SERVE_APPLY_INVALID_BODY_MESSAGE: &str = "invalid apply request body: {detail}";
/// Error detail when an apply selection has the wrong shape.
pub const SERVE_APPLY_INVALID_SELECTION_DETAIL: &str =
    "selection fields must be arrays of strings, booleans or a string";
/// Error detail when an apply data disposition is not retain or purge.
pub const SERVE_APPLY_INVALID_DISPOSITION_DETAIL: &str = "data_disposition must be retain or purge";
/// Error template when a presented plan id does not match the current plan.
pub const SERVE_APPLY_PLAN_MISMATCH_MESSAGE: &str =
    "plan_id does not match the current plan: expected `{expected}`, got `{actual}`";
/// Error message when no workflow dispatcher is configured.
pub const SERVE_APPLY_DISPATCHER_MISSING_MESSAGE: &str = "workflow dispatcher is not configured";
/// Error message when no deploy workflow is configured.
pub const SERVE_APPLY_WORKFLOW_MISSING_MESSAGE: &str = "deploy workflow is not configured";
/// Default poll interval of background run polling, in seconds.
pub const SERVE_DEFAULT_POLL_INTERVAL_SECONDS: u64 = 10;
/// Maximum polls of background run polling before the run is failed.
pub const SERVE_POLL_MAXIMUM_ATTEMPTS: u64 = 360;
/// Seconds of one day for timestamp formatting.
pub const SERVE_TIMESTAMP_SECONDS_PER_DAY: u64 = 86400;
/// Seconds of one hour for timestamp formatting.
pub const SERVE_TIMESTAMP_SECONDS_PER_HOUR: u64 = 3600;
/// Seconds of one minute for timestamp formatting.
pub const SERVE_TIMESTAMP_SECONDS_PER_MINUTE: u64 = 60;
/// Days shifted by the civil calendar conversion epoch.
pub const SERVE_TIMESTAMP_EPOCH_SHIFT_DAYS: u64 = 719468;
/// Days of one 400-year civil calendar era.
pub const SERVE_TIMESTAMP_ERA_DAYS: u64 = 146097;
/// Years of one 400-year civil calendar era.
pub const SERVE_TIMESTAMP_YEARS_PER_ERA: u64 = 400;
/// Days of one 100-year civil calendar span within an era.
pub const SERVE_TIMESTAMP_CENTURY_DAYS: u64 = 36524;
/// Days of one 4-year civil calendar span within an era.
pub const SERVE_TIMESTAMP_QUADRENNIUM_DAYS: u64 = 1460;
/// Days of one civil calendar year for the era year-of-era computation.
pub const SERVE_TIMESTAMP_YEAR_DAYS: u64 = 365;
/// Days matched by one 153-day five-month civil calendar block.
pub const SERVE_TIMESTAMP_MONTH_BLOCK_DAYS: u64 = 153;
/// Separator of the date and time fields of a timestamp.
pub const SERVE_TIMESTAMP_DATE_TIME_SEPARATOR: &str = "T";
/// Separator of the fields of a timestamp date.
pub const SERVE_TIMESTAMP_DATE_SEPARATOR: &str = "-";
/// Separator of the fields of a timestamp time.
pub const SERVE_TIMESTAMP_TIME_SEPARATOR: &str = ":";
/// Suffix of a UTC timestamp.
pub const SERVE_TIMESTAMP_UTC_SUFFIX: &str = "Z";
/// JSON key of the all-workloads flag of an apply selection.
pub const SERVE_APPLY_ALL_WORKLOADS_KEY: &str = "all_workloads";
/// JSON key of the excluded projects of an apply selection.
pub const SERVE_APPLY_EXCLUDE_PROJECTS_KEY: &str = "exclude_projects";
/// JSON key of the manual-workload flag of an apply selection.
pub const SERVE_APPLY_INCLUDE_MANUAL_KEY: &str = "include_manual";
/// Error detail when an apply plan id is not a string.
pub const SERVE_APPLY_INVALID_PLAN_ID_DETAIL: &str = "plan_id must be a string";
/// Error detail when an apply request body is not a JSON object.
pub const SERVE_APPLY_INVALID_BODY_SHAPE_DETAIL: &str = "apply request body must be a JSON object";
/// HTTP status of a request understood but refusing a missing decision.
pub const HTTP_UNPROCESSABLE_ENTITY_STATUS: u16 = 422;
/// Reason phrase of an unprocessable-entity response.
pub const SERVE_REASON_UNPROCESSABLE_ENTITY: &str = "Unprocessable Entity";
/// Error when an apply executes while another apply owns the lifecycle.
pub const SERVE_APPLY_IN_PROGRESS_MESSAGE: &str = "an apply is already in progress";
/// Message naming a post-dispatch op log append failure.
pub const SERVE_OP_LOG_RECORD_FAILED_MESSAGE: &str = "cannot record outcome in op log: {error}";
/// Months in one five-month block of the civil calendar conversion.
pub const SERVE_TIMESTAMP_MONTH_BLOCK_MONTHS: u64 = 5;
/// Offset of the month-block step of the civil calendar conversion.
pub const SERVE_TIMESTAMP_MONTH_BLOCK_OFFSET: u64 = 2;
/// Years of one leap cycle in the civil calendar conversion.
pub const SERVE_TIMESTAMP_LEAP_CYCLE_YEARS: u64 = 4;
/// Years of one century in the civil calendar conversion.
pub const SERVE_TIMESTAMP_CENTURY_YEARS: u64 = 100;
/// Months from a March-based month prime past December to January.
pub const SERVE_TIMESTAMP_MONTH_PRIME_YEAR_END_OFFSET: u64 = 9;
/// Months from a March-based month prime to its calendar month.
pub const SERVE_TIMESTAMP_MONTH_PRIME_OFFSET: u64 = 3;
/// HTTP status of a conditional request whose watched revision is current.
pub const HTTP_NOT_MODIFIED_STATUS: u16 = 304;
/// Request header carrying the watched graph revision etag.
pub const HTTP_IF_NONE_MATCH_HEADER: &str = "If-None-Match";
/// Response header name of the current graph revision etag, lowercased.
pub const HTTP_ETAG_HEADER_NAME: &str = "etag";
/// JSON key of the revision of one graph document.
pub const GRAPH_REVISION_KEY: &str = "revision";
/// JSON key of the nodes of one graph document.
pub const GRAPH_NODES_KEY: &str = "nodes";
/// Path of the report-only drift sweep endpoint.
pub const SERVE_DRIFT_PATH: &str = "/drift";
/// JSON key of the missing labels of a drift report.
pub const SERVE_MISSING_KEY: &str = "missing";
/// Op log operation name of a detected drift change.
pub const SERVE_DRIFT_OPERATION: &str = "drift";
/// Op log result word of a detected drift change.
pub const SERVE_DRIFT_RESULT_DETECTED: &str = "detected";
/// Seconds between background graph watch polls.
pub const SERVE_DRIFT_WATCH_INTERVAL_SECONDS: u64 = 45;
/// File name of the op log inside the serve state directory.
pub const OP_LOG_FILENAME: &str = "ops.jsonl";
/// Subcommand running the declared-infra HTTP service.
pub const SERVE_COMMAND: &str = "serve";
/// Default bind address of the serve listener (loopback only).
pub const SERVE_DEFAULT_BIND_ADDRESS: &str = "127.0.0.1:8080";
/// Default reference the serve endpoints attribute operations to.
pub const SERVE_DEFAULT_REFERENCE: &str = "main";
/// Flag naming the serve listener bind address.
pub const SERVE_BIND_ADDRESS_FLAG: &str = "bind-address";
/// Flag naming the serve state directory.
pub const SERVE_STATE_DIRECTORY_FLAG: &str = "state-directory";
/// Flag naming the local checkout directory of the instance repository.
pub const SERVE_REPOSITORY_DIRECTORY_FLAG: &str = "repository-directory";
/// Flag naming the remote url of the instance repository.
pub const SERVE_REMOTE_URL_FLAG: &str = "remote-url";
/// Flag naming the reference the serve endpoints attribute operations to.
pub const SERVE_REFERENCE_FLAG: &str = "reference";
/// Flag carrying the read-scope service bearer token.
pub const SERVE_READ_TOKEN_FLAG: &str = "read-token";
/// Flag carrying the write-scope service bearer token.
pub const SERVE_WRITE_TOKEN_FLAG: &str = "write-token";
/// Flag naming the deploy workflow dispatched for applies.
pub const SERVE_WORKFLOW_FLAG: &str = "workflow";
/// Flag naming the git host API base url of the workflow dispatcher.
pub const SERVE_WORKFLOW_BASE_URL_FLAG: &str = "workflow-base-url";
/// Flag naming the `owner/repository` of the workflow dispatcher.
pub const SERVE_WORKFLOW_REPOSITORY_FLAG: &str = "workflow-repository";
/// Flag carrying the workflow dispatcher token.
pub const SERVE_WORKFLOW_TOKEN_FLAG: &str = "workflow-token";
/// Flag enabling drift auto-reconcile sweeps.
pub const SERVE_AUTO_RECONCILE_FLAG: &str = "auto-reconcile";
/// Flag naming the seconds between background run polls.
pub const SERVE_POLL_INTERVAL_FLAG: &str = "poll-interval-seconds";
/// Flag naming the seconds between background drift watch polls.
pub const SERVE_DRIFT_WATCH_INTERVAL_FLAG: &str = "drift-watch-interval-seconds";
/// Environment variable carrying the read-scope service bearer token.
pub const SERVE_READ_TOKEN_ENV: &str = "OTTI_INFRA_READ_TOKEN";
/// Environment variable carrying the write-scope service bearer token.
pub const SERVE_WRITE_TOKEN_ENV: &str = "OTTI_INFRA_WRITE_TOKEN";
/// Environment variable carrying the workflow dispatcher token.
pub const SERVE_WORKFLOW_TOKEN_ENV: &str = "OTTI_INFRA_WORKFLOW_TOKEN";
/// Environment variable carrying the Otti read token.
pub const OTTI_READ_TOKEN_ENV: &str = "OTTI_READ_TOKEN";
/// Error when the serve write token is not supplied by flag or environment.
pub const SERVE_WRITE_TOKEN_REQUIRED_MESSAGE: &str =
    "serve write token is required: pass --write-token or set OTTI_INFRA_WRITE_TOKEN";
/// Error when a configured workflow lacks its dispatcher settings.
pub const SERVE_WORKFLOW_CONFIGURATION_MESSAGE: &str =
    "serve workflow requires --workflow-base-url, --workflow-repository and a workflow token";
/// Flag carrying the Otti read token.
pub const SERVE_OTTI_READ_TOKEN_FLAG: &str = "otti-read-token";
/// Flag carrying the Otti write token.
pub const SERVE_OTTI_WRITE_TOKEN_FLAG: &str = "otti-write-token";
