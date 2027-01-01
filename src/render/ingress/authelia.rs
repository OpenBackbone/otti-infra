use crate::config::{Config, get_route_project};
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
        &[(
            keys::CLIENT_ID_PLACEHOLDER,
            &get_string_field(client, keys::ID_KEY),
        )],
    )
}

/// Builds one Authelia policy section with a default deny and its rules.
fn build_deny_policy(rules: Value) -> Value {
    build_object(vec![
        (
            keys::AUTHELIA_DEFAULT_POLICY_KEY,
            Value::String(keys::POLICY_DENY.to_string()),
        ),
        (keys::AUTHELIA_RULES_KEY, rules),
    ])
}

/// Builds deny-by-default OIDC policies restricted to each client's groups.
pub fn build_oidc_authorization_policies(clients: &[Value]) -> Value {
    let mut policies = Map::new();
    for client in clients {
        let groups = get_client_allow_groups(client);
        let rules = Value::Array(vec![build_object(vec![
            (
                keys::AUTHELIA_POLICY_KEY,
                Value::String(keys::POLICY_TWO_FACTOR.to_string()),
            ),
            (keys::AUTHELIA_SUBJECT_KEY, build_subjects_value(&groups)),
        ])]);
        policies.insert(
            oidc_authorization_policy_name(client),
            build_deny_policy(rules),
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
    config: &Config,
) -> Result<Value, ConfigError> {
    let route_name = get_string_field(client, keys::ROUTE_KEY);
    let route = route_by_name.get(route_name.as_str()).ok_or_else(|| {
        fail(build_templated_text(
            keys::MISSING_ROUTE_MESSAGE,
            &[(keys::MESSAGE_PLACEHOLDER, &route_name)],
        ))
    })?;
    let host = get_string_field(route, keys::HOSTNAME_KEY);
    let client_id = get_string_field(client, keys::ID_KEY);
    let require_pkce = get_bool_field(client, keys::REQUIRE_PKCE_KEY);
    let mut entry = build_oidc_client_head(client, &client_id, require_pkce);
    append_oidc_client_tail(&mut entry, client, route, &host, config)?;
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
        keys::OIDC_CLIENT_ID_KEY.to_string(),
        Value::String(client_id.to_string()),
    );
    entry.insert(
        keys::OIDC_CLIENT_NAME_KEY.to_string(),
        Value::String(get_string_field(client, keys::NAME_KEY)),
    );
    entry.insert(
        keys::OIDC_CLIENT_SECRET_KEY.to_string(),
        get_field_value(client, keys::SECRET_HASH_KEY),
    );
    entry.insert(keys::PUBLIC_KEY.to_string(), Value::Bool(false));
    entry.insert(
        keys::OIDC_AUTHORIZATION_POLICY_KEY.to_string(),
        Value::String(oidc_authorization_policy_name(client)),
    );
    entry.insert(
        keys::REQUIRE_PKCE_KEY.to_string(),
        Value::Bool(require_pkce),
    );
    if require_pkce {
        entry.insert(
            keys::OIDC_PKCE_CHALLENGE_METHOD_KEY.to_string(),
            Value::String(keys::OIDC_PKCE_CHALLENGE_METHOD.to_string()),
        );
    }
    entry
}

/// Builds the LAN callback URI for a compose-based route, when its host
/// has one.
///
/// The app calls back on the origin that started the login, so a
/// LAN-started flow needs the plain-HTTP LAN address registered too.
/// Target-based routes, and hosts with no LAN address, keep the public
/// HTTPS callback only. A compose route whose project, workload, host,
/// port or addresses are missing is a config error, matching the Python
/// renderer, instead of a LAN login that fails only at callback time.
fn build_lan_redirect_uri(
    client: &Value,
    route: &Value,
    config: &Config,
) -> Result<Option<String>, ConfigError> {
    let Some(compose) = route
        .get(keys::COMPOSE_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(None);
    };
    let project = get_route_project(route, keys::COMPOSE_KEY)
        .ok_or_else(|| fail(keys::MISSING_LAN_PROJECT_MESSAGE.to_string()))?;
    let workload = config.workloads.get(project).ok_or_else(|| {
        fail(build_templated_text(
            keys::MISSING_LAN_WORKLOAD_MESSAGE,
            &[(keys::MESSAGE_PLACEHOLDER, project)],
        ))
    })?;
    let host_id = workload
        .get(keys::HOST_KEY)
        .and_then(Value::as_str)
        .ok_or_else(|| {
            fail(build_templated_text(
                keys::LAN_WORKLOAD_HOST_MESSAGE,
                &[(keys::MESSAGE_PLACEHOLDER, project)],
            ))
        })?;
    let port = compose
        .get(keys::PORT_KEY)
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            fail(build_templated_text(
                keys::MISSING_LAN_PORT_MESSAGE,
                &[(keys::MESSAGE_PLACEHOLDER, project)],
            ))
        })?;
    let host = config.hosts_by_id.get(host_id).ok_or_else(|| {
        fail(build_templated_text(
            keys::MISSING_LAN_HOST_MESSAGE,
            &[(keys::MESSAGE_PLACEHOLDER, host_id)],
        ))
    })?;
    let addresses = host
        .get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .ok_or_else(|| {
            fail(build_templated_text(
                keys::MISSING_LAN_ADDRESSES_MESSAGE,
                &[(keys::MESSAGE_PLACEHOLDER, host_id)],
            ))
        })?;
    // A host with no LAN address legitimately has no LAN callback.
    let Some(address) = addresses.get(keys::LAN_KEY).and_then(Value::as_str) else {
        return Ok(None);
    };
    Ok(Some(build_templated_text(
        keys::OIDC_LAN_REDIRECT_URI_FORMAT,
        &[
            (keys::ADDRESS_PLACEHOLDER, address),
            (keys::PORT_PLACEHOLDER, &port.to_string()),
            (
                keys::REDIRECT_PATH_PLACEHOLDER,
                &get_string_field(client, keys::REDIRECT_PATH_KEY),
            ),
        ],
    )))
}

