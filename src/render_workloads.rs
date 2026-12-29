//! Workload render emitters: `.env`, Compose overrides and observability.
//!
//! Ported from otti-platform `platform/render/render_workloads.py`
//! (Apache-2.0): same artifacts, same bytes, same errors.

use crate::config::{Config, get_route_documents, image_is_registry_qualified};
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::render_emitters::{
    RenderedOutputs, build_route_label_key, build_templated_text, get_string_field, route_via_chain,
};
use crate::render_ingress::{build_compose_override, build_object};
use saphyr_parser::{Event, Parser, ScalarStyle, Tag};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// Serializes one YAML document exactly like the Python engine.
pub fn yaml_document_text(document: &Value) -> Result<String, ConfigError> {
    crate::render_emitters::yaml_document_text(document)
}

/// Returns a required host address, failing with the Python message.
pub fn require_address(
    host: &Value,
    address_key: &str,
    purpose: &str,
) -> Result<String, ConfigError> {
    match host
        .get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .and_then(|addresses| addresses.get(address_key))
    {
        Some(value) => Ok(value.as_str().unwrap_or_default().to_string()),
        None => Err(fail(build_templated_text(
            keys::REQUIRE_ADDRESS_MESSAGE,
            &[
                ("{purpose}", purpose),
                ("{host}", &get_string_field(host, keys::ID_KEY)),
                ("{address}", address_key),
            ],
        ))),
    }
}

/// Returns the host document running one workload project.
pub fn workload_host(config: &Config, project: &str) -> Result<Value, ConfigError> {
    match config.workloads.get(project) {
        None => Err(fail(build_templated_text(
            keys::MISSING_WORKLOAD_MESSAGE,
            &[("{project}", project)],
        ))),
        Some(workload) => {
            Ok(config.hosts_by_id[&get_string_field(workload, keys::HOST_KEY)].clone())
        }
    }
}

/// Returns whether one route matches a name, compose project or workload project.
fn route_matches_key(route: &Value, key: &str) -> bool {
    if get_string_field(route, keys::NAME_KEY) == key {
        return true;
    }
    if let Some(compose) = get_present_field(route, keys::COMPOSE_KEY)
        && get_string_field(compose, keys::PROJECT_KEY) == key
    {
        return true;
    }
    if let Some(workload) = get_present_field(route, keys::WORKLOAD_KEY) {
        return get_string_field(workload, keys::PROJECT_KEY) == key;
    }
    false
}

/// Returns a non-null field of one document, when present.
fn get_present_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|field| !field.is_null())
}

/// Returns the route document named by a workload env reference key.
pub fn find_route(config: &Config, key: &str) -> Result<Value, ConfigError> {
    match &config.routes {
        None => Err(fail(build_templated_text(
            keys::MISSING_ROUTE_NOT_CONFIGURED_MESSAGE,
            &[("{key}", key)],
        ))),
        Some(routes) => {
            for route in get_route_documents(routes) {
                if route_matches_key(route, key) {
                    return Ok(route.clone());
                }
            }
            Err(fail(build_templated_text(
                keys::MISSING_ROUTE_MESSAGE,
                &[("{}", key)],
            )))
        }
    }
}

/// Returns the hostname of the route named by a workload env reference key.
pub fn route_hostname(config: &Config, key: &str) -> Result<String, ConfigError> {
    Ok(get_string_field(
        &find_route(config, key)?,
        keys::HOSTNAME_KEY,
    ))
}

/// Returns the host document running the observability workload.
pub fn observability_host(config: &Config) -> Result<Value, ConfigError> {
    if config.workloads.contains_key(keys::OBSERVABILITY_PROJECT) {
        return workload_host(config, keys::OBSERVABILITY_PROJECT);
    }
    let host_id = config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(|roles| roles.get(keys::OBSERVABILITY_PROJECT))
        .and_then(Value::as_str);
    match host_id {
        Some(host_id) if config.hosts_by_id.contains_key(host_id) => {
            Ok(config.hosts_by_id[host_id].clone())
        }
        _ => Err(fail(keys::OBSERVABILITY_HOST_MESSAGE)),
    }
}

/// Returns the configured zone, failing with the Python message.
pub fn require_zone(config: &Config, purpose: &str) -> Result<String, ConfigError> {
    match config.instance.get(keys::ZONE_KEY).and_then(Value::as_str) {
        Some(zone) => Ok(zone.to_string()),
        None => Err(fail(build_templated_text(
            keys::REQUIRE_ZONE_MESSAGE,
            &[("{purpose}", purpose), ("{zone_key}", keys::ZONE_KEY)],
        ))),
    }
}

/// Returns the host id assigned to one instance role.
pub fn require_role(config: &Config, role_key: &str, purpose: &str) -> Result<String, ConfigError> {
    let host_id = config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(|roles| roles.get(role_key))
        .and_then(Value::as_str);
    match host_id {
        Some(host_id) => Ok(host_id.to_string()),
        None => Err(fail(build_templated_text(
            keys::REQUIRE_ROLE_MESSAGE,
            &[("{purpose}", purpose), ("{role_key}", role_key)],
        ))),
    }
}

/// Fails with the shared unknown-template-reference message for one context.
fn fail_unknown_reference(context: &str) -> ConfigError {
    fail(build_templated_text(
        keys::TEMPLATE_UNKNOWN_REFERENCE_MESSAGE,
        &[("{context}", context)],
    ))
}

/// Resolves the `forge.git_base` template reference.
fn resolve_forge_git_base(config: &Config, context: &str) -> Result<String, ConfigError> {
    let git_base = config
        .instance
        .get(keys::FORGE_KEY)
        .and_then(|forge| forge.get(keys::GIT_BASE_KEY))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    match git_base {
        Some(value) => Ok(value.to_string()),
        None => Err(fail(build_templated_text(
            keys::TEMPLATE_NO_FORGE_GIT_BASE_MESSAGE,
            &[("{context}", context)],
        ))),
    }
}

/// Resolves one `{host...}` template reference.
fn resolve_host_reference(
    config: &Config,
    name: &str,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let host = match config.hosts_by_id.get(name) {
        Some(host) => host,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_HOST_MESSAGE,
                &[("{context}", context), ("{host}", name)],
            )));
        }
    };
    if field == keys::ID_KEY {
        return Ok(get_string_field(host, keys::ID_KEY));
    }
    resolve_host_address(host, field, context)
}

/// Resolves one `{workload...}` template reference.
fn resolve_workload_reference(
    config: &Config,
    name: &str,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let workload = match config.workloads.get(name) {
        Some(workload) => workload,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_WORKLOAD_MESSAGE,
                &[("{context}", context), ("{workload}", name)],
            )));
        }
    };
    if field == keys::HOST_KEY {
        return Ok(get_string_field(workload, keys::HOST_KEY));
    }
    let host_id = get_string_field(workload, keys::HOST_KEY);
    resolve_host_address(&config.hosts_by_id[host_id.as_str()], field, context)
}

/// Resolves one `{role...}` template reference.
fn resolve_role_reference(
    config: &Config,
    name: &str,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let host_id = config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(|roles| roles.get(name))
        .and_then(Value::as_str);
    let host_id = match host_id {
        Some(host_id) => host_id,
        None => {
            return Err(fail(build_templated_text(
                keys::TEMPLATE_UNKNOWN_ROLE_MESSAGE,
                &[("{context}", context), ("{role}", name)],
            )));
        }
    };
    let host = &config.hosts_by_id[host_id];
    if field == keys::ID_KEY {
        return Ok(get_string_field(host, keys::ID_KEY));
    }
    resolve_host_address(host, field, context)
}

/// Resolves one `{route...}` template reference.
fn resolve_route_reference(
    config: &Config,
    name: &str,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    if field != keys::HOSTNAME_KEY {
        return Err(fail_unknown_reference(context));
    }
    match find_route(config, name) {
        Ok(route) => Ok(get_string_field(&route, keys::HOSTNAME_KEY)),
        Err(error) => Err(fail(build_templated_text(
            keys::TEMPLATE_ERROR_MESSAGE,
            &[("{context}", context), ("{error}", &error.to_string())],
        ))),
    }
}

/// Resolves one namespaced template reference after its first dot.
fn resolve_namespaced_reference(
    config: &Config,
    namespace: &str,
    rest: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let (name, field) = match rest.rsplit_once(keys::DOT) {
        Some(pair) => pair,
        None => return Err(fail_unknown_reference(context)),
    };
    match namespace {
        keys::HOST_KEY => resolve_host_reference(config, name, field, context),
        keys::WORKLOAD_KEY => resolve_workload_reference(config, name, field, context),
        keys::TEMPLATE_ROLE_NAMESPACE => resolve_role_reference(config, name, field, context),
        keys::ROUTE_KEY => resolve_route_reference(config, name, field, context),
        _ => Err(fail_unknown_reference(context)),
    }
}

/// Resolves one `{reference}` template expression inside workload env.
pub fn resolve_template_reference(
    config: &Config,
    project: &str,
    key: &str,
    reference: &str,
) -> Result<String, ConfigError> {
    let context = build_templated_text(
        keys::TEMPLATE_REFERENCE_CONTEXT_FORMAT,
        &[
            ("{project}", project),
            ("{key}", key),
            ("{reference}", reference),
        ],
    );
    if reference == keys::ZONE_KEY {
        return require_zone(config, &context);
    }
    if reference == keys::FORGE_GIT_BASE_REFERENCE {
        return resolve_forge_git_base(config, &context);
    }
    match reference.split_once(keys::DOT) {
        Some((namespace, rest)) => resolve_namespaced_reference(config, namespace, rest, &context),
        None => Err(fail_unknown_reference(&context)),
    }
}

