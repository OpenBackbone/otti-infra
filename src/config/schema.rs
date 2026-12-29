//! JSON Schema compilation, validation and Python-compatible error formatting.

use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::text::build_python_string_repr;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

/// Builds the compiled JSON Schema validator for one schema name.
fn build_validator(schema_name: &str) -> Result<jsonschema::Validator, ConfigError> {
    let text = match schema_name {
        keys::SCHEMA_INSTANCE => keys::SCHEMA_INSTANCE_JSON,
        keys::SCHEMA_HOSTS => keys::SCHEMA_HOSTS_JSON,
        keys::SCHEMA_ROUTES => keys::SCHEMA_ROUTES_JSON,
        keys::SCHEMA_PROBES => keys::SCHEMA_PROBES_JSON,
        keys::SCHEMA_WORKLOAD => keys::SCHEMA_WORKLOAD_JSON,
        other => return Err(fail(format!("unknown schema `{other}`"))),
    };
    let document: Value = serde_json::from_str(text)
        .map_err(|error| fail(format!("embedded schema {schema_name}: {error}")))?;
    // Format checks stay on, matching the Python engine's FormatChecker
    // (schemas use `format: ipv4`, which the semantic pass must not see).
    jsonschema::draft202012::options()
        .should_validate_formats(true)
        .with_keyword(keys::TYPE_KEYWORD, build_strict_type_validator)
        .build(&document)
        .map_err(|error| fail(format!("embedded schema {schema_name}: {error}")))
}

/// One schema `type` check with the Python engine's strict integer semantics.
///
/// The jsonschema crate accepts integral floats such as `1.0` as integers;
/// the Python engine's redefined checker does not.
struct StrictTypeValidator {
    /// Declared type names of the schema node.
    types: Vec<String>,
    /// Schema location of the `type` keyword, for error reporting.
    location: jsonschema::paths::Location,
}

impl jsonschema::Keyword for StrictTypeValidator {
    fn validate<'i>(
        &self,
        instance: &'i Value,
        location: &jsonschema::paths::LazyLocation,
    ) -> Result<(), jsonschema::ValidationError<'i>> {
        match self.is_valid(instance) {
            true => Ok(()),
            false => Err(jsonschema::ValidationError::custom(
                self.location.clone(),
                location.into(),
                instance,
                build_type_error_message(&self.types, instance),
            )),
        }
    }

    fn is_valid(&self, instance: &Value) -> bool {
        self.types
            .iter()
            .any(|type_name| instance_matches_type(instance, type_name))
    }
}

/// Builds one strict `type` validator from a schema `type` value.
#[expect(
    clippy::result_large_err,
    reason = "error type prescribed by jsonschema::ValidationOptions::with_keyword"
)]
fn build_strict_type_validator<'a>(
    _parent: &'a Map<String, Value>,
    schema: &'a Value,
    path: jsonschema::paths::Location,
) -> Result<Box<dyn jsonschema::Keyword>, jsonschema::ValidationError<'a>> {
    Ok(Box::new(StrictTypeValidator {
        types: get_schema_type_names(schema),
        location: path,
    }))
}

