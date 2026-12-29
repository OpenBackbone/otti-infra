use crate::config::{Config, local_probe_target};
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::format::{format_yaml_scalar, join_lines};
use crate::render::value::{get_optional_string_field_value, get_present_field, get_string_field};
use crate::text::build_templated_text;
use serde_json::{Map, Value};

/// Chooses the service label for an external probe derived from a route.
pub fn external_probe_service(route: &Value) -> String {
    if let Some(service) = get_optional_string_field_value(route, keys::PROBE_SERVICE_KEY) {
        return service;
    }
    match get_present_field(route, keys::COMPOSE_KEY) {
        Some(compose) => get_string_field(compose, keys::PROJECT_KEY),
        None => get_string_field(route, keys::NAME_KEY),
    }
}

/// Builds local and route-derived external probe entries.
pub fn build_probe_entries(config: &Config) -> Result<Vec<Value>, ConfigError> {
    let mut entries = Vec::new();
    for probe in &config.probes {
        entries.push(build_local_probe_entry(config, probe)?);
    }
    if let Some(routes) = &config.routes {
        for route in crate::config::get_route_documents(routes) {
            entries.push(build_external_probe_entry(route));
        }
    }
    Ok(entries)
}

/// Builds one local probe entry.
fn build_local_probe_entry(config: &Config, probe: &Value) -> Result<Value, ConfigError> {
    let cleanup_host = match get_optional_string_field_value(probe, keys::HOST_KEY) {
        Some(host_id) => config.hosts_by_id.get(&host_id),
        None => None,
    };
    let mut entry = Map::new();
    entry.insert(
        keys::TARGET_KEY.to_string(),
        Value::String(local_probe_target(cleanup_host, probe)?),
    );
    entry.insert(
        keys::SERVICE_KEY.to_string(),
        Value::String(get_string_field(probe, keys::SERVICE_KEY)),
    );
    entry.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::KIND_LOCAL.to_string()),
    );
    entry.insert(
        keys::MODULE_KEY.to_string(),
        Value::String(get_string_field(probe, keys::MODULE_KEY)),
    );
    Ok(Value::Object(entry))
}

/// Builds one external probe entry derived from a route.
fn build_external_probe_entry(route: &Value) -> Value {
    let module =
        get_optional_string_field_value(route, keys::PROBE_MODULE_KEY).unwrap_or_else(|| {
            match get_string_field(route, keys::ACCESS_KEY) == keys::ACCESS_BROWSER_MFA {
                true => keys::MODULE_HTTP_MFA.to_string(),
                false => keys::MODULE_HTTP_2XX.to_string(),
            }
        });
    let hostname = get_string_field(route, keys::HOSTNAME_KEY);
    let mut entry = Map::new();
    entry.insert(
        keys::TARGET_KEY.to_string(),
        Value::String(format!(
            "https://{}{}",
            hostname,
            get_string_field(route, keys::PROBE_PATH_KEY)
        )),
    );
    entry.insert(
        keys::SERVICE_KEY.to_string(),
        Value::String(external_probe_service(route)),
    );
    entry.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::KIND_EXTERNAL.to_string()),
    );
    entry.insert(keys::MODULE_KEY.to_string(), Value::String(module));
    entry.insert(
        keys::ROUTE_KEY.to_string(),
        Value::String(get_string_field(route, keys::HOSTNAME_KEY)),
    );
    Value::Object(entry)
}

/// Returns the deterministic sort key used by `targets.yml`.
pub fn probe_sort_key(entry: &Value) -> (String, String, String, String, String) {
    (
        get_string_field(entry, keys::TARGET_KEY),
        get_string_field(entry, keys::KIND_KEY),
        get_string_field(entry, keys::MODULE_KEY),
        get_string_field(entry, keys::SERVICE_KEY),
        get_optional_string_field_value(entry, keys::ROUTE_KEY).unwrap_or_default(),
    )
}

/// Builds probe labels in their rendered order.
pub fn probe_labels(entry: &Value) -> Value {
    let mut labels = Map::new();
    for key in keys::PROBE_LABEL_KEYS {
        if let Some(value) = entry.get(key) {
            labels.insert(key.to_string(), value.clone());
        }
    }
    Value::Object(labels)
}

/// Renders `prometheus/targets.yml` from local probes and routes.
pub fn render_targets_yaml(config: &Config) -> Result<String, ConfigError> {
    let mut entries = build_probe_entries(config)?;
    entries.sort_by_key(probe_sort_key);
    if entries.is_empty() {
        return Ok(format!(
            "{}{}{}{}",
            keys::RENDERED_COMMENT,
            keys::LINE_ENDING,
            keys::EMPTY_YAML_LIST,
            keys::LINE_ENDING
        ));
    }
    let mut lines = vec![keys::RENDERED_COMMENT.to_string()];
    for entry in &entries {
        append_probe_entry_lines(&mut lines, entry);
    }
    Ok(join_lines(&lines))
}

/// Appends `targets.yml` lines for one probe entry.
fn append_probe_entry_lines(lines: &mut Vec<String>, entry: &Value) {
    lines.push(keys::TARGETS_ENTRY_LINE.to_string());
    lines.push(format!(
        "{}{}",
        keys::TARGET_ITEM_PREFIX,
        format_yaml_scalar(&get_string_field(entry, keys::TARGET_KEY))
    ));
    lines.push(keys::LABELS_LINE.to_string());
    if let Value::Object(labels) = probe_labels(entry) {
        for (key, value) in &labels {
            lines.push(build_templated_text(
                keys::LABEL_LINE_FORMAT,
                &[
                    ("{key}", key),
                    (
                        "{value}",
                        &format_yaml_scalar(value.as_str().unwrap_or_default()),
                    ),
                ],
            ));
        }
    }
}