/// Appends the tail fields of one Authelia OIDC client document.
fn append_oidc_client_tail(
    entry: &mut Map<String, Value>,
    client: &Value,
    route: &Value,
    host: &str,
    config: &Config,
) -> Result<(), ConfigError> {
    let redirect_path = get_string_field(client, keys::REDIRECT_PATH_KEY);
    let client_id = get_string_field(client, keys::ID_KEY);
    let mut redirect_uris = vec![Value::String(build_templated_text(
        keys::OIDC_REDIRECT_URI_FORMAT,
        &[
            (keys::HOST_PLACEHOLDER, host),
            (keys::REDIRECT_PATH_PLACEHOLDER, &redirect_path),
        ],
    ))];
    if let Some(lan_uri) = build_lan_redirect_uri(client, route, config)? {
        redirect_uris.push(Value::String(lan_uri));
    }
    let tail = [
        (keys::OIDC_REDIRECT_URIS_KEY, Value::Array(redirect_uris)),
        (
            keys::OIDC_SCOPES_KEY,
            Value::Array(
                keys::OIDC_SCOPES
                    .iter()
                    .map(|scope| Value::String(scope.to_string()))
                    .collect(),
            ),
        ),
        (
            keys::OIDC_RESPONSE_TYPES_KEY,
            Value::Array(vec![Value::String(
                keys::OIDC_RESPONSE_TYPE_CODE.to_string(),
            )]),
        ),
        (
            keys::OIDC_GRANT_TYPES_KEY,
            Value::Array(vec![Value::String(
                keys::OIDC_GRANT_TYPE_AUTHORIZATION_CODE.to_string(),
            )]),
        ),
        (
            keys::OIDC_ACCESS_TOKEN_SIGNED_RESPONSE_ALG_KEY,
            Value::String(keys::OIDC_SIGNING_ALGORITHM_NONE.to_string()),
        ),
        (
            keys::OIDC_USERINFO_SIGNED_RESPONSE_ALG_KEY,
            Value::String(keys::OIDC_SIGNING_ALGORITHM_NONE.to_string()),
        ),
        (
            keys::OIDC_TOKEN_ENDPOINT_AUTH_METHOD_KEY,
            Value::String(keys::OIDC_CLIENT_SECRET_BASIC.to_string()),
        ),
        (
            keys::OIDC_CLAIMS_POLICY_KEY,
            Value::String(client_id.to_string()),
        ),
    ];
    for (key, value) in tail {
        entry.insert(key.to_string(), value);
    }
    Ok(())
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
    document.insert(keys::SERVER_KEY.to_string(), build_authelia_server());
    document.insert(
        keys::AUTHELIA_LOG_KEY.to_string(),
        build_object(vec![(
            keys::AUTHELIA_LEVEL_KEY,
            Value::String(keys::AUTHELIA_LOG_LEVEL_INFO.to_string()),
        )]),
    );
    document.insert(
        keys::AUTHELIA_AUTHENTICATION_BACKEND_KEY.to_string(),
        build_authelia_auth_backend(),
    );
    document.insert(
        keys::AUTHELIA_ACCESS_CONTROL_KEY.to_string(),
        build_deny_policy(build_authelia_rules(config)),
    );
    document.insert(
        keys::AUTHELIA_SESSION_KEY.to_string(),
        build_authelia_session(&routes, &zone),
    );
    document.insert(
        keys::AUTHELIA_STORAGE_KEY.to_string(),
        build_object(vec![(
            keys::AUTHELIA_STORAGE_LOCAL_KEY,
            build_object(vec![(
                keys::PATH_KEY,
                Value::String(keys::AUTHELIA_STATE_DATABASE_PATH.to_string()),
            )]),
        )]),
    );
    document.insert(
        keys::AUTHELIA_NOTIFIER_KEY.to_string(),
        build_authelia_notifier(config),
    );
    document.insert(
        keys::AUTHELIA_REGULATION_KEY.to_string(),
        build_object(vec![
            (
                keys::AUTHELIA_MAX_RETRIES_KEY,
                Value::from(keys::AUTHELIA_MAX_RETRIES),
            ),
            (
                keys::AUTHELIA_FIND_TIME_KEY,
                Value::String(keys::AUTHELIA_FIND_TIME.to_string()),
            ),
            (
                keys::AUTHELIA_BAN_TIME_KEY,
                Value::String(keys::AUTHELIA_BAN_TIME.to_string()),
            ),
        ]),
    );
    document
}