/// Returns the type names declared by one schema `type` value.
///
/// Malformed declarations (absent from the embedded schemas) match nothing.
fn get_schema_type_names(schema: &Value) -> Vec<String> {
    match schema {
        Value::String(name) => vec![name.to_string()],
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// Returns true when an instance value matches one declared schema type.
fn instance_matches_type(instance: &Value, type_name: &str) -> bool {
    match type_name {
        keys::TYPE_ARRAY => instance.is_array(),
        keys::TYPE_BOOLEAN => instance.is_boolean(),
        keys::TYPE_INTEGER => {
            matches!(instance, Value::Number(number) if number.is_i64() || number.is_u64())
        }
        keys::TYPE_NULL => instance.is_null(),
        keys::TYPE_NUMBER => instance.is_number(),
        keys::TYPE_OBJECT => instance.is_object(),
        keys::TYPE_STRING => instance.is_string(),
        _ => false,
    }
}

/// Builds the type error message for one instance value.
///
/// Python's jsonschema uses the singular "is not of type" even for
/// several declared types, listing each of them quoted.
fn build_type_error_message(types: &[String], instance: &Value) -> String {
    format!(
        "{} is not of type {}",
        get_type_error_instance(instance),
        types
            .iter()
            .map(|type_name| format!("\"{type_name}\""))
            .collect::<Vec<String>>()
            .join(", ")
    )
}

/// Returns the instance rendering of one type error message.
///
/// Arrays and objects use Python repr spacing; scalars keep the JSON
/// rendering that the schema-message conversion then re-quotes.
fn get_type_error_instance(instance: &Value) -> String {
    match instance {
        Value::Array(_) | Value::Object(_) => build_python_value_repr(instance),
        _ => instance.to_string(),
    }
}

/// Renders one JSON value the way Python's repr() would.
fn build_python_value_repr(value: &Value) -> String {
    match value {
        Value::String(text) => build_python_string_repr(text),
        Value::Bool(true) => keys::JSON_SCALAR_TOKENS[0].1.to_string(),
        Value::Bool(false) => keys::JSON_SCALAR_TOKENS[1].1.to_string(),
        Value::Null => keys::JSON_SCALAR_TOKENS[2].1.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(build_python_value_repr)
                .collect::<Vec<String>>()
                .join(", ")
        ),
        Value::Object(object) => format!(
            "{{{}}}",
            object
                .iter()
                .map(|(key, item)| format!(
                    "{}: {}",
                    build_python_string_repr(key),
                    build_python_value_repr(item)
                ))
                .collect::<Vec<String>>()
                .join(", ")
        ),
    }
}

/// Returns the cached validator for one schema name.
pub(super) fn schema_validator(
    schema_name: &str,
) -> Result<std::sync::Arc<jsonschema::Validator>, ConfigError> {
    let cache = keys::SCHEMA_VALIDATORS.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut guard = cache.lock().expect("schema cache lock");
    if let Some(validator) = guard.get(schema_name) {
        return Ok(validator.clone());
    }
    let validator = std::sync::Arc::new(build_validator(schema_name)?);
    guard.insert(schema_name.to_string(), validator.clone());
    Ok(validator)
}

/// Renders one JSON path segment in Python's `$` format.
fn format_json_path(parts: &[Value]) -> String {
    let mut rendered = "$".to_string();
    for part in parts {
        match part {
            Value::Number(number) => {
                rendered.push_str(&format!("[{number}]"));
            }
            Value::String(text) => {
                rendered.push('.');
                rendered.push_str(text);
            }
            other => {
                rendered.push_str(&format!(".{other}"));
            }
        }
    }
    rendered
}

/// Converts Rust-crate values in one schema message to Python repr style.
///
/// The Rust crate double-quotes strings (escaping inner double quotes) and
/// prints bare `true`, `false` and `null`; Python's jsonschema uses repr(),
/// which single-quotes and escapes single quotes and backslashes instead,
/// and prints `True`, `False` and `None`. A blind quote swap corrupts
/// values that contain a double quote, so quoted spans are re-quoted
/// properly and bare scalar tokens are replaced whole.
pub(super) fn convert_schema_message(message: &str) -> String {
    let characters: Vec<char> = message.chars().collect();
    let mut converted = String::with_capacity(message.len());
    let mut index = 0;
    while index < characters.len() {
        match characters[index] {
            '"' => {
                let (repr, next) = convert_quoted_span(&characters, index);
                converted.push_str(&repr);
                index = next;
            }
            '\'' => {
                let (span, next) = copy_single_quoted_span(&characters, index);
                converted.push_str(&span);
                index = next;
            }
            _ => match get_bare_scalar_repr(&characters, index) {
                Some((repr, length)) => {
                    converted.push_str(repr);
                    index += length;
                }
                None => {
                    converted.push(characters[index]);
                    index += 1;
                }
            },
        }
    }
    converted
}

/// Converts one double-quoted span starting at `start` to a Python repr.
fn convert_quoted_span(characters: &[char], start: usize) -> (String, usize) {
    let mut content = String::new();
    let mut index = start + 1;
    while index < characters.len() {
        match characters[index] {
            '"' => return (build_python_string_repr(&content), index + 1),
            '\\' => {
                let (text, length) = get_escaped_text(characters, index);
                content.push_str(&text);
                index += length;
            }
            other => {
                content.push(other);
                index += 1;
            }
        }
    }
    (build_python_string_repr(&content), index)
}

/// Returns the text and length of one backslash escape at `backslash`.
fn get_escaped_text(characters: &[char], backslash: usize) -> (String, usize) {
    match characters.get(backslash + 1) {
        Some('"') => ("\"".to_string(), 2),
        Some('\\') => ("\\".to_string(), 2),
        Some(other) => {
            let mut text = "\\".to_string();
            text.push(*other);
            (text, 2)
        }
        None => ("\\".to_string(), 1),
    }
}

/// Copies one single-quoted span verbatim, escapes included.
///
/// Python reprs produced by the strict type check are already in their
/// final form; scanning inside them would corrupt quoted contents.
fn copy_single_quoted_span(characters: &[char], start: usize) -> (String, usize) {
    let mut span = String::new();
    match characters.get(start) {
        Some(opening) => span.push(*opening),
        None => return (span, start),
    }
    let mut index = start + 1;
    while index < characters.len() {
        match characters[index] {
            '\\' => {
                span.push(characters[index]);
                match characters.get(index + 1) {
                    Some(next) => {
                        span.push(*next);
                        index += 2;
                    }
                    None => index += 1,
                }
            }
            '\'' => {
                span.push('\'');
                return (span, index + 1);
            }
            other => {
                span.push(other);
                index += 1;
            }
        }
    }
    (span, index)
}

/// Returns the Python repr replacing a bare JSON scalar at `start`, if any.
fn get_bare_scalar_repr(characters: &[char], start: usize) -> Option<(&'static str, usize)> {
    match has_scalar_boundary_before(characters, start) {
        true => keys::JSON_SCALAR_TOKENS
            .iter()
            .find_map(|(token, repr)| match_bare_scalar_token(characters, start, token, repr)),
        false => None,
    }
}

/// Returns the replacement when one bare scalar token starts at `start`.
fn match_bare_scalar_token(
    characters: &[char],
    start: usize,
    token: &str,
    repr: &'static str,
) -> Option<(&'static str, usize)> {
    let token_characters: Vec<char> = token.chars().collect();
    match characters[start..].starts_with(&token_characters)
        && has_scalar_boundary_after(characters, start + token_characters.len())
    {
        true => Some((repr, token_characters.len())),
        false => None,
    }
}

/// Returns true when a scalar token may start at `start`.
fn has_scalar_boundary_before(characters: &[char], start: usize) -> bool {
    match start {
        0 => true,
        _ => matches!(characters[start - 1], ' ' | '\t' | '[' | '{' | ',' | ':'),
    }
}

/// Returns true when a scalar token may end at `end`.
fn has_scalar_boundary_after(characters: &[char], end: usize) -> bool {
    match characters.get(end) {
        None => true,
        Some(character) => matches!(character, ' ' | '\t' | ',' | ']' | '}' | ':' | ';'),
    }
}

/// Converts one JSON pointer to Python's `$` path format.
///
/// Segment kinds come from the document tree, so a numeric mapping key
/// renders as `.123` while an array index renders as `[123]`.
pub(super) fn format_error_path(pointer: &str, document: &Value) -> String {
    let mut parts: Vec<Value> = Vec::new();
    let mut current = document;
    for raw_segment in pointer.split('/').skip(1) {
        let segment = raw_segment
            .replace(keys::JSON_POINTER_SLASH_ESCAPE, "/")
            .replace(keys::JSON_POINTER_TILDE_ESCAPE, "~");
        match current {
            Value::Array(items) => match get_array_item(items, &segment) {
                Some((index, item)) => {
                    parts.push(Value::from(index));
                    current = item;
                }
                None => {
                    parts.push(Value::String(segment));
                    break;
                }
            },
            Value::Object(object) => match object.get(&segment) {
                Some(item) => {
                    parts.push(Value::String(segment));
                    current = item;
                }
                None => {
                    parts.push(Value::String(segment));
                    break;
                }
            },
            _ => {
                parts.push(Value::String(segment));
                break;
            }
        }
    }
    format_json_path(&parts)
}

/// Returns one array item and its index for a pointer segment, if any.
fn get_array_item<'a>(items: &'a [Value], segment: &str) -> Option<(usize, &'a Value)> {
    let index: usize = segment.parse().ok()?;
    items.get(index).map(|item| (index, item))
}

