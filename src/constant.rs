//! Every fixed key, name and format of one instance config, defined once.

/// Error line prefix printed by the CLI, matching the Python engine.
pub const ERROR_PREFIX: &str = "ERROR:";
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
pub const ADDRESS_KEYS: [&str; 3] = ["public", "lan", "mesh"];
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