/// Resolves one template host address field.
pub fn resolve_host_address(
    host: &Value,
    field: &str,
    context: &str,
) -> Result<String, ConfigError> {
    let address_key = match field {
        keys::LAN_KEY => keys::LAN_KEY,
        keys::MESH_KEY => keys::MESH_KEY,
        keys::PUBLIC_KEY => keys::PUBLIC_KEY,
        _ => return Err(fail_unknown_reference(context)),
    };
    require_address(host, address_key, context)
}

/// Returns the compiled template-reference pattern.
fn get_template_reference_pattern() -> &'static regex::Regex {
    keys::TEMPLATE_REFERENCE_CACHE.get_or_init(|| {
        regex::Regex::new(keys::TEMPLATE_REFERENCE_PATTERN).expect("template pattern")
    })
}

/// Returns the compiled env-key pattern.
fn get_env_key_pattern() -> &'static regex::Regex {
    keys::ENV_KEY_CACHE
        .get_or_init(|| regex::Regex::new(keys::ENV_KEY_PATTERN).expect("env key pattern"))
}

/// Returns the compiled required-env-reference pattern.
fn get_required_env_reference_pattern() -> &'static regex::Regex {
    keys::REQUIRED_ENV_REFERENCE_CACHE.get_or_init(|| {
        regex::Regex::new(keys::REQUIRED_ENV_REFERENCE_PATTERN).expect("required env pattern")
    })
}

/// Expands template references in one configured env value.
pub fn expand_env_template(
    config: &Config,
    project: &str,
    key: &str,
    template: &str,
) -> Result<String, ConfigError> {
    if !template.contains('{') && !template.contains('}') {
        return Ok(template.to_string());
    }
    let pattern = get_template_reference_pattern();
    let mut expanded = String::new();
    let mut last_end = 0;
    for captures in pattern.captures_iter(template) {
        let whole = captures.get(0).expect("template reference match");
        expanded.push_str(&template[last_end..whole.start()]);
        let reference = captures.get(1).expect("template reference group").as_str();
        expanded.push_str(&resolve_template_reference(
            config, project, key, reference,
        )?);
        last_end = whole.end();
    }
    expanded.push_str(&template[last_end..]);
    if expanded.contains('{') || expanded.contains('}') {
        return Err(fail(build_templated_text(
            keys::MALFORMED_TEMPLATE_MESSAGE,
            &[
                ("{project}", project),
                ("{key}", key),
                ("{template}", template),
            ],
        )));
    }
    Ok(expanded)
}

/// Resolves the ingress edge host's mesh address for one env key.
fn resolve_ingress_edge_ip(config: &Config, key: &str) -> Result<String, ConfigError> {
    let edge_host_id = require_role(config, keys::ROLE_INGRESS_EDGE, key)?;
    let edge_host = &config.hosts_by_id[edge_host_id.as_str()];
    require_address(edge_host, keys::MESH_KEY, key)
}

/// Resolves the Gitea workload's host id for one env key.
fn resolve_gitea_host(config: &Config, key: &str) -> Result<String, ConfigError> {
    match config.workloads.get(keys::GITEA_PROJECT) {
        Some(workload) => Ok(get_string_field(workload, keys::HOST_KEY)),
        None => Err(fail(build_templated_text(
            keys::MISSING_WORKLOAD_FOR_KEY_MESSAGE,
            &[("{key}", key), ("{project}", keys::GITEA_PROJECT)],
        ))),
    }
}

/// Resolves one observability base URL env value from its URL template.
fn resolve_observability_url(
    config: &Config,
    key: &str,
    url_format: &str,
) -> Result<String, ConfigError> {
    let observability = observability_host(config)?;
    let ip = require_address(&observability, keys::LAN_KEY, key)?;
    Ok(build_templated_text(url_format, &[("{ip}", &ip)]))
}

/// Derives one generic built-in workload environment value.
pub fn builtin_env_value(
    config: &Config,
    project: &str,
    key: &str,
) -> Result<Option<String>, ConfigError> {
    let host = workload_host(config, project)?;
    match key {
        keys::ENV_HOST_LAN_IP => Ok(Some(require_address(&host, keys::LAN_KEY, key)?)),
        keys::ENV_HOST_MESH_IP => Ok(Some(require_address(&host, keys::MESH_KEY, key)?)),
        keys::ENV_ZONE => Ok(Some(require_zone(config, key)?)),
        keys::ENV_PORTAL_HOST => Ok(Some(build_templated_text(
            keys::PORTAL_HOST_FORMAT,
            &[("{zone}", &require_zone(config, key)?)],
        ))),
        keys::ENV_INGRESS_EDGE_HOST => {
            Ok(Some(require_role(config, keys::ROLE_INGRESS_EDGE, key)?))
        }
        keys::ENV_INGRESS_EDGE_IP => Ok(Some(resolve_ingress_edge_ip(config, key)?)),
        keys::ENV_OTTI_SERVER_HOST => Ok(Some(require_role(config, keys::ROLE_OTTI_SERVER, key)?)),
        keys::ENV_OBSERVABILITY_HOST => Ok(Some(get_string_field(
            &observability_host(config)?,
            keys::ID_KEY,
        ))),
        keys::ENV_GITEA_HOST => Ok(Some(resolve_gitea_host(config, key)?)),
        keys::ENV_PROMETHEUS_URL => Ok(Some(resolve_observability_url(
            config,
            key,
            keys::PROMETHEUS_URL_FORMAT,
        )?)),
        keys::ENV_LOKI_URL => Ok(Some(resolve_observability_url(
            config,
            key,
            keys::LOKI_URL_FORMAT,
        )?)),
        keys::ENV_GITEA_ROOT_URL => Ok(Some(build_templated_text(
            keys::GITEA_ROOT_URL_FORMAT,
            &[("{host}", &route_hostname(config, keys::GITEA_PROJECT)?)],
        ))),
        keys::ENV_GITEA_DOMAIN => Ok(Some(route_hostname(config, keys::GITEA_PROJECT)?)),
        keys::ENV_VAULT_DOMAIN => Ok(Some(route_hostname(config, keys::VAULTWARDEN_PROJECT)?)),
        keys::ENV_GRAFANA_URL | keys::ENV_GRAFANA_ROOT_URL => Ok(Some(build_templated_text(
            keys::GRAFANA_URL_FORMAT,
            &[("{host}", &route_hostname(config, keys::GRAFANA_KEY)?)],
        ))),
        keys::ENV_GRAFANA_DOMAIN => Ok(Some(route_hostname(config, keys::GRAFANA_KEY)?)),
        _ => Ok(None),
    }
}

/// Returns the first blueprint directory containing one project.
fn blueprint_directory(config: &Config, repository_root: &Path, project: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = config
        .blueprint_directories
        .iter()
        .map(|directory| directory.join(project))
        .collect();
    candidates.push(
        repository_root
            .join(keys::PLATFORM_BLUEPRINTS_PATH)
            .join(project),
    );
    candidates.into_iter().find(|candidate| candidate.is_dir())
}

/// One service-manifest value, parsed with PyYAML 1.1 scalar resolution.
#[derive(Debug, Clone, PartialEq)]
pub enum ManifestValue {
    /// YAML null.
    Null,
    /// YAML boolean.
    Bool(bool),
    /// YAML integer in canonical decimal text.
    Int(String),
    /// YAML floating-point number.
    Float(f64),
    /// YAML timestamp in its source text.
    Timestamp(String),
    /// YAML string.
    Str(String),
    /// YAML binary data in decoded form.
    Bytes(Vec<u8>),
    /// YAML sequence.
    Seq(Vec<ManifestValue>),
    /// YAML mapping in document order, duplicate keys already collapsed.
    Map(Vec<(ManifestValue, ManifestValue)>),
}

/// Builds manifest values from one collected YAML event stream.
struct ManifestBuilder<'input> {
    /// Collected parser events in stream order.
    events: Vec<Event<'input>>,
    /// Index of the next unconsumed event.
    position: usize,
    /// Anchored values by anchor id.
    anchors: HashMap<usize, ManifestValue>,
}

/// Folds cleaned digits in one radix into an integer, when it fits.
fn fold_manifest_int(digits: &str, radix: u32) -> Option<i128> {
    let mut value: i128 = 0;
    for character in digits.chars().filter(|character| *character != '_') {
        let digit = character.to_digit(radix)?;
        value = value
            .checked_mul(i128::from(radix))?
            .checked_add(i128::from(digit))?;
    }
    Some(value)
}

/// Returns the canonical decimal text of one resolved integer scalar.
fn get_python_int_string(negative: bool, unsigned: &str) -> String {
    let folded = get_folded_manifest_int(unsigned);
    match folded {
        Some(0) => "0".to_string(),
        Some(value) if negative => {
            format!("{}{}", keys::NEGATIVE_SIGN, value.unsigned_abs())
        }
        Some(value) => value.to_string(),
        None => get_decimal_fallback_int_string(negative, unsigned),
    }
}

