use crate::config::Config;
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::render::format::yaml_document_text;
use crate::render::routes::{build_route_by_name, get_routes_documents, get_routes_value};
use crate::render::value::{
    build_object, get_bool_field, get_field_value, get_string_array, get_string_field,
};
use crate::text::build_templated_text;
use serde_json::{Map, Value};

use super::traefik::traefik_management_route;
use std::collections::BTreeMap;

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

/// Appends the two-factor and deny rules of one domain and subject.
fn append_access_rule_pair(rules: &mut Vec<Value>, domain: &str, subject: Value) {
    rules.push(build_object(vec![
        ("domain", Value::String(domain.to_string())),
        ("subject", subject),
        ("policy", Value::String(keys::POLICY_TWO_FACTOR.to_string())),
    ]));
    rules.push(build_object(vec![
        ("domain", Value::String(domain.to_string())),
        ("policy", Value::String(keys::POLICY_DENY.to_string())),
    ]));
}

/// Builds the Authelia access-control rules in Python order.
fn build_authelia_rules(config: &Config) -> Value {
    let mut rules: Vec<Value> = Vec::new();
    if let Some(management) = traefik_management_route(config) {
        let host = get_string_field(&management, keys::HOSTNAME_KEY);
        let owner = get_string_field(&config.instance, keys::OWNER_KEY);
        let subject = Value::String(build_templated_text(
            keys::USER_SUBJECT_FORMAT,
            &[("{owner}", &owner)],
        ));
        append_access_rule_pair(&mut rules, &host, subject);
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
    append_access_rule_pair(rules, &host, build_subjects_value(&allow_groups));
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
