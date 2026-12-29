//! Checked YAML document loading and typed JSON field accessors.

use super::schema::{
    check_string_scalars, convert_schema_message, format_error_path, schema_validator,
};
use super::yaml::{YamlValue, format_yaml_error, read_document_text};
use crate::error::{ConfigError, fail};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::Path;

/// Loads one YAML mapping and validates it against its JSON Schema.
pub(super) fn load_checked_document(path: &Path, schema_name: &str) -> Result<Value, ConfigError> {
    let text = read_document_text(path)?;
    let parsed: YamlValue =
        serde_yaml::from_str(&text).map_err(|error| fail(format_yaml_error(path, &error)))?;
    let document = parsed
        .convert_to_json()
        .map_err(|error| fail(format!("{}: {error}", path.display())))?;
    if !document.is_object() {
        return Err(fail(format!("{}: expected a mapping", path.display())));
    }
    check_string_scalars(&document, path, &mut Vec::new())?;
    let validator = schema_validator(schema_name)?;
    let mut errors: Vec<(String, String)> = validator
        .iter_errors(&document)
        .map(|error| {
            (
                format_error_path(error.instance_path.as_str(), &document),
                convert_schema_message(&error.to_string()),
            )
        })
        .collect();
    errors.sort();
    if !errors.is_empty() {
        let lines: Vec<String> = errors
            .iter()
            .map(|(json_path, message)| format!("{}: {json_path}: {message}", path.display()))
            .collect();
        return Err(fail(lines.join("\n")));
    }
    Ok(document)
}

/// Records one unique identifier or reports its duplicate.
pub(super) fn require_unique(
    seen: &mut HashSet<String>,
    value: &str,
    path: &str,
    label: &str,
) -> Result<(), ConfigError> {
    if !seen.insert(value.to_string()) {
        return Err(fail(format!("{path}: duplicate {label} `{value}`")));
    }
    Ok(())
}

/// Returns the object map of one value, or an error naming the context.
pub(super) fn get_object<'a>(
    value: &'a Value,
    context: &str,
) -> Result<&'a Map<String, Value>, ConfigError> {
    value
        .as_object()
        .ok_or_else(|| fail(format!("{context}: expected a mapping")))
}

/// Returns the mutable object map of one value, or an error naming the context.
pub(super) fn get_object_mut<'a>(
    value: &'a mut Value,
    context: &str,
) -> Result<&'a mut Map<String, Value>, ConfigError> {
    value
        .as_object_mut()
        .ok_or_else(|| fail(format!("{context}: expected a mapping")))
}

/// Returns one required field of a mapping.
pub(super) fn get_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Value, ConfigError> {
    object
        .get(key)
        .ok_or_else(|| fail(format!("{context}: missing field `{key}`")))
}

/// Returns one required field as an object.
pub(super) fn get_required_object_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Map<String, Value>, ConfigError> {
    get_object(get_field(object, key, context)?, context)
}

/// Returns one required field as text.
pub(super) fn get_required_string_field(
    object: &Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<String, ConfigError> {
    get_field(object, key, context)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| fail(format!("{context}: field `{key}` must be a string")))
}

/// Returns one optional field as text.
pub(crate) fn get_optional_string_field(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_string)
}

/// Returns one required field as a list.
pub(super) fn get_array_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Vec<Value>, ConfigError> {
    get_field(object, key, context)?
        .as_array()
        .ok_or_else(|| fail(format!("{context}: field `{key}` must be a list")))
}

/// Returns one optional field as a boolean, false when absent.
pub(super) fn get_optional_bool_field(object: &Map<String, Value>, key: &str) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Inserts one optional field as a boolean, false when absent.
pub(super) fn insert_optional_bool_field(
    normalized: &mut Map<String, Value>,
    object: &Map<String, Value>,
    key: &str,
) {
    normalized.insert(
        key.to_string(),
        Value::Bool(get_optional_bool_field(object, key)),
    );
}

/// Returns one field as a list, empty when absent.
pub(super) fn get_optional_array_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> &'a [Value] {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