/// Returns the integer value of one resolved scalar, when it fits in `i128`.
fn get_folded_manifest_int(unsigned: &str) -> Option<i128> {
    if let Some(rest) = unsigned.strip_prefix(keys::BINARY_INT_PREFIX) {
        return fold_manifest_int(rest, 2);
    }
    if let Some(rest) = unsigned.strip_prefix(keys::HEX_INT_PREFIX) {
        return fold_manifest_int(rest, 16);
    }
    if let Some(rest) = unsigned.strip_prefix(keys::OCTAL_PREFIX) {
        return fold_manifest_int(rest, 8);
    }
    if unsigned.contains(':') {
        return fold_sexagesimal_int(unsigned);
    }
    if is_manifest_octal(unsigned) {
        return fold_manifest_int(unsigned, 8);
    }
    fold_manifest_int(unsigned, 10)
}

/// Returns whether one scalar is a leading-zero octal integer.
fn is_manifest_octal(unsigned: &str) -> bool {
    match unsigned.strip_prefix('0') {
        Some(rest) => {
            !rest.is_empty()
                && rest
                    .chars()
                    .all(|character| matches!(character, '0'..='7' | '_'))
        }
        None => false,
    }
}

/// Returns the decimal fallback text for an integer beyond `i128`.
fn get_decimal_fallback_int_string(negative: bool, unsigned: &str) -> String {
    let cleaned: String = unsigned
        .chars()
        .filter(|character| *character != '_')
        .collect();
    let trimmed = cleaned.trim_start_matches('0');
    let digits = if trimmed.is_empty() { "0" } else { trimmed };
    if negative && digits != "0" {
        format!("{}{}", keys::NEGATIVE_SIGN, digits)
    } else {
        digits.to_string()
    }
}

/// Folds one sexagesimal integer scalar in base 60.
fn fold_sexagesimal_int(unsigned: &str) -> Option<i128> {
    let mut value: i128 = 0;
    for part in unsigned.split(':') {
        let group = fold_manifest_int(part, 10)?;
        value = value.checked_mul(60)?.checked_add(group)?;
    }
    Some(value)
}

/// Returns whether one scalar is a PyYAML infinite-float word.
fn is_manifest_inf_word(text: &str) -> bool {
    keys::MANIFEST_INF_WORDS.contains(&text)
}

/// Returns whether one scalar is a PyYAML NaN word.
fn is_manifest_nan_word(text: &str) -> bool {
    keys::MANIFEST_NAN_WORDS.contains(&text)
}

/// Returns the floating-point value of one resolved scalar.
fn get_python_float_value(negative: bool, unsigned: &str) -> f64 {
    if is_manifest_inf_word(unsigned) {
        return if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if is_manifest_nan_word(unsigned) {
        return f64::NAN;
    }
    if unsigned.contains(':') {
        return get_sexagesimal_float_value(negative, unsigned);
    }
    let cleaned: String = unsigned
        .chars()
        .filter(|character| *character != '_')
        .collect();
    let parsed = cleaned.parse::<f64>().unwrap_or_default();
    if negative { -parsed } else { parsed }
}

/// Returns the value of one sexagesimal float scalar.
fn get_sexagesimal_float_value(negative: bool, unsigned: &str) -> f64 {
    let (head, tail) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let mut value = 0.0f64;
    for part in head.split(':') {
        let cleaned: String = part.chars().filter(|character| *character != '_').collect();
        value = value * 60.0 + cleaned.parse::<f64>().unwrap_or_default();
    }
    let fraction: String = tail.chars().filter(|character| *character != '_').collect();
    if !fraction.is_empty() {
        let scale = 10f64.powi(fraction.len() as i32);
        value += fraction.parse::<f64>().unwrap_or_default() / scale;
    }
    if negative { -value } else { value }
}

/// Returns whether one plain scalar is a PyYAML null word.
fn is_manifest_null_word(text: &str) -> bool {
    keys::MANIFEST_NULL_WORDS.contains(&text)
}

/// Returns the boolean of one PyYAML boolean word, when it is one.
fn get_manifest_bool_word(text: &str) -> Option<bool> {
    if keys::MANIFEST_TRUE_WORDS.contains(&text) {
        return Some(true);
    }
    if keys::MANIFEST_FALSE_WORDS.contains(&text) {
        return Some(false);
    }
    None
}

/// Resolves one plain scalar the way PyYAML's safe loader does.
fn resolve_plain_manifest_scalar(text: &str) -> ManifestValue {
    if is_manifest_null_word(text) {
        return ManifestValue::Null;
    }
    if let Some(value) = get_manifest_bool_word(text) {
        return ManifestValue::Bool(value);
    }
    if crate::render_emitters::is_yaml_11_timestamp(text) {
        return ManifestValue::Timestamp(text.to_string());
    }
    let (negative, unsigned) = match text.strip_prefix(keys::NEGATIVE_SIGN) {
        Some(rest) => (true, rest),
        None => (
            false,
            text.strip_prefix(keys::POSITIVE_SIGN).unwrap_or(text),
        ),
    };
    if crate::render_emitters::is_yaml_11_int(unsigned) {
        return ManifestValue::Int(get_python_int_string(negative, unsigned));
    }
    if crate::render_emitters::is_yaml_11_numeric(text) {
        return ManifestValue::Float(get_python_float_value(negative, unsigned));
    }
    ManifestValue::Str(text.to_string())
}

/// Fails one invalid tagged manifest scalar like the safe loader does.
fn fail_tagged_manifest_scalar(text: &str, suffix: &str) -> String {
    build_templated_text(
        keys::INVALID_TAGGED_MANIFEST_SCALAR_MESSAGE,
        &[("{text}", text), ("{suffix}", suffix)],
    )
}

/// Returns whether one unsigned scalar is valid for an explicit `!!int` tag.
fn is_tagged_manifest_int(unsigned: &str) -> bool {
    if let Some(rest) = unsigned.strip_prefix(keys::BINARY_INT_PREFIX) {
        return !rest.is_empty()
            && rest
                .chars()
                .all(|character| matches!(character, '0' | '1' | '_'));
    }
    if let Some(rest) = unsigned.strip_prefix(keys::HEX_INT_PREFIX) {
        return !rest.is_empty()
            && rest
                .chars()
                .all(|character| character.is_ascii_hexdigit() || character == '_');
    }
    if let Some(rest) = unsigned.strip_prefix(keys::OCTAL_PREFIX) {
        return !rest.is_empty()
            && rest
                .chars()
                .all(|character| matches!(character, '0'..='7' | '_'));
    }
    crate::render_emitters::is_yaml_11_int(unsigned)
}

/// Returns the base64 value of one character, when it carries one.
fn get_base64_value(character: char) -> Option<u32> {
    match character {
        'A'..='Z' => Some(character as u32 - 'A' as u32),
        'a'..='z' => Some(character as u32 - 'a' as u32 + 26),
        '0'..='9' => Some(character as u32 - '0' as u32 + 52),
        '+' => Some(62),
        '/' => Some(63),
        _ => None,
    }
}

/// Decodes one `!!binary` scalar the way Python's base64 decoder does.
///
/// Python's decoder arms a pending pad on the first `=` after two data
/// characters: a following `=` completes the short quad, while following
/// data characters still count toward it before a later `=` ends it.
fn decode_manifest_base64(text: &str) -> Result<Vec<u8>, String> {
    let cleaned: Vec<char> = text
        .chars()
        .filter(|character| get_base64_value(*character).is_some() || *character == '=')
        .collect();
    let mut decoded = Vec::new();
    let mut quad: Vec<u32> = Vec::new();
    let mut data_count = 0;
    let mut pad_pending = false;
    for &character in &cleaned {
        if character == '=' {
            match (quad.len(), pad_pending) {
                (2, true) => {
                    decoded.push((quad[0] << 2 | quad[1] >> 4) as u8);
                    return Ok(decoded);
                }
                (2, false) => pad_pending = true,
                (3, _) => {
                    decoded.push((quad[0] << 2 | quad[1] >> 4) as u8);
                    decoded.push((quad[1] << 4 | quad[2] >> 2) as u8);
                    return Ok(decoded);
                }
                _ => {}
            }
            continue;
        }
        data_count += 1;
        quad.push(
            get_base64_value(character)
                .ok_or_else(|| keys::BASE64_INCORRECT_PADDING_MESSAGE.to_string())?,
        );
        if quad.len() == 4 {
            decoded.push((quad[0] << 2 | quad[1] >> 4) as u8);
            decoded.push((quad[1] << 4 | quad[2] >> 2) as u8);
            decoded.push((quad[2] << 6 | quad[3]) as u8);
            quad.clear();
            pad_pending = false;
        }
    }
    if pad_pending {
        return Err(keys::BASE64_INCORRECT_PADDING_MESSAGE.to_string());
    }
    match quad.len() {
        0 => Ok(decoded),
        1 => Err(build_templated_text(
            keys::BASE64_INVALID_LENGTH_MESSAGE,
            &[("{count}", &data_count.to_string())],
        )),
        _ => Err(keys::BASE64_INCORRECT_PADDING_MESSAGE.to_string()),
    }
}

/// Resolves one scalar carrying an explicit core-schema tag.
fn resolve_tagged_manifest_scalar(text: &str, suffix: &str) -> Result<ManifestValue, String> {
    if suffix == keys::YAML_TAG_BOOL_SUFFIX {
        return match get_manifest_bool_word(text) {
            Some(value) => Ok(ManifestValue::Bool(value)),
            None => Err(fail_tagged_manifest_scalar(text, suffix)),
        };
    }
    if suffix == keys::YAML_TAG_INT_SUFFIX {
        return resolve_tagged_manifest_int(text, suffix);
    }
    if suffix == keys::YAML_TAG_FLOAT_SUFFIX {
        return resolve_tagged_manifest_float(text, suffix);
    }
    if suffix == keys::YAML_TAG_STR_SUFFIX {
        return Ok(ManifestValue::Str(text.to_string()));
    }
    if suffix == keys::TYPE_NULL {
        return Ok(ManifestValue::Null);
    }
    if suffix == keys::YAML_TAG_TIMESTAMP_SUFFIX {
        return if crate::render_emitters::is_yaml_11_timestamp(text) {
            Ok(ManifestValue::Timestamp(text.to_string()))
        } else {
            Err(fail_tagged_manifest_scalar(text, suffix))
        };
    }
    if suffix == keys::YAML_TAG_BINARY_SUFFIX {
        return match decode_manifest_base64(text) {
            Ok(bytes) => Ok(ManifestValue::Bytes(bytes)),
            Err(error) => Err(build_templated_text(
                keys::BASE64_DECODE_ERROR_MESSAGE,
                &[("{error}", &error)],
            )),
        };
    }
    Err(fail_tagged_manifest_scalar(text, suffix))
}

/// Resolves one `!!int` scalar.
fn resolve_tagged_manifest_int(text: &str, suffix: &str) -> Result<ManifestValue, String> {
    let (negative, unsigned) = match text.strip_prefix(keys::NEGATIVE_SIGN) {
        Some(rest) => (true, rest),
        None => (
            false,
            text.strip_prefix(keys::POSITIVE_SIGN).unwrap_or(text),
        ),
    };
    if is_tagged_manifest_int(unsigned) {
        return Ok(ManifestValue::Int(get_python_int_string(
            negative, unsigned,
        )));
    }
    Err(fail_tagged_manifest_scalar(text, suffix))
}

/// Returns whether one unsigned scalar is a sexagesimal float for `!!float`.
fn is_tagged_sexagesimal_float(unsigned: &str) -> bool {
    let (head, tail) = match unsigned.split_once('.') {
        Some(pair) => pair,
        None => return false,
    };
    let groups_ok = head.split(':').all(|group| {
        !group.is_empty()
            && group
                .chars()
                .all(|character| character.is_ascii_digit() || character == '_')
    });
    let tail_ok = !tail.is_empty()
        && tail
            .chars()
            .all(|character| character.is_ascii_digit() || character == '_');
    groups_ok && tail_ok && head.contains(':')
}

/// Resolves one `!!float` scalar.
fn resolve_tagged_manifest_float(text: &str, suffix: &str) -> Result<ManifestValue, String> {
    let (negative, unsigned) = match text.strip_prefix(keys::NEGATIVE_SIGN) {
        Some(rest) => (true, rest),
        None => (
            false,
            text.strip_prefix(keys::POSITIVE_SIGN).unwrap_or(text),
        ),
    };
    let cleaned: String = unsigned
        .chars()
        .filter(|character| *character != '_')
        .collect();
    let valid = is_manifest_inf_word(unsigned)
        || is_manifest_nan_word(unsigned)
        || is_tagged_sexagesimal_float(unsigned)
        || (!cleaned.is_empty() && cleaned.parse::<f64>().is_ok());
    if valid {
        return Ok(ManifestValue::Float(get_python_float_value(
            negative, unsigned,
        )));
    }
    Err(fail_tagged_manifest_scalar(text, suffix))
}

/// Resolves one scanned scalar event, applying explicit tags like PyYAML.
fn resolve_manifest_scalar(
    text: &str,
    style: ScalarStyle,
    tag: Option<&Cow<'_, Tag>>,
) -> Result<ManifestValue, String> {
    match tag {
        Some(tag) if tag.is_yaml_core_schema() => resolve_tagged_manifest_scalar(text, &tag.suffix),
        Some(tag) => Err(fail_tagged_manifest_scalar(text, &tag.suffix)),
        None if style == ScalarStyle::Plain => Ok(resolve_plain_manifest_scalar(text)),
        None => Ok(ManifestValue::Str(text.to_string())),
    }
}

/// Checks one collection tag against the collection kind it arrived on.
fn check_manifest_collection_tag(
    tag: &Option<Cow<'_, Tag>>,
    expected_suffix: &str,
) -> Result<(), String> {
    match tag {
        None => Ok(()),
        Some(tag) if tag.is_yaml_core_schema() && tag.suffix == expected_suffix => Ok(()),
        Some(tag) => Err(build_templated_text(
            keys::INVALID_MANIFEST_NODE_TAG_MESSAGE,
            &[("{suffix}", &tag.suffix)],
        )),
    }
}

/// Returns Python's `repr` spelling of one float value.
fn get_python_float_string(value: f64) -> String {
    if value.is_nan() {
        return keys::PYTHON_NAN_VALUE.to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            format!("{}{}", keys::NEGATIVE_SIGN, keys::PYTHON_INF_VALUE)
        } else {
            keys::PYTHON_INF_VALUE.to_string()
        };
    }
    let text = format!("{:?}", value);
    match text.split_once('e') {
        Some((head, exponent)) if !exponent.starts_with('-') && !exponent.starts_with('+') => {
            format!("{}{}{}", head, keys::PYTHON_EXPONENT_PREFIX, exponent)
        }
        _ => text,
    }
}