/// Returns true when the string carries a control character.
fn has_control_character(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_control() || ('\u{7f}'..='\u{9f}').contains(&character))
}

/// Checks one child value while tracking its JSON path segment.
fn check_string_scalar_child(
    value: &Value,
    segment: Value,
    path: &Path,
    parts: &mut Vec<Value>,
) -> Result<(), ConfigError> {
    parts.push(segment);
    let result = check_string_scalars(value, path, parts);
    parts.pop();
    result
}

/// Rejects control characters in every string scalar and mapping key.
pub(super) fn check_string_scalars(
    value: &Value,
    path: &Path,
    parts: &mut Vec<Value>,
) -> Result<(), ConfigError> {
    match value {
        Value::String(text) => {
            if has_control_character(text) {
                return Err(fail(format!(
                    "{}: {}: control character in string",
                    path.display(),
                    format_json_path(parts)
                )));
            }
            Ok(())
        }
        Value::Object(object) => {
            for (key, item) in object {
                if has_control_character(key) {
                    return Err(fail(format!(
                        "{}: {}: control character in mapping key",
                        path.display(),
                        format_json_path(parts)
                    )));
                }
                check_string_scalar_child(item, Value::String(key.clone()), path, parts)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                check_string_scalar_child(item, Value::from(index), path, parts)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
