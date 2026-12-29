use crate::config::Config;
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::routes::{get_routes_documents, get_routes_value, route_upstream};
use crate::render::value::{get_bool_field, get_string_array, get_string_field};
use crate::text::build_templated_text;
use serde_json::Value;

/// Returns the Caddy directive that strips the gateway session cookie.
pub fn cookie_filter(session_cookie: &str, indent: &str) -> String {
    let escaped = regex::escape(session_cookie);
    build_templated_text(
        keys::COOKIE_FILTER_FORMAT,
        &[
            (keys::INDENT_PLACEHOLDER, indent),
            (keys::ESCAPED_PLACEHOLDER, &escaped),
        ],
    )
}

/// Returns the Caddy `reverse_proxy` block lines for one upstream.
pub fn proxy_block(upstream: &str, indent: &str) -> Vec<String> {
    vec![
        build_templated_text(
            keys::CADDY_PROXY_OPEN_FORMAT,
            &[
                (keys::INDENT_PLACEHOLDER, indent),
                (keys::UPSTREAM_PLACEHOLDER, upstream),
            ],
        ),
        build_templated_text(
            keys::CADDY_STREAM_CLOSE_DELAY_FORMAT,
            &[(keys::INDENT_PLACEHOLDER, indent)],
        ),
        build_templated_text(
            keys::CADDY_BLOCK_CLOSE_FORMAT,
            &[(keys::INDENT_PLACEHOLDER, indent)],
        ),
    ]
}

/// Builds the Caddy forward-auth block lines at one indentation.
fn build_forward_auth_block(indent: &str) -> Vec<String> {
    build_templated_text(
        keys::CADDY_FORWARD_AUTH_BLOCK_TEMPLATE,
        &[(keys::INDENT_PLACEHOLDER, indent)],
    )
    .split(keys::LINE_ENDING)
    .map(str::to_string)
    .collect()
}

/// Builds one Caddy block opening with the HSTS header and optional wildcard TLS.
fn build_caddy_block_head(
    open_format: &str,
    placeholder: &str,
    value: &str,
    wildcard: bool,
) -> Vec<String> {
    let mut lines = vec![
        build_templated_text(open_format, &[(placeholder, value)]),
        format!("{}{}", keys::CADDY_INDENT, keys::HSTS_HEADER),
    ];
    append_wildcard_tls_line(&mut lines, wildcard);
    lines
}

/// Appends the wildcard certificate TLS line when enabled.
fn append_wildcard_tls_line(lines: &mut Vec<String>, wildcard: bool) {
    if wildcard {
        lines.push(format!("{}{}", keys::CADDY_INDENT, keys::WILDCARD_TLS_LINE));
    }
}

/// Builds the Caddy site block lines for one route.
pub fn caddy_site(config: &Config, route: &Value, upstream: &str) -> Vec<String> {
    let routes = get_routes_value(config);
    let session_cookie = get_string_field(&routes, keys::SESSION_COOKIE_KEY);
    let wildcard = get_bool_field(&routes, keys::WILDCARD_CERT_KEY);
    let hostname = get_string_field(route, keys::HOSTNAME_KEY);
    let mut lines = build_caddy_block_head(
        keys::CADDY_SITE_OPEN_FORMAT,
        keys::HOSTNAME_PLACEHOLDER,
        &hostname,
        wildcard,
    );
    append_caddy_site_body(&mut lines, config, route, upstream, &session_cookie);
    lines.push(keys::CADDY_BLOCK_CLOSE.to_string());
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
        lines.extend(build_forward_auth_block(keys::CADDY_INDENT));
    }
    lines.push(cookie_filter(session_cookie, keys::CADDY_INDENT));
    lines.extend(proxy_block(upstream, keys::CADDY_INDENT));
}

/// Appends the MFA-bypass handle body of one Caddy site block.
fn append_caddy_mfa_bypass_body(
    lines: &mut Vec<String>,
    upstream: &str,
    session_cookie: &str,
    paths: &[String],
) {
    let joined = paths.join(keys::SPACE_SEPARATOR);
    lines.extend([
        build_templated_text(
            keys::CADDY_MFA_BYPASS_FORMAT,
            &[(keys::PATHS_PLACEHOLDER, &joined)],
        ),
        keys::CADDY_MFA_BYPASS_HANDLE_OPEN.to_string(),
        cookie_filter(session_cookie, keys::CADDY_NESTED_INDENT),
    ]);
    lines.extend(proxy_block(upstream, keys::CADDY_NESTED_INDENT));
    lines.extend([
        keys::CADDY_INDENTED_CLOSE.to_string(),
        keys::CADDY_HANDLE_OPEN.to_string(),
    ]);
    lines.extend(build_forward_auth_block(keys::CADDY_NESTED_INDENT));
    lines.push(cookie_filter(session_cookie, keys::CADDY_NESTED_INDENT));
    lines.extend(proxy_block(upstream, keys::CADDY_NESTED_INDENT));
    lines.push(keys::CADDY_INDENTED_CLOSE.to_string());
}

/// Builds one Caddy zone block, with or without the wildcard TLS line.
pub fn caddy_zone_block(zone: &str, wildcard: bool) -> Vec<String> {
    let mut lines = build_caddy_block_head(
        keys::CADDY_ZONE_OPEN_FORMAT,
        keys::ZONE_PLACEHOLDER,
        zone,
        wildcard,
    );
    lines.extend([
        keys::CADDY_RESPOND_NOT_FOUND.to_string(),
        keys::CADDY_LOG_OPEN.to_string(),
        build_templated_text(
            keys::CADDY_ZONE_LOG_FORMAT,
            &[(keys::ZONE_PLACEHOLDER, zone)],
        ),
        keys::CADDY_INDENTED_CLOSE.to_string(),
        keys::CADDY_BLOCK_CLOSE.to_string(),
    ]);
    lines
}

/// Builds the Caddy portal block for one zone.
pub fn caddy_portal_block(zone: &str, wildcard: bool) -> Vec<String> {
    let mut lines = vec![build_templated_text(
        keys::CADDY_PORTAL_OPEN_FORMAT,
        &[(keys::ZONE_PLACEHOLDER, zone)],
    )];
    append_wildcard_tls_line(&mut lines, wildcard);
    lines.extend([
        keys::CADDY_PORTAL_REVERSE_PROXY.to_string(),
        keys::CADDY_BLOCK_CLOSE.to_string(),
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
        parts.push(keys::CADDY_METRICS_BLOCK.to_string());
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