/// Returns Python's `str` spelling of one timestamp scalar.
fn get_python_timestamp_string(text: &str) -> String {
    let replaced = text.replace('T', " ");
    match replaced.strip_suffix('Z') {
        Some(head) => format!("{}{}", head, keys::UTC_TIMESTAMP_SUFFIX),
        None => replaced,
    }
}

/// Returns Python's `str` spelling of one manifest value, for error messages.
pub(crate) fn get_manifest_python_str(value: &ManifestValue) -> String {
    match value {
        ManifestValue::Str(text) => text.clone(),
        ManifestValue::Seq(_) | ManifestValue::Map(_) | ManifestValue::Bytes(_) => {
            get_manifest_python_repr(value)
        }
        ManifestValue::Null => keys::PYTHON_NONE_VALUE.to_string(),
        ManifestValue::Bool(true) => keys::PYTHON_TRUE_VALUE.to_string(),
        ManifestValue::Bool(false) => keys::PYTHON_FALSE_VALUE.to_string(),
        ManifestValue::Int(text) => text.clone(),
        ManifestValue::Float(number) => get_python_float_string(*number),
        ManifestValue::Timestamp(text) => get_python_timestamp_string(text),
    }
}

/// Returns Python's `repr` spelling of decoded binary data.
fn get_python_bytes_repr(data: &[u8]) -> String {
    let double_quoted = data.contains(&b'\'') && !data.contains(&b'"');
    let (prefix, quote, quote_byte) = if double_quoted {
        (keys::PYTHON_BYTES_DOUBLE_PREFIX, keys::DOUBLE_QUOTE, b'"')
    } else {
        (keys::PYTHON_BYTES_PREFIX, keys::SINGLE_QUOTE, b'\'')
    };
    let mut text = String::from(prefix);
    for &byte in data {
        match byte {
            b'\n' => text.push_str(keys::BYTE_ESCAPE_NEWLINE),
            b'\r' => text.push_str(keys::BYTE_ESCAPE_CARRIAGE),
            b'\t' => text.push_str(keys::BYTE_ESCAPE_TAB),
            b'\\' => text.push_str(keys::BYTE_ESCAPE_BACKSLASH),
            b if b == quote_byte => {
                text.push_str(keys::SINGLE_BACKSLASH);
                text.push_str(quote);
            }
            0x20..=0x7e => text.push(char::from(byte)),
            _ => {
                text.push_str(keys::BYTE_ESCAPE_HEX_PREFIX);
                text.push_str(&format!("{:02x}", byte));
            }
        }
    }
    text.push_str(quote);
    text
}

/// Returns Python's `repr` spelling of one manifest value inside a container.
fn get_manifest_python_repr(value: &ManifestValue) -> String {
    match value {
        ManifestValue::Str(text) => {
            format!("{}{}{}", keys::SINGLE_QUOTE, text, keys::SINGLE_QUOTE)
        }
        ManifestValue::Bytes(data) => get_python_bytes_repr(data),
        ManifestValue::Seq(items) => {
            let parts: Vec<String> = items.iter().map(get_manifest_python_repr).collect();
            format!(
                "{}{}{}",
                keys::OPEN_BRACKET,
                parts.join(keys::COMMA_SEPARATOR),
                keys::CLOSE_BRACKET
            )
        }
        ManifestValue::Map(entries) => {
            let parts: Vec<String> = entries
                .iter()
                .map(|(key, entry_value)| {
                    format!(
                        "{}{}{}",
                        get_manifest_python_repr(key),
                        keys::COLON_SPACE,
                        get_manifest_python_repr(entry_value)
                    )
                })
                .collect();
            format!(
                "{}{}{}",
                keys::OPEN_BRACE,
                parts.join(keys::COMMA_SEPARATOR),
                keys::CLOSE_BRACE
            )
        }
        other => get_manifest_python_str(other),
    }
}

