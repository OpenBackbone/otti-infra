//! JSON field accessors and builders shared by the render emitters.

use crate::config::{Config, get_optional_string_field};
use crate::constant as keys;
use serde_json::{Map, Value};

/// Returns a required field's string value, empty when absent or not text.
pub(crate) fn get_string_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Returns an optional field's string value.
pub(crate) fn get_optional_string_field_value(value: &Value, key: &str) -> Option<String> {
    let object = value.as_object()?;
    get_optional_string_field(object, key)
}

/// Returns a field's object value, when it is a mapping.
pub(crate) fn get_object_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|field| field.is_object())
}

/// Returns a field's non-null object value, when present.
pub(crate) fn get_present_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|field| !field.is_null())
}

/// Returns a cloned field value, null when absent.
pub(crate) fn get_field_value(value: &Value, key: &str) -> Value {
    value.get(key).cloned().unwrap_or(Value::Null)
}

/// Returns the string of one nested field, empty when absent or not text.
pub(crate) fn get_nested_string_field(value: &Value, outer_key: &str, inner_key: &str) -> String {
    match value.get(outer_key) {
        Some(inner) => get_string_field(inner, inner_key),
        None => String::new(),
    }
}

/// Returns a cloned mapping field, empty when absent or not a mapping.
pub(crate) fn get_object_clone_field(value: &Value, key: &str) -> Map<String, Value> {
    value
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// Returns the host id assigned to one instance role.
pub(crate) fn get_role_host_id(config: &Config, role_key: &str) -> String {
    match config.instance.get(keys::ROLES_KEY) {
        Some(roles) => get_string_field(roles, role_key),
        None => String::new(),
    }
}

/// Returns the host document assigned to one instance role.
pub(crate) fn get_role_host<'a>(config: &'a Config, role_key: &str) -> &'a Value {
    let host_id = get_role_host_id(config, role_key);
    match config.hosts_by_id.get(&host_id) {
        Some(host) => host,
        None => keys::EMPTY_HOST.get_or_init(|| Value::Object(Map::new())),
    }
}

/// Returns the alias of one host document.
pub(crate) fn get_host_alias(host: &Value) -> String {
    match host.as_object() {
        Some(object) => get_optional_string_field(object, keys::ALIAS_KEY).unwrap_or_default(),
        None => String::new(),
    }
}

/// Inserts one optional string field with the same key.
pub(crate) fn insert_optional_string(source: &Value, target: &mut Map<String, Value>, key: &str) {
    if let Some(text) = get_optional_string_field_value(source, key) {
        target.insert(key.to_string(), Value::String(text));
    }
}

/// Inserts one optional field, skipping null values.
pub(crate) fn insert_optional_value(source: &Value, target: &mut Map<String, Value>, key: &str) {
    if let Some(value) = source.get(key).filter(|field| !field.is_null()) {
        target.insert(key.to_string(), value.clone());
    }
}

/// Returns one field as a boolean, false when absent or not boolean.
pub(crate) fn get_bool_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Returns one field as a list of strings, empty when absent or not a list.
pub(crate) fn get_string_array(value: &Value, key: &str) -> Vec<String> {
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

/// Builds an empty document with the config format version set.
pub(crate) fn build_format_document() -> Map<String, Value> {
    let mut document = Map::new();
    document.insert(
        keys::FORMAT_KEY.to_string(),
        Value::from(keys::FORMAT_VERSION),
    );
    document
}

/// Inserts one field's cloned value under the same key.
pub(crate) fn insert_field_value(source: &Value, target: &mut Map<String, Value>, key: &str) {
    target.insert(key.to_string(), get_field_value(source, key));
}
