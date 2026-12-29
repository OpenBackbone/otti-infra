//! JSON, YAML and line formatting shared by the render emitters.

use crate::constant as keys;
use crate::error::{ConfigError, fail};
use serde_json::Value;

/// Returns a YAML scalar that parses back to the same string.
pub fn format_yaml_scalar(value: &str) -> String {
    if get_plain_yaml_scalar_cache().is_match(value) && parses_back_to_same_string(value) {
        return value.to_string();
    }
    serde_json::to_string(value).unwrap_or_default()
}

/// Returns whether the plain scalar parses back to the same string.
///
/// Rejects YAML 1.1 boolean/null words, structural tokens, and any scalar
/// that `serde_yaml` decodes to a non-string value.
fn parses_back_to_same_string(value: &str) -> bool {
    !is_yaml_11_word(value)
        && !is_yaml_structural_token(value)
        && !matches!(
            serde_yaml::from_str::<serde_yaml::Value>(value),
            Ok(other) if !matches!(other, serde_yaml::Value::String(_))
        )
}

/// Returns whether a plain scalar is a YAML 1.1 boolean or null word.
fn is_yaml_11_word(value: &str) -> bool {
    matches!(
        value,
        "~" | "null"
            | "Null"
            | "NULL"
            | "="
            | "true"
            | "True"
            | "TRUE"
            | "false"
            | "False"
            | "FALSE"
            | "yes"
            | "Yes"
            | "YES"
            | "no"
            | "No"
            | "NO"
            | "on"
            | "On"
            | "ON"
            | "off"
            | "Off"
            | "OFF"
    )
}

/// Returns whether a scalar only parses as YAML structure, not a string.
///
/// PyYAML loads `-` and `?` as structure and `---`/`...` as document
/// markers, rejects leading `@`, `%` and `&`, and reads a trailing `:` as
/// a mapping, so the Python engine quotes all of these instead of leaving
/// them plain.
fn is_yaml_structural_token(value: &str) -> bool {
    matches!(value, "-" | "?" | "---" | "...")
        || matches!(value.chars().next(), Some('@' | '%' | '&'))
        || value.ends_with(':')
}

/// Returns the compiled plain YAML scalar pattern.
fn get_plain_yaml_scalar_cache() -> &'static regex::Regex {
    keys::PLAIN_YAML_SCALAR_CACHE
        .get_or_init(|| regex::Regex::new(keys::PLAIN_YAML_SCALAR_PATTERN).expect("scalar pattern"))
}

/// Serializes a YAML document with the rendered-from-config comment.
pub fn yaml_document_text(document: &Value) -> Result<String, ConfigError> {
    let yaml_value = convert_to_yaml_value(document);
    let body = serde_yaml::to_string(&yaml_value).map_err(|error| fail(error.to_string()))?;
    let body = body.strip_prefix("---\n").unwrap_or(&body);
    Ok(format!(
        "{}{}{body}",
        keys::RENDERED_COMMENT,
        keys::LINE_ENDING
    ))
}

/// Converts one JSON value to the YAML value tree the emitter walks.
fn convert_to_yaml_value(value: &Value) -> serde_yaml::Value {
    match value {
        Value::Null => serde_yaml::Value::Null,
        Value::Bool(flag) => serde_yaml::Value::Bool(*flag),
        Value::Number(number) => serde_yaml::Value::Number(number.as_i64().map_or_else(
            || serde_yaml::Number::from(number.as_f64().unwrap_or_default()),
            serde_yaml::Number::from,
        )),
        Value::String(text) => serde_yaml::Value::String(text.clone()),
        Value::Array(items) => {
            serde_yaml::Value::Sequence(items.iter().map(convert_to_yaml_value).collect())
        }
        Value::Object(object) => serde_yaml::Value::Mapping(
            object
                .iter()
                .map(|(key, item)| {
                    (
                        serde_yaml::Value::String(key.clone()),
                        convert_to_yaml_value(item),
                    )
                })
                .collect(),
        ),
    }
}

/// Serializes one JSON document with two-space indent and a final newline.
pub(crate) fn format_json_document(document: &Value) -> String {
    let text = serde_json::to_string_pretty(document).unwrap_or_default();
    format!("{text}{}", keys::LINE_ENDING)
}

/// Joins lines with the rendered line ending and terminates the last line.
pub(crate) fn join_lines(lines: &[String]) -> String {
    format!("{}{}", lines.join(keys::LINE_ENDING), keys::LINE_ENDING)
}