/// Converts one manifest value to the JSON document the public API returns.
fn manifest_to_json(value: &ManifestValue) -> Value {
    match value {
        ManifestValue::Null => Value::Null,
        ManifestValue::Bool(flag) => Value::Bool(*flag),
        ManifestValue::Int(text) => match text.parse::<i64>() {
            Ok(number) => Value::from(number),
            Err(_) => match text.parse::<u64>() {
                Ok(number) => Value::from(number),
                Err(_) => Value::String(text.clone()),
            },
        },
        ManifestValue::Float(number) => match serde_json::Number::from_f64(*number) {
            Some(json_number) => Value::Number(json_number),
            None => Value::String(get_python_float_string(*number)),
        },
        ManifestValue::Timestamp(text) => Value::String(text.clone()),
        ManifestValue::Str(text) => Value::String(text.clone()),
        ManifestValue::Bytes(data) => Value::String(String::from_utf8_lossy(data).into_owned()),
        ManifestValue::Seq(items) => Value::Array(items.iter().map(manifest_to_json).collect()),
        ManifestValue::Map(entries) => {
            let mut object = Map::new();
            for (key, entry_value) in entries {
                object.insert(get_manifest_python_str(key), manifest_to_json(entry_value));
            }
            Value::Object(object)
        }
    }
}

/// Returns one entry of a manifest mapping by its string key.
pub(crate) fn get_manifest_map_value<'a>(
    value: &'a ManifestValue,
    key: &str,
) -> Option<&'a ManifestValue> {
    match value {
        ManifestValue::Map(entries) => entries
            .iter()
            .find(|(entry_key, _)| matches!(entry_key, ManifestValue::Str(text) if text == key))
            .map(|(_, entry_value)| entry_value),
        _ => None,
    }
}

/// Inserts one mapping entry, collapsing a duplicate key like Python's dict.
fn insert_manifest_entry(
    entries: &mut Vec<(ManifestValue, ManifestValue)>,
    key: ManifestValue,
    value: ManifestValue,
) {
    for (existing_key, existing_value) in entries.iter_mut() {
        if *existing_key == key {
            *existing_value = value;
            return;
        }
    }
    entries.push((key, value));
}

impl<'input> ManifestBuilder<'input> {
    /// Builds a builder over one collected event stream.
    fn new(events: Vec<Event<'input>>) -> Self {
        ManifestBuilder {
            events,
            position: 0,
            anchors: HashMap::new(),
        }
    }

    /// Returns the next unconsumed event, when one remains.
    fn peek_event(&self) -> Option<&Event<'input>> {
        self.events.get(self.position)
    }

    /// Consumes and returns the next event, when one remains.
    fn next_builder_event(&mut self) -> Option<Event<'input>> {
        let event = self.events.get(self.position)?.clone();
        self.position += 1;
        Some(event)
    }

    /// Registers one anchored value for later aliases.
    fn register_anchor(&mut self, anchor_id: usize, value: &ManifestValue) {
        if anchor_id > 0 {
            self.anchors.insert(anchor_id, value.clone());
        }
    }

    /// Builds the single document of the stream.
    fn build_document(&mut self) -> Result<ManifestValue, String> {
        match self.next_builder_event() {
            Some(Event::DocumentStart(_)) => {}
            Some(Event::StreamStart) => match self.next_builder_event() {
                Some(Event::DocumentStart(_)) => {}
                Some(_) => return Ok(ManifestValue::Null),
                None => return Ok(ManifestValue::Null),
            },
            _ => return Ok(ManifestValue::Null),
        }
        let value = self.build_value()?;
        match self.peek_event() {
            Some(Event::DocumentStart(_)) => {
                Err("expected a single document in the stream".to_string())
            }
            _ => Ok(value),
        }
    }

    /// Builds one value from the next events.
    fn build_value(&mut self) -> Result<ManifestValue, String> {
        match self.next_builder_event() {
            Some(Event::Scalar(text, style, anchor_id, tag)) => {
                let value = resolve_manifest_scalar(&text, style, tag.as_ref())?;
                self.register_anchor(anchor_id, &value);
                Ok(value)
            }
            Some(Event::Alias(anchor_id)) => Ok(self
                .anchors
                .get(&anchor_id)
                .cloned()
                .unwrap_or(ManifestValue::Null)),
            Some(Event::SequenceStart(anchor_id, tag)) => {
                check_manifest_collection_tag(&tag, keys::YAML_TAG_SEQ_SUFFIX)?;
                self.build_sequence(anchor_id)
            }
            Some(Event::MappingStart(anchor_id, tag)) => {
                check_manifest_collection_tag(&tag, keys::YAML_TAG_MAP_SUFFIX)?;
                self.build_mapping(anchor_id)
            }
            _ => Ok(ManifestValue::Null),
        }
    }

    /// Builds one sequence until its end event.
    fn build_sequence(&mut self, anchor_id: usize) -> Result<ManifestValue, String> {
        let mut items = Vec::new();
        loop {
            match self.peek_event() {
                Some(Event::SequenceEnd) => {
                    self.next_builder_event();
                    break;
                }
                Some(_) => items.push(self.build_value()?),
                None => break,
            }
        }
        let value = ManifestValue::Seq(items);
        self.register_anchor(anchor_id, &value);
        Ok(value)
    }

    /// Builds one mapping until its end event.
    fn build_mapping(&mut self, anchor_id: usize) -> Result<ManifestValue, String> {
        let mut entries = Vec::new();
        loop {
            match self.peek_event() {
                Some(Event::MappingEnd) => {
                    self.next_builder_event();
                    break;
                }
                Some(_) => {
                    let key = self.build_value()?;
                    let entry_value = match self.peek_event() {
                        Some(Event::MappingEnd) => ManifestValue::Null,
                        _ => self.build_value()?,
                    };
                    insert_manifest_entry(&mut entries, key, entry_value);
                }
                None => break,
            }
        }
        let value = ManifestValue::Map(entries);
        self.register_anchor(anchor_id, &value);
        Ok(value)
    }
}

/// Collects every parser event of one manifest text.
fn collect_manifest_events(text: &str) -> Result<Vec<Event<'_>>, String> {
    let mut parser = Parser::new_from_str(text);
    let mut events = Vec::new();
    loop {
        match parser.next_event() {
            Some(Ok((event, _span))) => {
                let is_end = matches!(event, Event::StreamEnd);
                events.push(event);
                if is_end {
                    break;
                }
            }
            Some(Err(error)) => return Err(error.to_string()),
            None => break,
        }
    }
    Ok(events)
}

/// Parses one manifest text into a PyYAML-faithful value tree.
fn parse_manifest_document(text: &str) -> Result<ManifestValue, String> {
    let events = collect_manifest_events(text)?;
    ManifestBuilder::new(events).build_document()
}

/// Wraps one service manifest read or parse failure like the Python engine.
fn fail_service_manifest_read(path: &Path, error: &str) -> ConfigError {
    fail(build_templated_text(
        keys::SERVICE_MANIFEST_READ_MESSAGE,
        &[("{path}", &path.display().to_string()), ("{error}", error)],
    ))
}

