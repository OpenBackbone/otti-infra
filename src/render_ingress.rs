//! Ingress render emitters: Caddy, Traefik, Authelia and Compose overrides.
//!
//! Ported from otti-platform `platform/render/render_ingress.py`
//! (Apache-2.0): same artifacts, same bytes, same errors.

use crate::config::{Config, get_route_documents};
use crate::constant as keys;
use crate::error::{ConfigError, OutputError, RenderError, fail};
use crate::render_emitters::{
    RenderedOutputs, address_value, build_templated_text, format_json_document, get_field_value,
    get_role_host, get_role_host_id, get_string_field, route_target_url, route_upstream,
    yaml_document_text,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Returns the Caddy directive that strips the gateway session cookie.
pub fn cookie_filter(session_cookie: &str, indent: &str) -> String {
    let escaped = regex::escape(session_cookie);
    build_templated_text(
        keys::COOKIE_FILTER_FORMAT,
        &[("{indent}", indent), ("{escaped}", &escaped)],
    )
}

/// Returns the Caddy `reverse_proxy` block lines for one upstream.
pub fn proxy_block(upstream: &str, indent: &str) -> Vec<String> {
    vec![
        build_templated_text(
            keys::CADDY_PROXY_OPEN_FORMAT,
            &[("{indent}", indent), ("{upstream}", upstream)],
        ),
        build_templated_text(
            keys::CADDY_STREAM_CLOSE_DELAY_FORMAT,
            &[("{indent}", indent)],
        ),
        build_templated_text(keys::CADDY_BLOCK_CLOSE_FORMAT, &[("{indent}", indent)]),
    ]
}

/// Builds the Caddy site block lines for one route.
pub fn caddy_site(config: &Config, route: &Value, upstream: &str) -> Vec<String> {
    let routes = get_routes_value(config);
    let session_cookie = get_string_field(&routes, keys::SESSION_COOKIE_KEY);
    let wildcard = get_bool_field(&routes, keys::WILDCARD_CERT_KEY);
    let hostname = get_string_field(route, keys::HOSTNAME_KEY);
    let mut lines = vec![
        build_templated_text(keys::CADDY_SITE_OPEN_FORMAT, &[("{hostname}", &hostname)]),
        format!("{}{}", keys::YAML_SNIPPET_INDENT, keys::HSTS_HEADER),
    ];
    if wildcard {
        lines.push(format!(
            "{}{}",
            keys::YAML_SNIPPET_INDENT,
            keys::WILDCARD_TLS_LINE
        ));
    }
    append_caddy_site_body(&mut lines, config, route, upstream, &session_cookie);
    lines.push("}".to_string());
    lines
}

/// Appends the access-policy body of one Caddy site block.
fn append_caddy_site_body(
    lines: &mut Vec<String>,
    _config: &Config,
    route: &Value,
    upstream: &str,
    session_cookie: &str,
) {
    let policy = get_string_field(route, keys::ACCESS_KEY);
    let paths = get_string_array(route, keys::MFA_BYPASS_PATHS_KEY);
    if policy == keys::ACCESS_BROWSER_MFA && !paths.is_empty() {
        append_caddy_mfa_bypass_body(lines, upstream, session_cookie, &paths);
        return;
    }
    if policy == keys::ACCESS_BROWSER_MFA {
        lines.extend([
            "    forward_auth 127.0.0.1:19091 {".to_string(),
            "        uri /api/authz/forward-auth".to_string(),
            "    }".to_string(),
        ]);
    }
    lines.push(cookie_filter(session_cookie, "    "));
    lines.extend(proxy_block(upstream, "    "));
}

/// Appends the MFA-bypass handle body of one Caddy site block.
fn append_caddy_mfa_bypass_body(
    lines: &mut Vec<String>,
    upstream: &str,
    session_cookie: &str,
    paths: &[String],
) {
    let joined = paths.join(" ");
    lines.extend([
        build_templated_text(keys::CADDY_MFA_BYPASS_FORMAT, &[("{paths}", &joined)]),
        "    handle @mfa_bypass {".to_string(),
        cookie_filter(session_cookie, "        "),
    ]);
    lines.extend(proxy_block(upstream, "        "));
    lines.extend([
        "    }".to_string(),
        "    handle {".to_string(),
        "        forward_auth 127.0.0.1:19091 {".to_string(),
        "            uri /api/authz/forward-auth".to_string(),
        "        }".to_string(),
        cookie_filter(session_cookie, "        "),
    ]);
    lines.extend(proxy_block(upstream, "        "));
    lines.push("    }".to_string());
}

/// Builds one Caddy zone block, with or without the wildcard TLS line.
pub fn caddy_zone_block(zone: &str, wildcard: bool) -> Vec<String> {
    let mut lines = vec![
        build_templated_text(keys::CADDY_ZONE_OPEN_FORMAT, &[("{zone}", zone)]),
        format!("{}{}", keys::YAML_SNIPPET_INDENT, keys::HSTS_HEADER),
    ];
    if wildcard {
        lines.push(format!(
            "{}{}",
            keys::YAML_SNIPPET_INDENT,
            keys::WILDCARD_TLS_LINE
        ));
    }
    lines.extend([
        "    respond \"Not found\" 404".to_string(),
        "    log {".to_string(),
        build_templated_text(keys::CADDY_ZONE_LOG_FORMAT, &[("{zone}", zone)]),
        "    }".to_string(),
        "}".to_string(),
    ]);
    lines
}

/// Builds the Caddy portal block for one zone.
pub fn caddy_portal_block(zone: &str, wildcard: bool) -> Vec<String> {
    let mut lines = vec![build_templated_text(
        keys::CADDY_PORTAL_OPEN_FORMAT,
        &[("{zone}", zone)],
    )];
    if wildcard {
        lines.push(format!(
            "{}{}",
            keys::YAML_SNIPPET_INDENT,
            keys::WILDCARD_TLS_LINE
        ));
    }
    lines.extend([
        "    reverse_proxy 127.0.0.1:19091".to_string(),
        "}".to_string(),
    ]);
    lines
}

/// Renders the Caddyfile for every configured route.
pub fn render_caddyfile(config: &Config) -> Result<String, ConfigError> {
    let routes = get_routes_value(config);
    let zone = get_string_field(&config.instance, keys::ZONE_KEY);
    let wildcard = get_bool_field(&routes, keys::WILDCARD_CERT_KEY);
    let mut parts: Vec<String> = Vec::new();
    if get_bool_field(&routes, keys::METRICS_KEY) {
        parts
            .push(["{", "    metrics {", "        per_host", "    }", "}"].join(keys::LINE_ENDING));
    }
    parts.push(caddy_zone_block(&zone, wildcard).join(keys::LINE_ENDING));
    for route in get_routes_documents(config) {
        let upstream = route_upstream(config, &route)?;
        parts.push(caddy_site(config, &route, &upstream).join(keys::LINE_ENDING));
    }
    if get_bool_field(&routes, keys::PORTAL_KEY) {
        parts.push(caddy_portal_block(&zone, wildcard).join(keys::LINE_ENDING));
    }
    let separator = format!("{}{}", keys::LINE_ENDING, keys::LINE_ENDING);
    Ok(format!(
        "{}{}{}{}",
        keys::RENDERED_COMMENT,
        keys::LINE_ENDING,
        parts.join(&separator),
        keys::LINE_ENDING
    ))
}

/// Returns the ingress-edge host's mesh address.
pub fn edge_mesh_ip(config: &Config) -> Result<String, ConfigError> {
    Ok(address_value(
        get_role_host(config, keys::ROLE_INGRESS_EDGE),
        keys::MESH_KEY,
    ))
}

/// Returns the ingress-routing host's mesh address.
pub fn routing_mesh_ip(config: &Config) -> Result<String, ConfigError> {
    Ok(address_value(
        get_role_host(config, keys::ROLE_INGRESS_ROUTING),
        keys::MESH_KEY,
    ))
}

/// Returns the fixed Traefik management route when one is configured.
pub fn traefik_management_route(config: &Config) -> Option<Value> {
    get_routes_documents(config)
        .iter()
        .find(|route| get_string_field(route, keys::VIA_KEY) == keys::VIA_TRAEFIK_MANAGEMENT)
        .cloned()
}

/// Renders the fixed Traefik edge listener configuration.
pub fn render_traefik_edge(config: &Config) -> Result<String, ConfigError> {
    let edge_ip = edge_mesh_ip(config)?;
    let document = build_object(vec![(
        "http",
        build_object(vec![(
            "middlewares",
            build_object(vec![(
                "public-edge",
                build_object(vec![(
                    "ipAllowList",
                    build_object(vec![(
                        "sourceRange",
                        Value::Array(vec![Value::String(build_templated_text(
                            keys::TRAEFIK_EDGE_SOURCE_RANGE_FORMAT,
                            &[("{edge_ip}", &edge_ip)],
                        ))]),
                    )]),
                )]),
            )]),
        )]),
    )]);
    yaml_document_text(&document)
}

/// Renders the Traefik dashboard route file, when configured.
pub fn render_traefik_dashboard(config: &Config) -> Result<Option<String>, ConfigError> {
    let Some(route) = traefik_management_route(config) else {
        return Ok(None);
    };
    let host = get_string_field(&route, keys::HOSTNAME_KEY);
    let rule = build_templated_text(keys::TRAEFIK_DASHBOARD_RULE_FORMAT, &[("{host}", &host)]);
    let document = build_object(vec![(
        "http",
        build_object(vec![(
            "routers",
            build_object(vec![(
                keys::TRAEFIK_MANAGEMENT_ROUTER,
                build_object(vec![
                    (
                        "entryPoints",
                        Value::Array(vec![Value::String("management".to_string())]),
                    ),
                    ("rule", Value::String(rule)),
                    ("service", Value::String("api@internal".to_string())),
                ]),
            )]),
        )]),
    )]);
    Ok(Some(yaml_document_text(&document)?))
}

/// Renders the Traefik Compose override, when configured.
pub fn render_traefik_compose_override(config: &Config) -> Result<Option<String>, ConfigError> {
    let Some(route) = traefik_management_route(config) else {
        return Ok(None);
    };
    let edge_host = get_role_host_id(config, keys::ROLE_INGRESS_EDGE);
    let via = build_templated_text(
        keys::TRAEFIK_VIA_FORMAT,
        &[
            ("{edge_host}", &edge_host),
            ("{caddy}", keys::CADDY_NODE),
            ("{authelia}", keys::AUTHELIA_NODE),
        ],
    );
    let document = build_object(vec![(
        "services",
        build_object(vec![(
            "traefik",
            build_object(vec![(
                "labels",
                build_object(vec![
                    (
                        "io.otti.route.traefik.host",
                        Value::String(get_string_field(&route, keys::HOSTNAME_KEY)),
                    ),
                    ("io.otti.route.traefik.via", Value::String(via)),
                    (
                        "io.otti.route.traefik.note",
                        Value::String(keys::TRAEFIK_ROUTE_NOTE.to_string()),
                    ),
                ]),
            )]),
        )]),
    )]);
    Ok(Some(yaml_document_text(&document)?))
}

/// Returns the routes rendered as fixed Traefik dynamic-config files.
pub fn fixed_traefik_routes(config: &Config) -> Vec<Value> {
    get_routes_documents(config)
        .iter()
        .filter(|route| {
            get_string_field(route, keys::VIA_KEY) == keys::VIA_TRAEFIK
                && !get_field_value(route, keys::TARGET_KEY).is_null()
        })
        .cloned()
        .collect()
}

/// Renders one fixed Traefik route file.
pub fn render_traefik_route(config: &Config, route: &Value) -> Result<String, ConfigError> {
    let host = get_string_field(route, keys::HOSTNAME_KEY);
    let url = route_target_url(config, route)?;
    let document = build_object(vec![(
        "http",
        build_object(vec![
            (
                "routers",
                build_object(vec![(
                    &host,
                    build_object(vec![
                        (
                            "rule",
                            Value::String(build_templated_text(
                                keys::TRAEFIK_HOST_RULE_FORMAT,
                                &[("{host}", &host)],
                            )),
                        ),
                        (
                            "entryPoints",
                            Value::Array(vec![Value::String("ingress".to_string())]),
                        ),
                        ("service", Value::String(host.clone())),
                    ]),
                )]),
            ),
            (
                "services",
                build_object(vec![(
                    &host,
                    build_object(vec![(
                        "loadBalancer",
                        build_object(vec![(
                            "servers",
                            Value::Array(vec![build_object(vec![("url", Value::String(url))])]),
                        )]),
                    )]),
                )]),
            ),
        ]),
    )]);
    yaml_document_text(&document)
}

/// Renders the Traefik `.env` file.
pub fn render_traefik_env(config: &Config) -> Result<String, ConfigError> {
    let routes = get_routes_value(config);
    let edge_host_id = get_role_host_id(config, keys::ROLE_INGRESS_EDGE);
    let routing_ip = routing_mesh_ip(config)?;
    let edge_ip = edge_mesh_ip(config)?;
    let mut lines = vec![
        keys::RENDERED_COMMENT.to_string(),
        build_templated_text(
            keys::INGRESS_BIND_IP_FORMAT,
            &[("{routing_ip}", &routing_ip)],
        ),
        build_templated_text(keys::INGRESS_EDGE_IP_FORMAT, &[("{edge_ip}", &edge_ip)]),
        build_templated_text(
            keys::INGRESS_EDGE_HOST_FORMAT,
            &[("{edge_host_id}", &edge_host_id)],
        ),
    ];
    if let Some(management) = traefik_management_route(config) {
        lines.push(build_templated_text(
            keys::TRAEFIK_HOST_ENV_FORMAT,
            &[("{host}", &get_string_field(&management, keys::HOSTNAME_KEY))],
        ));
    }
    lines.push(build_templated_text(
        keys::INGRESS_MANAGED_LABEL_FORMAT,
        &[(
            "{label}",
            &get_string_field(&routes, keys::TRAEFIK_LABEL_KEY),
        )],
    ));
    Ok(join_yaml_lines(&lines))
}

/// Builds Authelia subject criteria matching any one of the groups.
pub fn group_subjects(groups: &[String]) -> Vec<Vec<String>> {
    groups
        .iter()
        .map(|group| vec![format!("{}{}", keys::GROUP_SUBJECT_PREFIX, group)])
        .collect()
}

/// Names the group-scoped Authelia authorization policy for a client.
pub fn oidc_authorization_policy_name(client: &Value) -> String {
    build_templated_text(
        keys::OIDC_POLICY_NAME_FORMAT,
        &[("{client_id}", &get_string_field(client, keys::ID_KEY))],
    )
}

/// Builds deny-by-default OIDC policies restricted to each client's groups.
pub fn build_oidc_authorization_policies(clients: &[Value]) -> Value {
    let mut policies = Map::new();
    for client in clients {
        let groups = get_client_allow_groups(client);
        policies.insert(
            oidc_authorization_policy_name(client),
            build_object(vec![
                (
                    "default_policy",
                    Value::String(keys::POLICY_DENY.to_string()),
                ),
                (
                    "rules",
                    Value::Array(vec![build_object(vec![
                        ("policy", Value::String(keys::POLICY_TWO_FACTOR.to_string())),
                        ("subject", build_subjects_value(&groups)),
                    ])]),
                ),
            ]),
        );
    }
    Value::Object(policies)
}

/// Returns one client's allow groups, defaulting to the admin group.
fn get_client_allow_groups(client: &Value) -> Vec<String> {
    let groups = get_string_array(client, keys::ALLOW_GROUPS_KEY);
    match groups.is_empty() {
        true => vec![keys::ADMIN_GROUP.to_string()],
        false => groups,
    }
}

/// Builds the JSON value of Authelia subject criteria for groups.
fn build_subjects_value(groups: &[String]) -> Value {
    Value::Array(
        group_subjects(groups)
            .into_iter()
            .map(|subjects| {
                Value::Array(
                    subjects
                        .into_iter()
                        .map(Value::String)
                        .collect::<Vec<Value>>(),
                )
            })
            .collect(),
    )
}

/// Builds one Authelia OIDC client document.
pub fn build_oidc_client(
    client: &Value,
    route_by_name: &BTreeMap<String, Value>,
) -> Result<Value, ConfigError> {
    let route_name = get_string_field(client, keys::ROUTE_KEY);
    let route = route_by_name.get(route_name.as_str()).ok_or_else(|| {
        fail(build_templated_text(
            keys::MISSING_ROUTE_MESSAGE,
            &[("{}", &route_name)],
        ))
    })?;
    let host = get_string_field(route, keys::HOSTNAME_KEY);
    let client_id = get_string_field(client, keys::ID_KEY);
    let require_pkce = get_bool_field(client, keys::REQUIRE_PKCE_KEY);
    let mut entry = build_oidc_client_head(client, &client_id, require_pkce);
    append_oidc_client_tail(&mut entry, client, &host, &client_id);
    Ok(Value::Object(entry))
}

/// Builds the head fields of one Authelia OIDC client document.
fn build_oidc_client_head(
    client: &Value,
    client_id: &str,
    require_pkce: bool,
) -> Map<String, Value> {
    let mut entry = Map::new();
    entry.insert(
        "client_id".to_string(),
        Value::String(client_id.to_string()),
    );
    entry.insert(
        "client_name".to_string(),
        Value::String(get_string_field(client, keys::NAME_KEY)),
    );
    entry.insert(
        "client_secret".to_string(),
        get_field_value(client, keys::SECRET_HASH_KEY),
    );
    entry.insert("public".to_string(), Value::Bool(false));
    entry.insert(
        "authorization_policy".to_string(),
        Value::String(oidc_authorization_policy_name(client)),
    );
    entry.insert(
        keys::REQUIRE_PKCE_KEY.to_string(),
        Value::Bool(require_pkce),
    );
    if require_pkce {
        entry.insert(
            "pkce_challenge_method".to_string(),
            Value::String("S256".to_string()),
        );
    }
    entry
}

/// Appends the tail fields of one Authelia OIDC client document.
fn append_oidc_client_tail(
    entry: &mut Map<String, Value>,
    client: &Value,
    host: &str,
    client_id: &str,
) {
    let redirect_path = get_string_field(client, keys::REDIRECT_PATH_KEY);
    let tail = [
        (
            "redirect_uris",
            Value::Array(vec![Value::String(build_templated_text(
                keys::OIDC_REDIRECT_URI_FORMAT,
                &[("{host}", host), ("{redirect_path}", &redirect_path)],
            ))]),
        ),
        (
            "scopes",
            Value::Array(
                keys::OIDC_SCOPES
                    .iter()
                    .map(|scope| Value::String(scope.to_string()))
                    .collect(),
            ),
        ),
        (
            "response_types",
            Value::Array(vec![Value::String("code".to_string())]),
        ),
        (
            "grant_types",
            Value::Array(vec![Value::String("authorization_code".to_string())]),
        ),
        (
            "access_token_signed_response_alg",
            Value::String("none".to_string()),
        ),
        (
            "userinfo_signed_response_alg",
            Value::String("none".to_string()),
        ),
        (
            "token_endpoint_auth_method",
            Value::String("client_secret_basic".to_string()),
        ),
        ("claims_policy", Value::String(client_id.to_string())),
    ];
    for (key, value) in tail {
        entry.insert(key.to_string(), value);
    }
}

/// Builds the whole Authelia configuration document.
pub fn build_authelia_document(config: &Config) -> Result<Value, ConfigError> {
    let mut document = build_authelia_head(config);
    append_oidc_identity_providers(config, &mut document)?;
    Ok(Value::Object(document))
}

/// Builds the Authelia document fields before the OIDC provider section.
fn build_authelia_head(config: &Config) -> Map<String, Value> {
    let routes = get_routes_value(config);
    let zone = get_string_field(&config.instance, keys::ZONE_KEY);
    let mut document = Map::new();
    document.insert("server".to_string(), build_authelia_server());
    document.insert(
        "log".to_string(),
        build_object(vec![("level", Value::String("info".to_string()))]),
    );
    document.insert(
        "authentication_backend".to_string(),
        build_authelia_auth_backend(),
    );
    document.insert(
        "access_control".to_string(),
        build_object(vec![
            (
                "default_policy",
                Value::String(keys::POLICY_DENY.to_string()),
            ),
            ("rules", build_authelia_rules(config)),
        ]),
    );
    document.insert(
        "session".to_string(),
        build_authelia_session(&routes, &zone),
    );
    document.insert(
        "storage".to_string(),
        build_object(vec![(
            "local",
            build_object(vec![(
                "path",
                Value::String("/config/state/db.sqlite3".to_string()),
            )]),
        )]),
    );
    document.insert("notifier".to_string(), build_authelia_notifier(config));
    document.insert(
        "regulation".to_string(),
        build_object(vec![
            ("max_retries", Value::from(5)),
            ("find_time", Value::String("2m".to_string())),
            ("ban_time", Value::String("10m".to_string())),
        ]),
    );
    document
}

/// Builds the Authelia server section.
fn build_authelia_server() -> Value {
    build_object(vec![
        ("address", Value::String("tcp://0.0.0.0:9091/".to_string())),
        (
            "endpoints",
            build_object(vec![(
                "authz",
                build_object(vec![(
                    "forward-auth",
                    build_object(vec![
                        ("implementation", Value::String("ForwardAuth".to_string())),
                        (
                            "authn_strategies",
                            Value::Array(vec![build_object(vec![(
                                "name",
                                Value::String("CookieSession".to_string()),
                            )])]),
                        ),
                    ]),
                )]),
            )]),
        ),
    ])
}

/// Builds the Authelia authentication-backend section.
fn build_authelia_auth_backend() -> Value {
    build_object(vec![
        (
            "password_reset",
            build_object(vec![("disable", Value::Bool(true))]),
        ),
        (
            "file",
            build_object(vec![
                ("path", Value::String("/config/users.yml".to_string())),
                ("watch", Value::Bool(true)),
            ]),
        ),
    ])
}

/// Builds the Authelia session section.
fn build_authelia_session(routes: &Value, zone: &str) -> Value {
    build_object(vec![
        (
            "name",
            Value::String(get_string_field(routes, keys::SESSION_COOKIE_KEY)),
        ),
        (
            "redis",
            build_object(vec![(
                "host",
                Value::String("/run/redis/session.sock".to_string()),
            )]),
        ),
        (
            "cookies",
            Value::Array(vec![build_object(vec![
                ("domain", Value::String(zone.to_string())),
                (
                    "authelia_url",
                    Value::String(build_templated_text(
                        keys::AUTHELIA_URL_FORMAT,
                        &[("{zone}", zone)],
                    )),
                ),
                ("same_site", Value::String("lax".to_string())),
                ("expiration", Value::String("24h".to_string())),
                ("inactivity", Value::String("4h".to_string())),
                ("remember_me", Value::String("30d".to_string())),
            ])]),
        ),
    ])
}

/// Builds the Authelia notifier section from the optional SMTP settings.
fn build_authelia_notifier(config: &Config) -> Value {
    let smtp = get_field_value(&config.instance, keys::NOTIFIER_SMTP_KEY);
    let is_configured = smtp.as_object().is_some_and(|object| !object.is_empty());
    match is_configured {
        true => build_object(vec![(
            "smtp",
            build_object(vec![
                (keys::ADDRESS_KEY, get_field_value(&smtp, keys::ADDRESS_KEY)),
                (
                    keys::USERNAME_KEY,
                    get_field_value(&smtp, keys::USERNAME_KEY),
                ),
                (
                    keys::PASSWORD_KEY,
                    Value::String(keys::SMTP_PASSWORD_PLACEHOLDER.to_string()),
                ),
                (keys::SENDER_KEY, get_field_value(&smtp, keys::SENDER_KEY)),
            ]),
        )]),
        false => build_object(vec![(
            "filesystem",
            build_object(vec![(
                "filename",
                Value::String("/config/state/notifications.log".to_string()),
            )]),
        )]),
    }
}

/// Builds the Authelia access-control rules in Python order.
fn build_authelia_rules(config: &Config) -> Value {
    let mut rules: Vec<Value> = Vec::new();
    if let Some(management) = traefik_management_route(config) {
        let host = get_string_field(&management, keys::HOSTNAME_KEY);
        let owner = get_string_field(&config.instance, keys::OWNER_KEY);
        rules.push(build_object(vec![
            ("domain", Value::String(host.clone())),
            (
                "subject",
                Value::String(build_templated_text(
                    keys::USER_SUBJECT_FORMAT,
                    &[("{owner}", &owner)],
                )),
            ),
            ("policy", Value::String(keys::POLICY_TWO_FACTOR.to_string())),
        ]));
        rules.push(build_object(vec![
            ("domain", Value::String(host)),
            ("policy", Value::String(keys::POLICY_DENY.to_string())),
        ]));
    }
    for route in get_routes_documents(config) {
        append_authelia_route_rules(&mut rules, &route);
    }
    let zone = get_string_field(&config.instance, keys::ZONE_KEY);
    rules.push(build_object(vec![
        (
            "domain",
            Value::String(build_templated_text(
                keys::ZONE_WILDCARD_FORMAT,
                &[("{zone}", &zone)],
            )),
        ),
        (
            "subject",
            Value::String(format!(
                "{}{}",
                keys::GROUP_SUBJECT_PREFIX,
                keys::ADMIN_GROUP
            )),
        ),
        ("policy", Value::String(keys::POLICY_TWO_FACTOR.to_string())),
    ]));
    Value::Array(rules)
}

/// Appends the allow-group rules of one route, when it declares groups.
fn append_authelia_route_rules(rules: &mut Vec<Value>, route: &Value) {
    let allow_groups = get_string_array(route, keys::ALLOW_GROUPS_KEY);
    if allow_groups.is_empty() {
        return;
    }
    let host = get_string_field(route, keys::HOSTNAME_KEY);
    rules.push(build_object(vec![
        ("domain", Value::String(host.clone())),
        ("subject", build_subjects_value(&allow_groups)),
        ("policy", Value::String(keys::POLICY_TWO_FACTOR.to_string())),
    ]));
    rules.push(build_object(vec![
        ("domain", Value::String(host)),
        ("policy", Value::String(keys::POLICY_DENY.to_string())),
    ]));
}

/// Appends the OIDC identity-provider section, when clients are configured.
fn append_oidc_identity_providers(
    config: &Config,
    document: &mut Map<String, Value>,
) -> Result<(), ConfigError> {
    let routes = get_routes_value(config);
    let clients = routes
        .get(keys::OIDC_CLIENTS_KEY)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if clients.is_empty() {
        return Ok(());
    }
    let route_by_name = build_route_by_name(config);
    document.insert(
        "identity_providers".to_string(),
        build_object(vec![(
            "oidc",
            build_oidc_provider_document(&clients, &route_by_name)?,
        )]),
    );
    Ok(())
}

/// Maps route names to their route documents.
fn build_route_by_name(config: &Config) -> BTreeMap<String, Value> {
    let mut route_by_name = BTreeMap::new();
    for route in get_routes_documents(config) {
        let name = get_field_value(&route, keys::NAME_KEY);
        if let Some(name) = name.as_str() {
            route_by_name.insert(name.to_string(), route.clone());
        }
    }
    route_by_name
}

/// Builds the OIDC provider document for the configured clients.
fn build_oidc_provider_document(
    clients: &[Value],
    route_by_name: &BTreeMap<String, Value>,
) -> Result<Value, ConfigError> {
    let oidc_clients: Vec<Value> = clients
        .iter()
        .map(|client| build_oidc_client(client, route_by_name))
        .collect::<Result<Vec<Value>, ConfigError>>()?;
    Ok(build_object(vec![
        (keys::OIDC_LIFESPANS_KEY, build_oidc_lifespans()),
        (keys::OIDC_DEBUG_MESSAGES_KEY, Value::Bool(false)),
        (
            keys::OIDC_ENFORCE_PKCE_KEY,
            Value::String(keys::OIDC_ENFORCE_PKCE_MODE.to_string()),
        ),
        (keys::OIDC_JWKS_KEY, build_oidc_jwks()),
        (
            "authorization_policies",
            build_oidc_authorization_policies(clients),
        ),
        ("clients", Value::Array(oidc_clients)),
        ("claims_policies", build_claims_policies(clients)),
    ]))
}

/// Builds the OIDC token lifespans.
fn build_oidc_lifespans() -> Value {
    build_object(vec![
        (
            keys::OIDC_LIFESPAN_ACCESS_TOKEN_KEY,
            Value::String(keys::OIDC_TOKEN_LIFESPAN.to_string()),
        ),
        (
            keys::OIDC_LIFESPAN_AUTHORIZE_CODE_KEY,
            Value::String(keys::OIDC_AUTHORIZE_CODE_LIFESPAN.to_string()),
        ),
        (
            keys::OIDC_LIFESPAN_ID_TOKEN_KEY,
            Value::String(keys::OIDC_TOKEN_LIFESPAN.to_string()),
        ),
        (
            keys::OIDC_LIFESPAN_REFRESH_TOKEN_KEY,
            Value::String(keys::OIDC_REFRESH_TOKEN_LIFESPAN.to_string()),
        ),
    ])
}

/// Builds the OIDC JWKS entry list.
fn build_oidc_jwks() -> Value {
    Value::Array(vec![build_object(vec![
        (
            keys::OIDC_JWK_KEY_ID_FIELD_KEY,
            Value::String(keys::OIDC_JWK_KEY_ID.to_string()),
        ),
        (
            keys::OIDC_JWK_ALGORITHM_FIELD_KEY,
            Value::String(keys::OIDC_JWK_ALGORITHM.to_string()),
        ),
        (
            keys::OIDC_JWK_USE_FIELD_KEY,
            Value::String(keys::OIDC_JWK_USE.to_string()),
        ),
        (
            keys::OIDC_JWK_MATERIAL_FIELD_KEY,
            Value::String(keys::OIDC_JWK_PLACEHOLDER.to_string()),
        ),
    ])])
}

/// Builds the OIDC claims policies of the configured clients.
fn build_claims_policies(clients: &[Value]) -> Value {
    let mut policies = Map::new();
    for client in clients {
        let claims: Vec<Value> = keys::OIDC_CLAIM_NAMES
            .iter()
            .map(|claim| Value::String(claim.to_string()))
            .collect();
        policies.insert(
            get_string_field(client, keys::ID_KEY),
            build_object(vec![
                ("id_token", Value::Array(claims.clone())),
                ("access_token", Value::Array(claims)),
            ]),
        );
    }
    Value::Object(policies)
}

/// Renders the Authelia configuration YAML.
pub fn render_authelia_configuration(config: &Config) -> Result<String, ConfigError> {
    yaml_document_text(&build_authelia_document(config)?)
}

/// Lists the Compose projects that get a Traefik label override.
pub fn compose_projects(config: &Config) -> Vec<String> {
    let mut projects: Vec<String> = Vec::new();
    for route in get_routes_documents(config) {
        append_compose_project(&mut projects, &route);
    }
    projects.sort();
    projects.dedup();
    projects
}

/// Appends one route's Compose project, when it declares one.
fn append_compose_project(projects: &mut Vec<String>, route: &Value) {
    if let Some(compose) = route
        .get(keys::COMPOSE_KEY)
        .filter(|field| !field.is_null())
        && let Some(project) = compose.get(keys::PROJECT_KEY).and_then(Value::as_str)
        && !projects.iter().any(|existing| existing == project)
    {
        projects.push(project.to_string());
    }
}

/// Builds one project's Traefik Compose-override document.
pub fn build_compose_override(config: &Config, project: &str) -> Result<Value, ConfigError> {
    let routes = get_routes_value(config);
    let label_key = get_string_field(&routes, keys::TRAEFIK_LABEL_KEY);
    let mut services = Map::new();
    for route in get_routes_documents(config) {
        append_compose_override_service(&mut services, &route, project, &label_key);
    }
    Ok(build_object(vec![("services", Value::Object(services))]))
}

/// Appends one service's Traefik labels to a Compose override, when it matches.
fn append_compose_override_service(
    services: &mut Map<String, Value>,
    route: &Value,
    project: &str,
    label_key: &str,
) {
    let compose = match route
        .get(keys::COMPOSE_KEY)
        .filter(|field| !field.is_null())
    {
        Some(compose) => compose,
        None => return,
    };
    if get_string_field(compose, keys::PROJECT_KEY) != project {
        return;
    }
    services.insert(
        get_string_field(compose, keys::SERVICE_KEY),
        build_compose_override_service_value(route, compose, label_key),
    );
}

/// Builds one service's Traefik label override value.
fn build_compose_override_service_value(route: &Value, compose: &Value, label_key: &str) -> Value {
    let host = get_string_field(route, keys::HOSTNAME_KEY);
    let router = host.split('.').next().unwrap_or(&host).to_string();
    let port = get_field_value(compose, keys::PORT_KEY);
    build_object(vec![(
        "labels",
        build_object(vec![
            (label_key, Value::String("true".to_string())),
            ("traefik.enable", Value::String("true".to_string())),
            (
                &build_templated_text(
                    keys::TRAEFIK_ROUTER_RULE_LABEL_FORMAT,
                    &[("{router}", &router)],
                ),
                Value::String(build_templated_text(
                    keys::TRAEFIK_HOST_RULE_FORMAT,
                    &[("{host}", &host)],
                )),
            ),
            (
                &build_templated_text(
                    keys::TRAEFIK_ROUTER_ENTRYPOINTS_LABEL_FORMAT,
                    &[("{router}", &router)],
                ),
                Value::String("ingress".to_string()),
            ),
            (
                &build_templated_text(
                    keys::TRAEFIK_SERVICE_PORT_LABEL_FORMAT,
                    &[("{router}", &router)],
                ),
                Value::String(port.to_string()),
            ),
        ]),
    )])
}

/// Stores one ingress output, rejecting colliding paths.
pub fn add_ingress_output(
    outputs: &mut RenderedOutputs,
    relative_path: &str,
    text: &str,
) -> Result<(), OutputError> {
    if outputs.contains_key(relative_path) {
        return Err(OutputError::new(build_templated_text(
            keys::DUPLICATE_INGRESS_OUTPUT_MESSAGE,
            &[("{}", relative_path)],
        )));
    }
    outputs.insert(relative_path.to_string(), text.to_string());
    Ok(())
}

/// Renders every ingress artifact keyed by its relative path.
pub fn render_ingress_outputs(config: &Config) -> Result<RenderedOutputs, RenderError> {
    let mut outputs = RenderedOutputs::new();
    outputs.insert(
        keys::OUTPUT_INGRESS_CADDYFILE.to_string(),
        render_caddyfile(config)?,
    );
    outputs.insert(
        keys::OUTPUT_TRAEFIK_EDGE.to_string(),
        render_traefik_edge(config)?,
    );
    outputs.insert(
        keys::OUTPUT_TRAEFIK_ENV.to_string(),
        render_traefik_env(config)?,
    );
    outputs.insert(
        keys::OUTPUT_AUTHELIA_CONFIG.to_string(),
        render_authelia_configuration(config)?,
    );
    append_optional_ingress_outputs(config, &mut outputs)?;
    append_route_ingress_outputs(config, &mut outputs)?;
    append_compose_ingress_outputs(config, &mut outputs)?;
    Ok(outputs)
}

/// Appends the optional dashboard and Traefik override outputs.
fn append_optional_ingress_outputs(
    config: &Config,
    outputs: &mut RenderedOutputs,
) -> Result<(), RenderError> {
    if let Some(dashboard) = render_traefik_dashboard(config)? {
        add_ingress_output(outputs, keys::OUTPUT_TRAEFIK_DASHBOARD, &dashboard)?;
    }
    if let Some(compose_override) = render_traefik_compose_override(config)? {
        add_ingress_output(
            outputs,
            keys::OUTPUT_TRAEFIK_COMPOSE_OVERRIDE,
            &compose_override,
        )?;
    }
    Ok(())
}

/// Appends the fixed Traefik route files.
fn append_route_ingress_outputs(
    config: &Config,
    outputs: &mut RenderedOutputs,
) -> Result<(), RenderError> {
    for route in fixed_traefik_routes(config) {
        let name = get_string_field(&route, keys::NAME_KEY);
        let relative_path = build_templated_text(
            keys::TRAEFIK_ROUTE_PATH_FORMAT,
            &[
                ("{prefix}", keys::OUTPUT_TRAEFIK_ROUTE_PREFIX),
                ("{name}", &name),
            ],
        );
        let text = render_traefik_route(config, &route)?;
        add_ingress_output(outputs, &relative_path, &text)?;
    }
    Ok(())
}

/// Appends the per-project Compose override JSON files.
fn append_compose_ingress_outputs(
    config: &Config,
    outputs: &mut RenderedOutputs,
) -> Result<(), RenderError> {
    for project in compose_projects(config) {
        let document = build_compose_override(config, &project)?;
        let text = format_json_document(&document);
        let relative_path = build_templated_text(
            keys::COMPOSE_OVERRIDE_PATH_FORMAT,
            &[
                ("{prefix}", keys::OUTPUT_COMPOSE_OVERRIDE_PREFIX),
                ("{project}", &project),
            ],
        );
        add_ingress_output(outputs, &relative_path, &text)?;
    }
    Ok(())
}

/// Returns the routes document of a config, null when absent.
fn get_routes_value(config: &Config) -> Value {
    config.routes.clone().unwrap_or(Value::Null)
}

/// Returns the route documents of a config.
fn get_routes_documents(config: &Config) -> Vec<Value> {
    get_route_documents(&get_routes_value(config)).to_vec()
}

/// Returns one field as a boolean, false when absent or not boolean.
fn get_bool_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Returns one field as a list of strings, empty when absent or not a list.
fn get_string_array(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Builds one JSON object from ordered key/value pairs.
pub(crate) fn build_object(entries: Vec<(&str, Value)>) -> Value {
    let mut object = Map::new();
    for (key, value) in entries {
        object.insert(key.to_string(), value);
    }
    Value::Object(object)
}

/// Joins lines with the rendered line ending and terminates the last line.
fn join_yaml_lines(lines: &[String]) -> String {
    format!("{}{}", lines.join(keys::LINE_ENDING), keys::LINE_ENDING)
}