/// Builds the Authelia server section.
fn build_authelia_server() -> Value {
    build_object(vec![
        (
            keys::ADDRESS_KEY,
            Value::String(keys::AUTHELIA_LISTEN_ADDRESS.to_string()),
        ),
        (
            keys::AUTHELIA_ENDPOINTS_KEY,
            build_object(vec![(
                keys::AUTHELIA_AUTHZ_KEY,
                build_object(vec![(
                    keys::AUTHELIA_FORWARD_AUTH_KEY,
                    build_object(vec![
                        (
                            keys::AUTHELIA_IMPLEMENTATION_KEY,
                            Value::String(keys::AUTHELIA_FORWARD_AUTH_IMPLEMENTATION.to_string()),
                        ),
                        (
                            keys::AUTHELIA_AUTHN_STRATEGIES_KEY,
                            Value::Array(vec![build_object(vec![(
                                keys::NAME_KEY,
                                Value::String(keys::AUTHELIA_COOKIE_SESSION_STRATEGY.to_string()),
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
            keys::AUTHELIA_PASSWORD_RESET_KEY,
            build_object(vec![(keys::AUTHELIA_DISABLE_KEY, Value::Bool(true))]),
        ),
        (
            keys::AUTHELIA_FILE_KEY,
            build_object(vec![
                (
                    keys::PATH_KEY,
                    Value::String(keys::AUTHELIA_USERS_PATH.to_string()),
                ),
                (keys::AUTHELIA_WATCH_KEY, Value::Bool(true)),
            ]),
        ),
    ])
}

/// Builds the Authelia session section.
fn build_authelia_session(routes: &Value, zone: &str) -> Value {
    build_object(vec![
        (
            keys::NAME_KEY,
            Value::String(get_string_field(routes, keys::SESSION_COOKIE_KEY)),
        ),
        (
            keys::AUTHELIA_REDIS_KEY,
            build_object(vec![(
                keys::HOST_KEY,
                Value::String(keys::AUTHELIA_REDIS_SESSION_SOCKET.to_string()),
            )]),
        ),
        (
            keys::AUTHELIA_COOKIES_KEY,
            Value::Array(vec![build_object(vec![
                (keys::AUTHELIA_DOMAIN_KEY, Value::String(zone.to_string())),
                (
                    keys::AUTHELIA_URL_KEY,
                    Value::String(build_templated_text(
                        keys::AUTHELIA_URL_FORMAT,
                        &[(keys::ZONE_PLACEHOLDER, zone)],
                    )),
                ),
                (
                    keys::AUTHELIA_SAME_SITE_KEY,
                    Value::String(keys::AUTHELIA_SAME_SITE.to_string()),
                ),
                (
                    keys::AUTHELIA_EXPIRATION_KEY,
                    Value::String(keys::AUTHELIA_EXPIRATION.to_string()),
                ),
                (
                    keys::AUTHELIA_INACTIVITY_KEY,
                    Value::String(keys::AUTHELIA_INACTIVITY.to_string()),
                ),
                (
                    keys::AUTHELIA_REMEMBER_ME_KEY,
                    Value::String(keys::AUTHELIA_REMEMBER_ME.to_string()),
                ),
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
            keys::AUTHELIA_SMTP_KEY,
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
            keys::AUTHELIA_FILESYSTEM_KEY,
            build_object(vec![(
                keys::AUTHELIA_FILENAME_KEY,
                Value::String(keys::AUTHELIA_NOTIFICATIONS_PATH.to_string()),
            )]),
        )]),
    }
}

/// Appends the two-factor and deny rules of one domain and subject.
fn append_access_rule_pair(rules: &mut Vec<Value>, domain: &str, subject: Value) {
    rules.push(build_object(vec![
        (keys::AUTHELIA_DOMAIN_KEY, Value::String(domain.to_string())),
        (keys::AUTHELIA_SUBJECT_KEY, subject),
        (
            keys::AUTHELIA_POLICY_KEY,
            Value::String(keys::POLICY_TWO_FACTOR.to_string()),
        ),
    ]));
    rules.push(build_object(vec![
        (keys::AUTHELIA_DOMAIN_KEY, Value::String(domain.to_string())),
        (
            keys::AUTHELIA_POLICY_KEY,
            Value::String(keys::POLICY_DENY.to_string()),
        ),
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
            &[(keys::OWNER_PLACEHOLDER, &owner)],
        ));
        append_access_rule_pair(&mut rules, &host, subject);
    }
    for route in get_routes_documents(config) {
        append_authelia_route_rules(&mut rules, &route);
    }
    let zone = get_string_field(&config.instance, keys::ZONE_KEY);
    rules.push(build_object(vec![
        (
            keys::AUTHELIA_DOMAIN_KEY,
            Value::String(build_templated_text(
                keys::ZONE_WILDCARD_FORMAT,
                &[(keys::ZONE_PLACEHOLDER, &zone)],
            )),
        ),
        (
            keys::AUTHELIA_SUBJECT_KEY,
            Value::String(format!(
                "{}{}",
                keys::GROUP_SUBJECT_PREFIX,
                keys::ADMIN_GROUP
            )),
        ),
        (
            keys::AUTHELIA_POLICY_KEY,
            Value::String(keys::POLICY_TWO_FACTOR.to_string()),
        ),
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
        keys::AUTHELIA_IDENTITY_PROVIDERS_KEY.to_string(),
        build_object(vec![(
            keys::AUTHELIA_OIDC_KEY,
            build_oidc_provider_document(&clients, &route_by_name, config)?,
        )]),
    );
    Ok(())
}

/// Builds the OIDC provider document for the configured clients.
fn build_oidc_provider_document(
    clients: &[Value],
    route_by_name: &BTreeMap<String, Value>,
    config: &Config,
) -> Result<Value, ConfigError> {
    let oidc_clients: Vec<Value> = clients
        .iter()
        .map(|client| build_oidc_client(client, route_by_name, config))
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
            keys::AUTHELIA_AUTHORIZATION_POLICIES_KEY,
            build_oidc_authorization_policies(clients),
        ),
        (keys::AUTHELIA_CLIENTS_KEY, Value::Array(oidc_clients)),
        (
            keys::AUTHELIA_CLAIMS_POLICIES_KEY,
            build_claims_policies(clients),
        ),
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
                (keys::OIDC_ID_TOKEN_KEY, Value::Array(claims.clone())),
                (keys::OIDC_ACCESS_TOKEN_KEY, Value::Array(claims)),
            ]),
        );
    }
    Value::Object(policies)
}

/// Renders the Authelia configuration YAML.
pub fn render_authelia_configuration(config: &Config) -> Result<String, ConfigError> {
    yaml_document_text(&build_authelia_document(config)?)
}