/// Loads one workload's blueprint directory and manifest value tree.
fn load_manifest_tree(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Option<(PathBuf, ManifestValue)>, ConfigError> {
    let directory = match blueprint_directory(config, repository_root, project) {
        Some(directory) => directory,
        None => return Ok(None),
    };
    let path = directory.join(keys::SERVICE_MANIFEST_FILENAME);
    if !path.is_file() {
        return Ok(Some((directory, ManifestValue::Map(Vec::new()))));
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => return Err(fail_service_manifest_read(&path, &error.to_string())),
    };
    let document = match parse_manifest_document(&text) {
        Ok(document) => document,
        Err(error) => return Err(fail_service_manifest_read(&path, &error)),
    };
    if matches!(document, ManifestValue::Null) {
        return Ok(Some((directory, ManifestValue::Map(Vec::new()))));
    }
    if !matches!(document, ManifestValue::Map(_)) {
        return Err(fail(build_templated_text(
            keys::SERVICE_MANIFEST_MAPPING_MESSAGE,
            &[("{path}", &path.display().to_string())],
        )));
    }
    Ok(Some((directory, document)))
}

/// Loads a workload's blueprint directory and optional `service.yaml`.
///
/// Generic blueprints resolve from `<repository_root>/platform/blueprints`
/// after the configured blueprint overlay directories.
pub fn blueprint_service(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Option<(PathBuf, Value)>, ConfigError> {
    match load_manifest_tree(config, repository_root, project)? {
        Some((directory, document)) => Ok(Some((directory, manifest_to_json(&document)))),
        None => Ok(None),
    }
}

/// Loads a workload's blueprint directory and typed `service.yaml` values.
///
/// The typed counterpart of [`blueprint_service`]: timestamp and binary
/// scalars keep their YAML kinds instead of collapsing to JSON strings.
pub(crate) fn blueprint_service_manifest(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Option<(PathBuf, ManifestValue)>, ConfigError> {
    load_manifest_tree(config, repository_root, project)
}

/// Returns and validates optional `service.yaml` env templates.
pub fn blueprint_env_values(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Map<String, Value>, ConfigError> {
    let (directory, document) = match load_manifest_tree(config, repository_root, project)? {
        Some(pair) => pair,
        None => return Ok(Map::new()),
    };
    let env = match get_manifest_map_value(&document, keys::ENV_KEY) {
        None => return Ok(Map::new()),
        Some(ManifestValue::Null) => return Ok(Map::new()),
        Some(value) => value.clone(),
    };
    let path_text = directory
        .join(keys::SERVICE_MANIFEST_FILENAME)
        .display()
        .to_string();
    let env_entries = match &env {
        ManifestValue::Map(entries) => entries.clone(),
        _ => {
            return Err(fail(build_templated_text(
                keys::BLUEPRINT_ENV_MAPPING_MESSAGE,
                &[("{path}", &path_text)],
            )));
        }
    };
    let mut values = Map::new();
    for (key, value) in &env_entries {
        let key_text = match key {
            ManifestValue::Str(text) if get_env_key_pattern().is_match(text) => text.clone(),
            other => {
                return Err(fail(build_templated_text(
                    keys::BLUEPRINT_ENV_KEY_MESSAGE,
                    &[
                        ("{path}", &path_text),
                        ("{key}", &get_manifest_python_str(other)),
                    ],
                )));
            }
        };
        match value {
            ManifestValue::Str(text) => {
                values.insert(key_text, Value::String(text.clone()));
            }
            _ => {
                return Err(fail(build_templated_text(
                    keys::BLUEPRINT_ENV_VALUE_MESSAGE,
                    &[("{path}", &path_text), ("{key}", &key_text)],
                )));
            }
        }
    }
    Ok(values)
}

/// Locates a workload blueprint's Compose file, when one exists.
pub fn blueprint_compose_path(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<Option<PathBuf>, ConfigError> {
    let (directory, document) = match load_manifest_tree(config, repository_root, project)? {
        Some(pair) => pair,
        None => return Ok(None),
    };
    if let Some(ManifestValue::Str(compose)) = get_manifest_map_value(&document, keys::COMPOSE_KEY)
    {
        let candidate = directory.join(compose);
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
    }
    for name in keys::BLUEPRINT_COMPOSE_FILENAMES {
        let candidate = directory.join(name);
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

/// Returns the full registry image reference for one workload.
pub fn resolve_workload_image(config: &Config, workload: &Value) -> Result<String, ConfigError> {
    let image = match workload.get(keys::IMAGE_KEY).and_then(Value::as_str) {
        Some(image) => image.to_string(),
        None => return Err(fail(keys::WORKLOAD_NO_IMAGE_MESSAGE)),
    };
    if image_is_registry_qualified(&image) {
        return Ok(image);
    }
    let registry = config
        .instance
        .get(keys::FORGE_KEY)
        .and_then(|forge| forge.get(keys::REGISTRY_KEY))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    match registry {
        Some(registry) => Ok(build_templated_text(
            keys::REGISTRY_IMAGE_FORMAT,
            &[("{registry}", registry), ("{image}", &image)],
        )),
        None => Err(fail(build_templated_text(
            keys::IMAGE_NOT_REGISTRY_QUALIFIED_MESSAGE,
            &[("{image}", &image)],
        ))),
    }
}

/// Returns one mapping field cloned, empty when absent or not a mapping.
fn get_mapping_clone(value: &Value, key: &str) -> Map<String, Value> {
    value
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// Returns the env keys one blueprint Compose file requires.
fn get_required_env_keys(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<BTreeSet<String>, ConfigError> {
    let compose_path = match blueprint_compose_path(config, repository_root, project)? {
        Some(path) => path,
        None => return Ok(BTreeSet::new()),
    };
    let text = match std::fs::read_to_string(&compose_path) {
        Ok(text) => text,
        Err(error) => {
            return Err(fail(build_templated_text(
                keys::PATH_ERROR_MESSAGE,
                &[
                    ("{path}", &compose_path.display().to_string()),
                    ("{error}", &error.to_string()),
                ],
            )));
        }
    };
    let pattern = get_required_env_reference_pattern();
    let mut required_keys = BTreeSet::new();
    for captures in pattern.captures_iter(&text) {
        if let Some(key) = captures.get(1) {
            required_keys.insert(key.as_str().to_string());
        }
    }
    Ok(required_keys)
}

/// Resolves one workload env key from workload env, blueprint env or builtins.
fn resolve_workload_env_key(
    config: &Config,
    project: &str,
    key: &str,
    blueprint_env: &Map<String, Value>,
    workload_env: &Map<String, Value>,
) -> Result<Option<String>, ConfigError> {
    if let Some(value) = workload_env.get(key) {
        return Ok(Some(expand_env_template(
            config,
            project,
            key,
            value.as_str().unwrap_or_default(),
        )?));
    }
    if let Some(value) = blueprint_env.get(key) {
        return Ok(Some(expand_env_template(
            config,
            project,
            key,
            value.as_str().unwrap_or_default(),
        )?));
    }
    builtin_env_value(config, project, key)
}

/// Collects one workload's resolved env values in Python resolution order.
fn collect_workload_env_values(
    config: &Config,
    project: &str,
    required_keys: &BTreeSet<String>,
    blueprint_env: &Map<String, Value>,
    workload_env: &Map<String, Value>,
) -> Result<BTreeMap<String, String>, ConfigError> {
    let mut values = BTreeMap::new();
    for key in required_keys {
        if let Some(value) =
            resolve_workload_env_key(config, project, key, blueprint_env, workload_env)?
        {
            values.insert(key.clone(), value);
        }
    }
    for key in blueprint_env.keys() {
        if values.contains_key(key) {
            continue;
        }
        if let Some(value) =
            resolve_workload_env_key(config, project, key, blueprint_env, workload_env)?
        {
            values.insert(key.clone(), value);
        }
    }
    for key in workload_env.keys() {
        if let Some(value) =
            resolve_workload_env_key(config, project, key, blueprint_env, workload_env)?
        {
            values.insert(key.clone(), value);
        }
    }
    Ok(values)
}

/// Adds the resolved `IMAGE` env value when the workload declares or requires one.
fn append_workload_image(
    config: &Config,
    project: &str,
    workload: &Value,
    required_keys: &BTreeSet<String>,
    values: &mut BTreeMap<String, String>,
) -> Result<(), ConfigError> {
    let has_image = get_present_field(workload, keys::IMAGE_KEY).is_some();
    if !has_image && !required_keys.contains(keys::IMAGE_ENVIRONMENT_KEY) {
        return Ok(());
    }
    if !has_image {
        return Err(fail(build_templated_text(
            keys::IMAGE_REFERENCED_MESSAGE,
            &[("{project}", project)],
        )));
    }
    values.insert(
        keys::IMAGE_ENVIRONMENT_KEY.to_string(),
        resolve_workload_image(config, workload)?,
    );
    Ok(())
}

/// Builds the plain sorted `KEY=VALUE` file for one pipeline workload.
pub fn render_workload_env(
    config: &Config,
    repository_root: &Path,
    project: &str,
) -> Result<String, ConfigError> {
    let required_keys = get_required_env_keys(config, repository_root, project)?;
    let workload = match config.workloads.get(project) {
        Some(workload) => workload.clone(),
        None => {
            return Err(fail(build_templated_text(
                keys::MISSING_WORKLOAD_MESSAGE,
                &[("{project}", project)],
            )));
        }
    };
    let blueprint_env = blueprint_env_values(config, repository_root, project)?;
    let workload_env = get_mapping_clone(&workload, keys::ENV_KEY);
    let mut values = collect_workload_env_values(
        config,
        project,
        &required_keys,
        &blueprint_env,
        &workload_env,
    )?;
    append_workload_image(config, project, &workload, &required_keys, &mut values)?;
    let lines: Vec<String> = values
        .iter()
        .map(|(key, value)| {
            format!(
                "{}{}",
                build_templated_text(
                    keys::WORKLOAD_ENV_LINE_FORMAT,
                    &[("{key}", key), ("{value}", value)],
                ),
                keys::LINE_ENDING
            )
        })
        .collect();
    Ok(lines.concat())
}

/// Chooses the Otti route label alias for one route.
pub fn route_label_alias(route: &Value) -> Result<String, ConfigError> {
    if get_present_field(route, keys::LABEL_KEY).is_some() {
        return Ok(get_string_field(route, keys::LABEL_KEY));
    }
    if get_present_field(route, keys::NAME_KEY).is_some() {
        return Ok(get_string_field(route, keys::NAME_KEY));
    }
    if get_present_field(route, keys::COMPOSE_KEY).is_some() {
        let hostname = get_string_field(route, keys::HOSTNAME_KEY);
        return Ok(hostname
            .split(keys::DOT)
            .next()
            .unwrap_or_default()
            .to_string());
    }
    Err(fail(build_templated_text(
        keys::ROUTE_NO_LABEL_ALIAS_MESSAGE,
        &[("{hostname}", &get_string_field(route, keys::HOSTNAME_KEY))],
    )))
}

/// Returns the Otti route note for one route.
pub fn route_note(route: &Value) -> String {
    if get_present_field(route, keys::NOTE_KEY).is_some() {
        return get_string_field(route, keys::NOTE_KEY);
    }
    if get_string_field(route, keys::ACCESS_KEY) == keys::ACCESS_NATIVE {
        return format!(
            "{}{}",
            keys::ROUTE_NOTE_PREFIX,
            get_string_field(route, keys::NATIVE_REASON_KEY)
        );
    }
    keys::ROUTE_NOTE_BROWSER_MFA.to_string()
}

/// Returns the Compose project and service a route targets, when any.
pub fn route_workload_target(route: &Value) -> Option<(String, String)> {
    if let Some(compose) = get_present_field(route, keys::COMPOSE_KEY) {
        return Some((
            get_string_field(compose, keys::PROJECT_KEY),
            get_string_field(compose, keys::SERVICE_KEY),
        ));
    }
    if let Some(workload) = get_present_field(route, keys::WORKLOAD_KEY) {
        return Some((
            get_string_field(workload, keys::PROJECT_KEY),
            get_string_field(workload, keys::SERVICE_KEY),
        ));
    }
    None
}

/// Merges labels for one service in a workload Compose override.
pub fn add_label_group(
    services: &mut Map<String, Value>,
    service_name: &str,
    labels: &Map<String, Value>,
) {
    let target = services
        .entry(service_name.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(target_object) = target.as_object_mut() {
        for (key, value) in labels {
            target_object.insert(key.clone(), value.clone());
        }
    }
}

/// Returns every configured route document, empty when routes are absent.
fn get_configured_routes(config: &Config) -> Vec<Value> {
    match &config.routes {
        Some(routes) => get_route_documents(routes).to_vec(),
        None => Vec::new(),
    }
}

/// Appends one route's Otti labels to its target service override.
fn append_route_override_labels(
    config: &Config,
    route: &Value,
    project: &str,
    services: &mut Map<String, Value>,
    compose_route_project: &mut bool,
) -> Result<(), ConfigError> {
    let target = match route_workload_target(route) {
        Some(target) => target,
        None => return Ok(()),
    };
    if target.0 != project {
        return Ok(());
    }
    let alias = route_label_alias(route)?;
    let mut labels = Map::new();
    labels.insert(
        build_route_label_key(&alias, keys::HOST_KEY),
        Value::String(get_string_field(route, keys::HOSTNAME_KEY)),
    );
    labels.insert(
        build_route_label_key(&alias, keys::VIA_KEY),
        Value::String(route_via_chain(config, route)),
    );
    labels.insert(
        build_route_label_key(&alias, keys::NOTE_KEY),
        Value::String(route_note(route)),
    );
    add_label_group(services, &target.1, &labels);
    if let Some(compose) = get_present_field(route, keys::COMPOSE_KEY)
        && get_string_field(compose, keys::PROJECT_KEY) == project
    {
        *compose_route_project = true;
    }
    Ok(())
}

/// Appends the Traefik Compose override labels of one project.
fn append_traefik_override_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
) -> Result<(), ConfigError> {
    let document = build_compose_override(config, project)?;
    let traefik_services = match document.get(keys::SERVICES_KEY).and_then(Value::as_object) {
        Some(services) => services.clone(),
        None => return Ok(()),
    };
    for (service_name, service_spec) in &traefik_services {
        if let Some(labels) = service_spec
            .get(keys::LABELS_KEY)
            .and_then(Value::as_object)
        {
            add_label_group(services, service_name, labels);
        }
    }
    Ok(())
}

/// Appends the Otti server mesh URL label and port mapping of its project.
fn append_otti_server_mesh_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
    service_ports: &mut BTreeMap<String, Vec<String>>,
) -> Result<(), ConfigError> {
    if project != keys::OTTI_SERVER_PROJECT {
        return Ok(());
    }
    let host = workload_host(config, project)?;
    let mesh_ip = match host
        .get(keys::ADDRESSES_KEY)
        .and_then(|addresses| addresses.get(keys::MESH_KEY))
        .and_then(Value::as_str)
    {
        Some(mesh_ip) => mesh_ip.to_string(),
        None => return Ok(()),
    };
    let port = keys::OTTI_SERVER_PORT.to_string();
    let mut labels = Map::new();
    labels.insert(
        keys::OTTI_SERVER_MESH_URL_LABEL.to_string(),
        Value::String(build_templated_text(
            keys::OTTI_SERVER_MESH_URL_FORMAT,
            &[("{mesh_ip}", &mesh_ip), ("{port}", &port)],
        )),
    );
    add_label_group(services, keys::OTTI_SERVER_PROJECT, &labels);
    service_ports.insert(
        keys::OTTI_SERVER_PROJECT.to_string(),
        vec![build_templated_text(
            keys::OTTI_SERVER_PORT_MAPPING_FORMAT,
            &[("{mesh_ip}", &mesh_ip), ("{port}", &port)],
        )],
    );
    Ok(())
}

/// Returns whether one host runs the Docker Alloy collector.
fn is_docker_alloy_host(host: &Value) -> bool {
    match get_present_field(host, keys::MONITORING_KEY) {
        Some(monitoring) => {
            monitoring
                .get(keys::MONITORING_ALLOY_KEY)
                .and_then(Value::as_str)
                == Some(keys::ALLOY_DOCKER)
        }
        None => false,
    }
}

/// Appends one service's Alloy dependency labels for every Docker host.
fn append_alloy_dependency_labels(
    services: &mut Map<String, Value>,
    docker_hosts: &[String],
    service_name: &str,
    note: &str,
) {
    let mut labels = Map::new();
    for host_id in docker_hosts {
        labels.insert(
            build_templated_text(
                keys::ALLOY_DEPENDENCY_KEY_FORMAT,
                &[("{host}", host_id), ("{part}", keys::TARGET_KEY)],
            ),
            Value::String(build_templated_text(
                keys::ALLOY_TARGET_FORMAT,
                &[("{host}", host_id)],
            )),
        );
        labels.insert(
            build_templated_text(
                keys::ALLOY_DEPENDENCY_KEY_FORMAT,
                &[("{host}", host_id), ("{part}", keys::NOTE_KEY)],
            ),
            Value::String(note.to_string()),
        );
    }
    add_label_group(services, service_name, &labels);
}

/// Appends the Alloy dependency labels of the observability project.
fn append_observability_alloy_labels(
    config: &Config,
    project: &str,
    services: &mut Map<String, Value>,
) {
    if project != keys::OBSERVABILITY_PROJECT {
        return;
    }
    let docker_hosts: Vec<String> = config
        .hosts
        .iter()
        .filter(|host| is_docker_alloy_host(host))
        .map(|host| get_string_field(host, keys::ID_KEY))
        .collect();
    if docker_hosts.is_empty() {
        return;
    }
    append_alloy_dependency_labels(
        services,
        &docker_hosts,
        keys::LOKI_JOB_NAME,
        keys::ALLOY_LOKI_NOTE,
    );
    append_alloy_dependency_labels(
        services,
        &docker_hosts,
        keys::PROMETHEUS_JOB_NAME,
        keys::ALLOY_PROMETHEUS_NOTE,
    );
}

/// Builds the final Compose override document from merged service specs.
fn build_override_document(
    services: &Map<String, Value>,
    service_ports: &BTreeMap<String, Vec<String>>,
) -> Option<Value> {
    let service_names: BTreeSet<&String> = services.keys().chain(service_ports.keys()).collect();
    if service_names.is_empty() {
        return None;
    }
    let mut override_services = Map::new();
    for service_name in service_names {
        let mut spec = Map::new();
        if let Some(labels) = services.get(service_name) {
            spec.insert(keys::LABELS_KEY.to_string(), labels.clone());
        }
        if let Some(ports) = service_ports.get(service_name) {
            spec.insert(
                keys::PORTS_KEY.to_string(),
                Value::Array(
                    ports
                        .iter()
                        .map(|port| Value::String(port.clone()))
                        .collect(),
                ),
            );
        }
        override_services.insert(service_name.clone(), Value::Object(spec));
    }
    Some(build_object(vec![(
        keys::SERVICES_KEY,
        Value::Object(override_services),
    )]))
}

/// Builds one workload's dynamic Otti route, alloy and optional mesh override.
pub fn build_workload_override_dict(
    config: &Config,
    project: &str,
) -> Result<Option<Value>, ConfigError> {
    let mut services = Map::new();
    let mut service_ports = BTreeMap::new();
    let mut compose_route_project = false;
    for route in get_configured_routes(config) {
        append_route_override_labels(
            config,
            &route,
            project,
            &mut services,
            &mut compose_route_project,
        )?;
    }
    if compose_route_project {
        append_traefik_override_labels(config, project, &mut services)?;
    }
    append_otti_server_mesh_labels(config, project, &mut services, &mut service_ports)?;
    append_observability_alloy_labels(config, project, &mut services);
    Ok(build_override_document(&services, &service_ports))
}

/// Builds one blackbox relabel rule in Python document order.
fn build_relabel_rule(
    source_labels: Option<&[&str]>,
    target_label: &str,
    replacement: Option<&str>,
) -> Value {
    let mut entries: Vec<(&str, Value)> = Vec::new();
    if let Some(source_labels) = source_labels {
        entries.push((
            keys::SOURCE_LABELS_KEY,
            Value::Array(
                source_labels
                    .iter()
                    .map(|label| Value::String(label.to_string()))
                    .collect(),
            ),
        ));
    }
    entries.push((
        keys::TARGET_LABEL_KEY,
        Value::String(target_label.to_string()),
    ));
    if let Some(replacement) = replacement {
        entries.push((
            keys::REPLACEMENT_KEY,
            Value::String(replacement.to_string()),
        ));
    }
    build_object(entries)
}

/// Builds the blackbox exporter's relabel rules.
fn build_blackbox_relabel_configs() -> Vec<Value> {
    vec![
        build_relabel_rule(
            Some(&[keys::BLACKBOX_ADDRESS_LABEL]),
            keys::PARAM_TARGET_LABEL,
            None,
        ),
        build_relabel_rule(Some(&[keys::MODULE_KEY]), keys::PARAM_MODULE_LABEL, None),
        build_relabel_rule(
            Some(&[keys::PARAM_TARGET_LABEL]),
            keys::SCHEMA_INSTANCE,
            None,
        ),
        build_relabel_rule(
            None,
            keys::BLACKBOX_ADDRESS_LABEL,
            Some(keys::BLACKBOX_REPLACEMENT),
        ),
    ]
}

/// Builds the blackbox scrape job.
fn build_blackbox_job() -> Value {
    build_object(vec![
        (
            keys::JOB_NAME_KEY,
            Value::String(keys::BLACKBOX_JOB_NAME.to_string()),
        ),
        (
            keys::METRICS_PATH_KEY,
            Value::String(keys::PROBE_METRICS_PATH.to_string()),
        ),
        (
            keys::SCRAPE_INTERVAL_KEY,
            Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
        ),
        (
            keys::FILE_SD_CONFIGS_KEY,
            Value::Array(vec![build_object(vec![(
                keys::FILES_KEY,
                Value::Array(vec![Value::String(
                    keys::PROMETHEUS_TARGETS_FILE.to_string(),
                )]),
            )])]),
        ),
        (
            keys::RELABEL_CONFIGS_KEY,
            Value::Array(build_blackbox_relabel_configs()),
        ),
    ])
}

/// Builds one Prometheus job with a single static target.
fn build_static_config_job(job_name: &str, target: &str) -> Value {
    build_object(vec![
        (keys::JOB_NAME_KEY, Value::String(job_name.to_string())),
        (
            keys::STATIC_CONFIGS_KEY,
            Value::Array(vec![build_object(vec![(
                keys::TARGETS_KEY,
                Value::Array(vec![Value::String(target.to_string())]),
            )])]),
        ),
    ])
}

/// Appends the node-exporter job when any host publishes one.
fn append_unix_job(config: &Config, jobs: &mut Vec<Value>) -> Result<(), ConfigError> {
    let mut unix_targets = Vec::new();
    for host in &config.hosts {
        let monitoring = match get_present_field(host, keys::MONITORING_KEY) {
            Some(monitoring) => monitoring,
            None => continue,
        };
        let job_host = match monitoring
            .get(keys::NODE_EXPORTER_JOB_HOST_KEY)
            .and_then(Value::as_str)
        {
            Some(job_host) => job_host.to_string(),
            None => continue,
        };
        let ip = require_address(host, keys::LAN_KEY, keys::NODE_EXPORTER_JOB_HOST_KEY)?;
        unix_targets.push(build_object(vec![
            (
                keys::TARGETS_KEY,
                Value::Array(vec![Value::String(build_templated_text(
                    keys::NODE_EXPORTER_TARGET_FORMAT,
                    &[("{ip}", &ip)],
                ))]),
            ),
            (
                keys::LABELS_KEY,
                build_object(vec![(keys::HOST_KEY, Value::String(job_host))]),
            ),
        ]));
    }
    if !unix_targets.is_empty() {
        jobs.push(build_object(vec![
            (
                keys::JOB_NAME_KEY,
                Value::String(keys::UNIX_JOB_NAME.to_string()),
            ),
            (keys::STATIC_CONFIGS_KEY, Value::Array(unix_targets)),
        ]));
    }
    Ok(())
}

/// Returns one scrape port as plain text.
fn get_port_text(scrape: &Value) -> String {
    match scrape.get(keys::PORT_KEY) {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

/// Builds one workload scrape job.
fn build_workload_scrape_job(
    config: &Config,
    project: &str,
    scrape: &Value,
) -> Result<Value, ConfigError> {
    let scrape_host = workload_host(config, project)?;
    let purpose = build_templated_text(keys::SCRAPE_PURPOSE_FORMAT, &[("{project}", project)]);
    let ip = require_address(&scrape_host, keys::LAN_KEY, &purpose)?;
    let target = build_templated_text(
        keys::SCRAPE_TARGET_FORMAT,
        &[("{ip}", &ip), ("{port}", &get_port_text(scrape))],
    );
    let mut static_config = Map::new();
    static_config.insert(
        keys::TARGETS_KEY.to_string(),
        Value::Array(vec![Value::String(target)]),
    );
    if let Some(labels) = scrape.get(keys::LABELS_KEY).and_then(Value::as_object)
        && !labels.is_empty()
    {
        static_config.insert(keys::LABELS_KEY.to_string(), Value::Object(labels.clone()));
    }
    Ok(build_object(vec![
        (
            keys::JOB_NAME_KEY,
            Value::String(get_string_field(scrape, keys::JOB_KEY)),
        ),
        (
            keys::STATIC_CONFIGS_KEY,
            Value::Array(vec![Value::Object(static_config)]),
        ),
    ]))
}

/// Appends one scrape job per pipeline workload declaring one.
fn append_workload_scrape_jobs(config: &Config, jobs: &mut Vec<Value>) -> Result<(), ConfigError> {
    for (project, workload) in &config.workloads {
        let scrape = match get_present_field(workload, keys::SCRAPE_KEY) {
            Some(scrape) => scrape.clone(),
            None => continue,
        };
        let mode = workload
            .get(keys::MODE_KEY)
            .and_then(Value::as_str)
            .unwrap_or(keys::WORKLOAD_MODE_PIPELINE);
        if mode != keys::WORKLOAD_MODE_PIPELINE {
            continue;
        }
        jobs.push(build_workload_scrape_job(config, project, &scrape)?);
    }
    Ok(())
}

/// Builds the Prometheus configuration document from its scrape jobs.
fn build_prometheus_document(jobs: Vec<Value>) -> Value {
    build_object(vec![
        (
            keys::GLOBAL_KEY,
            build_object(vec![
                (
                    keys::SCRAPE_INTERVAL_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
                ),
                (
                    keys::SCRAPE_TIMEOUT_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_TIMEOUT.to_string()),
                ),
                (
                    keys::EVALUATION_INTERVAL_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
                ),
            ]),
        ),
        (
            keys::RULE_FILES_KEY,
            Value::Array(vec![Value::String(keys::PROMETHEUS_RULES_FILE.to_string())]),
        ),
        (keys::SCRAPE_CONFIGS_KEY, Value::Array(jobs)),
    ])
}

/// Renders the clean Prometheus configuration for the observability project.
pub fn render_observability_prometheus(config: &Config) -> Result<String, ConfigError> {
    let mut jobs = vec![
        build_blackbox_job(),
        build_static_config_job(keys::PROMETHEUS_JOB_NAME, keys::LOCALHOST_PROMETHEUS_TARGET),
        build_static_config_job(keys::LOKI_JOB_NAME, keys::LOKI_PROMETHEUS_TARGET),
        build_static_config_job(keys::GRAFANA_KEY, keys::GRAFANA_PROMETHEUS_TARGET),
    ];
    append_unix_job(config, &mut jobs)?;
    append_workload_scrape_jobs(config, &mut jobs)?;
    yaml_document_text(&build_prometheus_document(jobs))
}

/// Renders the edge `public.alloy` scrape config from its template.
pub fn render_public_alloy(config: &Config, repository_root: &Path) -> Result<String, ConfigError> {
    let template_path = repository_root.join(keys::OBSERVABILITY_TEMPLATE_PATH);
    let template = match std::fs::read_to_string(&template_path) {
        Ok(template) => template,
        Err(error) => {
            return Err(fail(build_templated_text(
                keys::PATH_ERROR_MESSAGE,
                &[
                    ("{path}", &template_path.display().to_string()),
                    ("{error}", &error.to_string()),
                ],
            )));
        }
    };
    let domain = match config
        .instance
        .get(keys::PUBLIC_DOMAIN_KEY)
        .and_then(Value::as_str)
    {
        Some(domain) => domain.to_string(),
        None => require_zone(config, keys::OUTPUT_AGENT_PUBLIC_ALLOY)?,
    };
    let escaped_domain = domain.replace(keys::DOT, keys::ESCAPED_DOT);
    Ok(template.replace(keys::ZONE_REGEX_PLACEHOLDER, &escaped_domain))
}

/// Returns whether one instance key is present, even when null.
fn instance_has_key(config: &Config, key: &str) -> bool {
    config
        .instance
        .as_object()
        .map(|instance| instance.contains_key(key))
        .unwrap_or(false)
}

/// Renders every workload and observability-agent output.
pub fn render_workload_outputs(
    config: &Config,
    repository_root: &Path,
) -> Result<RenderedOutputs, ConfigError> {
    let mut outputs = RenderedOutputs::new();
    for (project, workload) in &config.workloads {
        if get_string_field(workload, keys::MODE_KEY) != keys::WORKLOAD_MODE_PIPELINE {
            continue;
        }
        let env_path = build_templated_text(
            keys::WORKLOAD_OUTPUT_PATH_FORMAT,
            &[
                ("{prefix}", keys::OUTPUT_WORKLOAD_PREFIX),
                ("{project}", project),
                ("{filename}", keys::OUTPUT_WORKLOAD_ENV_FILENAME),
            ],
        );
        outputs.insert(
            env_path,
            render_workload_env(config, repository_root, project)?,
        );
        if let Some(override_document) = build_workload_override_dict(config, project)? {
            let override_path = build_templated_text(
                keys::WORKLOAD_OUTPUT_PATH_FORMAT,
                &[
                    ("{prefix}", keys::OUTPUT_WORKLOAD_PREFIX),
                    ("{project}", project),
                    ("{filename}", keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME),
                ],
            );
            outputs.insert(override_path, yaml_document_text(&override_document)?);
        }
    }
    if instance_has_key(config, keys::PUBLIC_DOMAIN_KEY) || instance_has_key(config, keys::ZONE_KEY)
    {
        outputs.insert(
            keys::OUTPUT_AGENT_PUBLIC_ALLOY.to_string(),
            render_public_alloy(config, repository_root)?,
        );
    }
    if config.workloads.contains_key(keys::OBSERVABILITY_PROJECT) {
        outputs.insert(
            keys::OUTPUT_OBSERVABILITY_PROMETHEUS.to_string(),
            render_observability_prometheus(config)?,
        );
    }
    Ok(outputs)
}
