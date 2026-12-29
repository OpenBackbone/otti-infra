//! Load, schema-validate and semantically validate the instance config.
//!
//! Ported from otti-platform `platform/render/render_schema.py` (Apache-2.0):
//! same normalized documents, same accept/reject behavior, same messages.

use crate::constant as keys;
use crate::error::{ConfigError, fail};
use serde::Deserialize;
use serde::de::{Error as DeError, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;

/// Validated instance configuration, normalized like the Python engine's.
pub struct Config {
    /// The normalized `instance.yaml` document.
    pub instance: Value,
    /// Normalized host documents in file order.
    pub hosts: Vec<Value>,
    /// Host documents by id.
    pub hosts_by_id: BTreeMap<String, Value>,
    /// The normalized `routes.yaml` document, or `None` when absent.
    pub routes: Option<Value>,
    /// Normalized probe documents.
    pub probes: Vec<Value>,
    /// Normalized workload documents by project.
    pub workloads: BTreeMap<String, Value>,
    /// Resolved blueprint overlay directories, in configured order.
    pub blueprint_directories: Vec<PathBuf>,
}

/// One parsed YAML value, kept apart from JSON so duplicate keys are caught
/// while parsing, before any type conversion can collapse them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum YamlValue {
    /// YAML null (`~`, empty scalar).
    Null,
    /// YAML boolean.
    Bool(bool),
    /// YAML signed integer.
    Int(i64),
    /// YAML unsigned integer.
    UInt(u64),
    /// YAML floating point number.
    Float(f64),
    /// YAML string or plain scalar.
    Str(String),
    /// YAML sequence.
    Seq(Vec<YamlValue>),
    /// YAML mapping in document order.
    Map(Vec<(YamlValue, YamlValue)>),
}

impl YamlValue {
    /// Converts this value to JSON, rejecting non-string mapping keys and
    /// non-finite floats, which JSON cannot represent.
    pub(crate) fn convert_to_json(&self) -> Result<Value, String> {
        match self {
            YamlValue::Null => Ok(Value::Null),
            YamlValue::Bool(value) => Ok(Value::Bool(*value)),
            YamlValue::Int(value) => Ok(Value::from(*value)),
            YamlValue::UInt(value) => Ok(Value::from(*value)),
            YamlValue::Float(value) => serde_json::Number::from_f64(*value)
                .map(Value::Number)
                .ok_or_else(|| "non-finite number".to_string()),
            YamlValue::Str(value) => Ok(Value::String(value.clone())),
            YamlValue::Seq(items) => items
                .iter()
                .map(YamlValue::convert_to_json)
                .collect::<Result<Vec<Value>, String>>()
                .map(Value::Array),
            YamlValue::Map(entries) => {
                let mut object = Map::new();
                for (key, value) in entries {
                    let key = match key {
                        YamlValue::Str(text) => text.clone(),
                        other => {
                            return Err(format!(
                                "mapping key is not a string: {:?}",
                                other.convert_to_json().unwrap_or(Value::Null)
                            ));
                        }
                    };
                    object.insert(key, value.convert_to_json()?);
                }
                Ok(Value::Object(object))
            }
        }
    }

    /// Renders this value as the stable key used for duplicate detection.
    fn get_duplicate_key_text(&self) -> String {
        match self {
            YamlValue::Str(value) => format!("str:{value}"),
            other => format!("json:{}", other.convert_to_json().unwrap_or(Value::Null)),
        }
    }
}

/// Visitor that builds a `YamlValue`, rejecting duplicate mapping keys.
struct YamlVisitor;

impl<'de> Visitor<'de> for YamlVisitor {
    type Value = YamlValue;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any YAML value")
    }

    fn visit_bool<E: DeError>(self, value: bool) -> Result<YamlValue, E> {
        Ok(YamlValue::Bool(value))
    }

    fn visit_i64<E: DeError>(self, value: i64) -> Result<YamlValue, E> {
        Ok(YamlValue::Int(value))
    }

    fn visit_u64<E: DeError>(self, value: u64) -> Result<YamlValue, E> {
        Ok(YamlValue::UInt(value))
    }

    fn visit_f64<E: DeError>(self, value: f64) -> Result<YamlValue, E> {
        Ok(YamlValue::Float(value))
    }

    fn visit_str<E: DeError>(self, value: &str) -> Result<YamlValue, E> {
        Ok(YamlValue::Str(value.to_string()))
    }

    fn visit_string<E: DeError>(self, value: String) -> Result<YamlValue, E> {
        Ok(YamlValue::Str(value))
    }

    fn visit_none<E: DeError>(self) -> Result<YamlValue, E> {
        Ok(YamlValue::Null)
    }

    fn visit_unit<E: DeError>(self) -> Result<YamlValue, E> {
        Ok(YamlValue::Null)
    }

    fn visit_some<D2>(self, deserializer: D2) -> Result<YamlValue, D2::Error>
    where
        D2: serde::Deserializer<'de>,
    {
        YamlValue::deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<YamlValue, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(YamlValue::Seq(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<YamlValue, A::Error> {
        let mut entries: Vec<(YamlValue, YamlValue)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        while let Some((key, value)) = map.next_entry::<YamlValue, YamlValue>()? {
            let duplicate_key = key.get_duplicate_key_text();
            if !seen.insert(duplicate_key) {
                return Err(DeError::custom(format!(
                    "duplicate key {}",
                    key.convert_to_json().unwrap_or(Value::Null)
                )));
            }
            entries.push((key, value));
        }
        Ok(YamlValue::Map(entries))
    }
}

impl<'de> Deserialize<'de> for YamlValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(YamlVisitor)
    }
}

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
///
/// The allowance covers the error type of the factory signature prescribed
/// by `jsonschema::ValidationOptions::with_keyword`.
#[expect(
    clippy::result_large_err,
    reason = "error type is fixed by jsonschema::ValidationOptions::with_keyword"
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

/// Returns the cached validator for one schema name.
fn schema_validator(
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
fn convert_schema_message(message: &str) -> String {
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

/// Renders one string the way Python's repr() would.
pub(crate) fn build_python_string_repr(text: &str) -> String {
    // Python repr() picks double quotes when the value has a single
    // quote and no double quote; otherwise it single-quotes.
    let quote = match (text.contains('\''), text.contains('"')) {
        (true, false) => '"',
        _ => '\'',
    };
    let mut repr = String::new();
    repr.push(quote);
    for character in text.chars() {
        match character {
            '\\' => {
                repr.push('\\');
                repr.push('\\');
            }
            '\n' => repr.push_str(keys::BYTE_ESCAPE_NEWLINE),
            '\r' => repr.push_str(keys::BYTE_ESCAPE_CARRIAGE),
            '\t' => repr.push_str(keys::BYTE_ESCAPE_TAB),
            character if character == quote => {
                repr.push('\\');
                repr.push(character);
            }
            character if is_python_printable(character) => repr.push(character),
            character => append_python_escape(&mut repr, character),
        }
    }
    repr.push(quote);
    repr
}

/// Returns whether Python's `repr` prints one character literally.
fn is_python_printable(character: char) -> bool {
    let codepoint = character as u32;
    let is_nonprintable_range = keys::PYTHON_NONPRINTABLE_RANGES
        .iter()
        .any(|(start, end)| codepoint >= *start && codepoint <= *end);
    character == ' '
        || (!character.is_control() && !character.is_whitespace() && !is_nonprintable_range)
}

/// Appends one non-printable character in Python's escape form for its range.
fn append_python_escape(repr: &mut String, character: char) {
    let codepoint = character as u32;
    if codepoint < keys::PYTHON_HEX_ESCAPE_LIMIT {
        repr.push_str(&format!(
            "{}{:02x}",
            keys::BYTE_ESCAPE_HEX_PREFIX,
            codepoint
        ));
    } else if codepoint < keys::PYTHON_UNICODE_ESCAPE_LIMIT {
        repr.push_str(&format!(
            "{}{:04x}",
            keys::BYTE_ESCAPE_UNICODE_PREFIX,
            codepoint
        ));
    } else {
        repr.push_str(&format!(
            "{}{:08x}",
            keys::BYTE_ESCAPE_LONG_UNICODE_PREFIX,
            codepoint
        ));
    }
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
fn format_error_path(pointer: &str, document: &Value) -> String {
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

/// Rejects control characters in every string scalar and mapping key.
fn check_string_scalars(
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
                parts.push(Value::String(key.clone()));
                let result = check_string_scalars(item, path, parts);
                parts.pop();
                result?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                parts.push(Value::from(index));
                let result = check_string_scalars(item, path, parts);
                parts.pop();
                result?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Formats one filesystem error the way Python's `OSError` string does.
fn format_os_error(path: &Path, error: &std::io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => format!(
            "{}: [Errno {code}] {}: {}",
            path.display(),
            get_os_error_text(error, code),
            build_python_string_repr(&path.display().to_string())
        ),
        None => format!("{}: {error}", path.display()),
    }
}

/// Returns the bare OS error text without Rust's `(os error N)` suffix.
fn get_os_error_text(error: &std::io::Error, code: i32) -> String {
    let suffix = format!(" (os error {code})");
    match error.to_string().strip_suffix(&suffix) {
        Some(text) => text.to_string(),
        None => error.to_string(),
    }
}

/// Formats one YAML parse error the way PyYAML's error string does.
fn format_yaml_error(path: &Path, text: &str, error: &serde_yaml::Error) -> String {
    match get_duplicate_key_error(text, error) {
        Some(message) => format!("{}: {message}", path.display()),
        None => format!(
            "{}: {}",
            path.display(),
            convert_yaml_error_message(text, error)
        ),
    }
}

/// Converts one serde_yaml error message to PyYAML's context/problem layout.
fn convert_yaml_error_message(text: &str, error: &serde_yaml::Error) -> String {
    match build_yaml_error_text_from_message(text, &error.to_string()) {
        Some(rendered) => rendered,
        None => error.to_string(),
    }
}

/// Parses `problem at line L column C[, context at line L2 column C2]`
/// and renders it in PyYAML's layout.
fn build_yaml_error_text_from_message(text: &str, message: &str) -> Option<String> {
    let (problem, rest) = message.split_once(keys::YAML_LOCATION_SEPARATOR)?;
    let (problem_mark, after) = parse_yaml_mark(rest)?;
    let context = get_yaml_context(after)?;
    Some(build_yaml_error_text(
        text,
        problem.to_string(),
        problem_mark,
        context,
    ))
}

/// Returns the optional context part following a problem mark.
fn get_yaml_context(after: &str) -> Option<Option<(String, (usize, usize))>> {
    match after {
        "" => Some(None),
        _ => {
            let (context, mark_text) = after
                .strip_prefix(", ")?
                .split_once(keys::YAML_LOCATION_SEPARATOR)?;
            let (context_mark, tail) = parse_yaml_mark(mark_text)?;
            match tail {
                "" => Some(Some((context.to_string(), context_mark))),
                _ => None,
            }
        }
    }
}

/// Parses one `L column C` mark, returning the remaining text after it.
fn parse_yaml_mark(text: &str) -> Option<((usize, usize), &str)> {
    let (line_text, after) = text.split_once(keys::YAML_COLUMN_SEPARATOR)?;
    let line: usize = line_text.parse().ok()?;
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    let column: usize = digits.parse().ok()?;
    Some(((line, column), &after[digits.len()..]))
}

/// Renders one PyYAML-style error from its problem and context parts.
fn build_yaml_error_text(
    text: &str,
    problem: String,
    problem_mark: (usize, usize),
    context: Option<(String, (usize, usize))>,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    if let Some((context_text, context_mark)) = context {
        lines.push(context_text);
        if context_mark != problem_mark {
            lines.push(format_yaml_mark(text, context_mark));
        }
    }
    lines.push(problem);
    lines.push(format_yaml_mark(text, problem_mark));
    lines.join("\n")
}

/// Renders one location line with its source snippet, as PyYAML does.
fn format_yaml_mark(text: &str, mark: (usize, usize)) -> String {
    let (line, column) = mark;
    format!(
        "{}\"{}\", line {line}, column {column}:\n{}",
        keys::YAML_MARK_PREFIX,
        keys::YAML_SOURCE_NAME,
        format_yaml_snippet(text, mark)
    )
}

/// Renders one source snippet with a caret, truncated as PyYAML truncates.
fn format_yaml_snippet(text: &str, mark: (usize, usize)) -> String {
    let characters: Vec<char> = get_yaml_line(text, mark.0).chars().collect();
    let pointer = mark.1.saturating_sub(1).min(characters.len());
    let (start, head) = get_snippet_start(pointer);
    let (end, tail) = get_snippet_end(&characters, pointer);
    let snippet: String = characters[start..end].iter().collect();
    let caret_indent = keys::YAML_SNIPPET_INDENT.len() + (pointer - start) + head.len();
    format!(
        "{}{}{}{}\n{}^",
        keys::YAML_SNIPPET_INDENT,
        head,
        snippet,
        tail,
        " ".repeat(caret_indent)
    )
}

/// Returns the source line of a 1-based line number, empty when absent.
fn get_yaml_line(text: &str, line_number: usize) -> &str {
    text.lines()
        .nth(line_number.saturating_sub(1))
        .unwrap_or_default()
}

/// Returns the snippet window start and ellipsis before the caret.
fn get_snippet_start(pointer: usize) -> (usize, &'static str) {
    let mut start = pointer;
    while start > 0 {
        match pointer - start > keys::YAML_SNIPPET_MAX_LENGTH / 2 - 1 {
            true => {
                return (
                    start + keys::YAML_SNIPPET_ELLIPSIS.len(),
                    keys::YAML_SNIPPET_ELLIPSIS,
                );
            }
            false => start -= 1,
        }
    }
    (0, "")
}

/// Returns the snippet window end and ellipsis after the caret window.
fn get_snippet_end(characters: &[char], pointer: usize) -> (usize, &'static str) {
    let mut end = pointer;
    while end < characters.len() {
        match end - pointer > keys::YAML_SNIPPET_MAX_LENGTH / 2 - 1 {
            true => {
                return (
                    end.saturating_sub(keys::YAML_SNIPPET_ELLIPSIS.len()),
                    keys::YAML_SNIPPET_ELLIPSIS,
                );
            }
            false => end += 1,
        }
    }
    (characters.len(), "")
}

/// Builds the PyYAML duplicate-key error for one duplicate error, if any.
fn get_duplicate_key_error(text: &str, error: &serde_yaml::Error) -> Option<String> {
    let mapping_mark = get_error_mark(error)?;
    let message = strip_yaml_location_suffix(&error.to_string(), mapping_mark);
    let duplicate_key = get_duplicate_key_value(&message)?;
    let key_mark =
        get_duplicate_key_mark(text, &duplicate_key, mapping_mark).unwrap_or(mapping_mark);
    let problem = format!(
        "{} {}",
        keys::DUPLICATE_KEY_TEXT,
        build_python_value_repr(&duplicate_key)
    );
    Some(build_yaml_error_text(
        text,
        problem,
        key_mark,
        Some((keys::YAML_MAPPING_CONTEXT.to_string(), mapping_mark)),
    ))
}

/// Returns the `(line, column)` location of one serde_yaml error, if any.
fn get_error_mark(error: &serde_yaml::Error) -> Option<(usize, usize)> {
    error
        .location()
        .map(|location| (location.line(), location.column()))
}

/// Strips Rust's trailing ` at line L column C` from one error message.
fn strip_yaml_location_suffix(message: &str, mark: (usize, usize)) -> String {
    let suffix = format!(
        "{}{}{}",
        keys::YAML_LOCATION_SEPARATOR,
        mark.0,
        format!("{}{}", keys::YAML_COLUMN_SEPARATOR, mark.1).as_str()
    );
    match message.strip_suffix(&suffix) {
        Some(stripped) => stripped.to_string(),
        None => message.to_string(),
    }
}

/// Returns the duplicated key embedded in one duplicate-key message, if any.
fn get_duplicate_key_value(message: &str) -> Option<Value> {
    let prefix = format!("{} ", keys::DUPLICATE_KEY_TEXT);
    let start = message.find(&prefix)? + prefix.len();
    serde_json::from_str(&message[start..]).ok()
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

/// Locates the second occurrence of a duplicated mapping key in the source.
fn get_duplicate_key_mark(
    text: &str,
    key: &Value,
    mapping_mark: (usize, usize),
) -> Option<(usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let tokens = get_key_token_candidates(key);
    match find_duplicate_in_mapping_line(&lines, &tokens, mapping_mark) {
        Some(mark) => Some(mark),
        None => find_duplicate_key_line(&lines, &tokens, mapping_mark),
    }
}

/// Returns the plain, single-quoted and double-quoted forms of one key.
fn get_key_token_candidates(key: &Value) -> Vec<String> {
    match key {
        Value::String(text) => vec![
            text.clone(),
            format!("'{}'", text.replace('\'', "''")),
            serde_json::to_string(text).unwrap_or_default(),
        ],
        other => vec![other.to_string()],
    }
}

/// Finds a second key occurrence on the mapping's first line (flow style).
fn find_duplicate_in_mapping_line(
    lines: &[&str],
    tokens: &[String],
    mapping_mark: (usize, usize),
) -> Option<(usize, usize)> {
    let line = lines.get(mapping_mark.0.saturating_sub(1))?;
    let (_, first_end) = find_key_token_from(line, tokens, mapping_mark.1.saturating_sub(1))?;
    let (duplicate_start, _) = find_key_token_from(line, tokens, first_end)?;
    Some((mapping_mark.0, duplicate_start + 1))
}

/// Finds the second key occurrence on lines of the mapping, at its indent.
fn find_duplicate_key_line(
    lines: &[&str],
    tokens: &[String],
    mapping_mark: (usize, usize),
) -> Option<(usize, usize)> {
    let indent = get_mapping_indent(lines, tokens, mapping_mark);
    let mut occurrences = 0;
    for (index, line) in lines
        .iter()
        .enumerate()
        .skip(mapping_mark.0.saturating_sub(1))
    {
        if index + 1 > mapping_mark.0 && is_dedented_line(line, indent) {
            break;
        }
        if get_indented_key_column(line, tokens, indent).is_some() {
            occurrences += 1;
            if occurrences == 2 {
                return Some((index + 1, indent + 1));
            }
        }
    }
    None
}

/// Returns the indent of one mapping, past any `- ` sequence marker.
fn get_mapping_indent(lines: &[&str], tokens: &[String], mapping_mark: (usize, usize)) -> usize {
    let first_line = lines.get(mapping_mark.0.saturating_sub(1));
    match first_line.and_then(|line| get_sequence_key_offset(line, tokens)) {
        Some(offset) => offset,
        None => mapping_mark.1.saturating_sub(1),
    }
}

/// Returns the key offset of a `- ` sequence item line, when present.
fn get_sequence_key_offset(line: &str, tokens: &[String]) -> Option<usize> {
    let (content, offset, has_marker) = get_key_content(line);
    match has_marker
        && tokens
            .iter()
            .any(|token| is_key_token_at(content, 0, token))
    {
        true => Some(offset),
        false => None,
    }
}

/// Splits one line into its key content, its byte offset and marker presence.
///
/// Indentation and one optional `- ` sequence marker (plus any extra
/// spaces after it) are skipped, so wide markers keep their written column.
fn get_key_content(line: &str) -> (&str, usize, bool) {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    let after_spaces = &line[spaces..];
    match after_spaces.strip_prefix(keys::SEQUENCE_ENTRY_MARKER) {
        Some(rest) => {
            let content = rest.trim_start_matches(' ');
            (content, line.len() - content.len(), true)
        }
        None => (after_spaces, spaces, false),
    }
}

/// Returns true when a non-empty line leaves the mapping indent.
fn is_dedented_line(line: &str, indent: usize) -> bool {
    match line.trim().is_empty() {
        true => false,
        false => line.len() - line.trim_start_matches(' ').len() < indent,
    }
}

/// Returns the 1-based column of a key token at one indent, if present.
///
/// A leading `- ` sequence marker counts toward the key offset, so the
/// first key of a sequence item mapping is found at its written column.
fn get_indented_key_column(line: &str, tokens: &[String], indent: usize) -> Option<usize> {
    let (content, offset, _has_marker) = get_key_content(line);
    match offset == indent
        && tokens
            .iter()
            .any(|token| is_key_token_at(content, 0, token))
    {
        true => Some(indent + 1),
        false => None,
    }
}

/// Finds one key token at or after one byte offset, with its end offset.
fn find_key_token_from(line: &str, tokens: &[String], start: usize) -> Option<(usize, usize)> {
    tokens.iter().find_map(|token| {
        let at = line[start..].find(token.as_str())? + start;
        match is_key_token_at(line, at, token) {
            true => Some((at, at + token.len())),
            false => None,
        }
    })
}

/// Returns true when a key token at `at` is followed by a colon.
fn is_key_token_at(line: &str, at: usize, token: &str) -> bool {
    line[at..]
        .strip_prefix(token)
        .is_some_and(|rest| rest.trim_start().starts_with(':'))
}

/// Reads one document file as text, reporting decoding errors like Python.
fn read_document_text(path: &Path) -> Result<String, ConfigError> {
    let bytes = std::fs::read(path).map_err(|error| fail(format_os_error(path, &error)))?;
    String::from_utf8(bytes).map_err(|error| fail(format_utf8_error(path, &error)))
}

/// Formats one UTF-8 decoding error the way Python's `UnicodeDecodeError` does.
///
/// Python uses the singular form when exactly one byte is affected and
/// the plural range form otherwise, counting an incomplete trailing
/// sequence up to the end of the input.
fn format_utf8_error(path: &Path, error: &std::string::FromUtf8Error) -> String {
    let bytes = error.as_bytes();
    let utf8_error = error.utf8_error();
    let position = utf8_error.valid_up_to();
    let span_len = match utf8_error.error_len() {
        Some(length) => length,
        None => bytes.len() - position,
    };
    let reason = get_utf8_decode_reason(&utf8_error, bytes[position]);
    match span_len {
        1 => format!(
            "{}: {} byte 0x{:02x} in position {}: {}",
            path.display(),
            keys::UTF8_CODEC_LABEL,
            bytes[position],
            position,
            reason
        ),
        _ => format!(
            "{}: {} bytes in position {}-{}: {}",
            path.display(),
            keys::UTF8_CODEC_LABEL,
            position,
            position + span_len - 1,
            reason
        ),
    }
}

/// Returns Python's decode reason for one UTF-8 error.
fn get_utf8_decode_reason(error: &std::str::Utf8Error, byte: u8) -> &'static str {
    match error.error_len() {
        None => keys::UNEXPECTED_END_OF_DATA_REASON,
        Some(_) => get_utf8_error_reason(byte),
    }
}

/// Returns Python's decode reason for one invalid leading byte.
fn get_utf8_error_reason(byte: u8) -> &'static str {
    match byte {
        0x80..=0xC1 | 0xF5..=0xFF => keys::INVALID_START_BYTE_REASON,
        _ => keys::INVALID_CONTINUATION_BYTE_REASON,
    }
}

/// Loads one YAML mapping and validates it against its JSON Schema.
fn load_checked_document(path: &Path, schema_name: &str) -> Result<Value, ConfigError> {
    let text = read_document_text(path)?;
    let parsed: YamlValue = serde_yaml::from_str(&text)
        .map_err(|error| fail(format_yaml_error(path, &text, &error)))?;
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
fn require_unique(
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
fn get_object<'a>(value: &'a Value, context: &str) -> Result<&'a Map<String, Value>, ConfigError> {
    value
        .as_object()
        .ok_or_else(|| fail(format!("{context}: expected a mapping")))
}

/// Returns the mutable object map of one value, or an error naming the context.
fn get_object_mut<'a>(
    value: &'a mut Value,
    context: &str,
) -> Result<&'a mut Map<String, Value>, ConfigError> {
    value
        .as_object_mut()
        .ok_or_else(|| fail(format!("{context}: expected a mapping")))
}

/// Returns one required field of a mapping.
fn get_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Value, ConfigError> {
    object
        .get(key)
        .ok_or_else(|| fail(format!("{context}: missing field `{key}`")))
}

/// Returns one required field as an object.
fn get_object_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Map<String, Value>, ConfigError> {
    get_object(get_field(object, key, context)?, context)
}

/// Returns one required field as text.
fn get_string_field(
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
fn get_array_field<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    context: &str,
) -> Result<&'a Vec<Value>, ConfigError> {
    get_field(object, key, context)?
        .as_array()
        .ok_or_else(|| fail(format!("{context}: field `{key}` must be a list")))
}

/// Returns one optional field as a boolean, false when absent.
fn get_optional_bool_field(object: &Map<String, Value>, key: &str) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Inserts one optional field as a boolean, false when absent.
fn insert_optional_bool_field(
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
fn get_optional_array_field<'a>(object: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Parses one strict IPv4 network like Python's `IPv4Network(strict=True)`.
///
/// Accepts a prefix length (`/24`), a dotted netmask or hostmask
/// (`/255.255.255.0`, `/0.0.0.255`) and a bare address (`/32`); rejects
/// signed or non-digit prefixes, non-contiguous masks and set host bits.
fn parse_ipv4_network(text: &str) -> Option<(u32, u32)> {
    let (address_text, prefix_text) = match text.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (text, None),
    };
    let address: Ipv4Addr = address_text.parse().ok()?;
    let network = u32::from(address);
    let mask = get_ipv4_mask(prefix_text)?;
    match network & !mask {
        0 => Some((network, mask)),
        _ => None,
    }
}

/// Returns the netmask of one prefix part: length, dotted mask, or bare.
fn get_ipv4_mask(prefix_text: Option<&str>) -> Option<u32> {
    match prefix_text {
        None => Some(u32::MAX),
        Some(prefix) => match prefix.contains('.') {
            true => get_dotted_mask(prefix),
            false => get_prefix_mask(prefix),
        },
    }
}

/// Returns the netmask of one dotted mask part, as netmask or hostmask.
///
/// Python's `IPv4Network` accepts both `255.255.255.0` and the inverted
/// hostmask form `0.0.0.255` for the same `/24`.
fn get_dotted_mask(prefix: &str) -> Option<u32> {
    let mask_address: Ipv4Addr = prefix.parse().ok()?;
    let candidate = u32::from(mask_address);
    match is_contiguous_netmask(candidate) {
        true => Some(candidate),
        false => get_host_mask(candidate),
    }
}

/// Returns the netmask of one dotted hostmask part, when it inverts cleanly.
fn get_host_mask(candidate: u32) -> Option<u32> {
    match is_contiguous_netmask(!candidate) {
        true => Some(!candidate),
        false => None,
    }
}

/// Returns true when a mask is a run of ones followed by a run of zeros.
fn is_contiguous_netmask(mask: u32) -> bool {
    let inverted = !mask;
    inverted & inverted.wrapping_add(1) == 0
}

/// Returns the netmask of one decimal prefix length part, when in range.
fn get_prefix_mask(prefix: &str) -> Option<u32> {
    match prefix.is_empty() || !prefix.chars().all(|c| c.is_ascii_digit()) {
        true => None,
        false => {
            let length: u32 = prefix.parse().ok()?;
            match length > keys::IPV4_BITS {
                true => None,
                false => Some(match length {
                    0 => 0,
                    _ => u32::MAX << (keys::IPV4_BITS - length),
                }),
            }
        }
    }
}

/// Returns true when an IPv4 address sits inside one masked network.
fn ipv4_in_network(address: u32, network: (u32, u32)) -> bool {
    address & network.1 == network.0
}

/// Canonical text form of one parsed IPv4 network, `address/prefix`.
fn format_ipv4_network(network: (u32, u32)) -> String {
    let prefix = network.1.count_ones();
    format!("{}/{}", Ipv4Addr::from(network.0), prefix)
}

/// Parses `instance.yaml`; networks become canonical CIDR strings again, and
/// `public_domain` falls back to `zone` like the Python engine.
fn parse_instance(config_directory: &Path) -> Result<Value, ConfigError> {
    let path = config_directory.join(keys::INSTANCE_FILE);
    let mut document = load_checked_document(&path, keys::SCHEMA_INSTANCE)?;
    let object = get_object_mut(&mut document, &path.display().to_string())?;
    if let Some(networks) = object.get_mut(keys::NETWORKS_KEY) {
        let networks_object = get_object_mut(networks, keys::INSTANCE_NETWORKS_LABEL)?;
        for key in [keys::LAN_KEY, keys::MESH_KEY] {
            if let Some(raw) = networks_object.get(key).cloned() {
                let text = raw.as_str().unwrap_or_default();
                let parsed = parse_ipv4_network(text).ok_or_else(|| {
                    fail(format!(
                        "{}: {}.{key}: invalid IPv4 CIDR `{text}`",
                        path.display(),
                        keys::NETWORKS_JSON_PATH
                    ))
                })?;
                networks_object.insert(key.to_string(), Value::String(format_ipv4_network(parsed)));
            }
        }
    }
    if object.contains_key(keys::ZONE_KEY) && !object.contains_key(keys::PUBLIC_DOMAIN_KEY) {
        let zone = object.get(keys::ZONE_KEY).cloned().unwrap_or(Value::Null);
        object.insert(keys::PUBLIC_DOMAIN_KEY.to_string(), zone);
    }
    Ok(document)
}

/// Returns the parsed networks of a normalized instance document.
fn get_instance_networks(instance: &Value) -> BTreeMap<String, (u32, u32)> {
    let mut networks = BTreeMap::new();
    if let Some(object) = instance.as_object()
        && let Some(networks_object) = object.get(keys::NETWORKS_KEY).and_then(Value::as_object)
    {
        for (key, value) in networks_object {
            if let Some(text) = value.as_str()
                && let Some(parsed) = parse_ipv4_network(text)
            {
                networks.insert(key.clone(), parsed);
            }
        }
    }
    networks
}

/// Normalizes one validated host inventory block.
fn parse_inventory(raw: &Value, context: &str) -> Result<Value, ConfigError> {
    let raw_object = get_object(raw, context)?;
    let mut transport = get_object_field(raw_object, keys::TRANSPORT_KEY, context)?.clone();
    if let Some(address) = transport.get(keys::ADDRESS_KEY).and_then(Value::as_str) {
        let canonical = IpAddr::from_str(address)
            .map(|parsed| parsed.to_string())
            .unwrap_or_else(|_| address.to_string());
        transport.insert(keys::ADDRESS_KEY.to_string(), Value::String(canonical));
    }
    let mut normalized = Map::new();
    normalized.insert(
        keys::METADATA_KEY.to_string(),
        get_object_field(raw_object, keys::METADATA_KEY, context)?
            .clone()
            .into(),
    );
    normalized.insert(
        keys::TTL_SECONDS_KEY.to_string(),
        raw_object
            .get(keys::TTL_SECONDS_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert(
        keys::MAC_ADDRESS_KEY.to_string(),
        raw_object
            .get(keys::MAC_ADDRESS_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert(keys::TRANSPORT_KEY.to_string(), Value::Object(transport));
    Ok(Value::Object(normalized))
}

/// Normalizes one `inventory` otti document, tagging it with its kind.
fn parse_inventory_otti(
    raw_object: &Map<String, Value>,
    context: &str,
) -> Result<Value, ConfigError> {
    let inventory_value = get_field(raw_object, keys::INVENTORY_KEY, context)?;
    let normalized = parse_inventory(inventory_value, context)?
        .as_object()
        .expect("inventory object")
        .clone();
    let mut with_kind = Map::new();
    with_kind.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::OTTI_INVENTORY_KIND.to_string()),
    );
    with_kind.extend(normalized);
    Ok(Value::Object(with_kind))
}

/// Returns a document's labels object, or an empty object when absent.
fn get_labels_object_value(object: &Map<String, Value>) -> Value {
    object
        .get(keys::LABELS_KEY)
        .and_then(Value::as_object)
        .cloned()
        .map(Value::Object)
        .unwrap_or_else(|| Value::Object(Map::new()))
}

/// Normalizes one native service document of an agent host.
fn parse_native_service(service: &Value, context: &str) -> Result<Value, ConfigError> {
    let mut service_object = get_object(service, context)?.clone();
    let route = service_object
        .get(keys::ROUTE_KEY)
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_string);
    service_object.insert(
        keys::LABELS_KEY.to_string(),
        get_labels_object_value(&service_object),
    );
    service_object.insert(
        keys::ROUTE_KEY.to_string(),
        route.map(Value::String).unwrap_or(Value::Null),
    );
    service_object.insert(
        keys::METADATA_KEY.to_string(),
        get_object_field(&service_object.clone(), keys::METADATA_KEY, context)
            .map(|metadata| Value::Object(metadata.clone()))
            .unwrap_or_else(|_| Value::Object(Map::new())),
    );
    Ok(Value::Object(service_object))
}

/// Normalizes one `agent` otti document around its normalized native services.
fn parse_agent_otti(raw_object: &Map<String, Value>, native_services: Vec<Value>) -> Value {
    let mut agent = raw_object.clone();
    agent.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::OTTI_AGENT_KIND.to_string()),
    );
    agent
        .entry(keys::DESIGNATION_KEY.to_string())
        .or_insert_with(|| Value::String(keys::DEFAULT_OTTI_DESIGNATION.to_string()));
    agent
        .entry(keys::ACCESS_SCOPE_KEY.to_string())
        .or_insert_with(|| Value::String(keys::DEFAULT_OTTI_ACCESS_SCOPE.to_string()));
    agent.insert(
        keys::LABELS_KEY.to_string(),
        get_labels_object_value(raw_object),
    );
    agent.insert(
        keys::GRAFANA_KEY.to_string(),
        raw_object
            .get(keys::GRAFANA_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    agent.insert(
        keys::COLLECTORS_KEY.to_string(),
        Value::Array(get_optional_array_field(raw_object, keys::COLLECTORS_KEY).to_vec()),
    );
    agent.insert(
        keys::NATIVE_SERVICES_KEY.to_string(),
        Value::Array(native_services),
    );
    Value::Object(agent)
}

/// Normalizes one validated host `otti` block.
fn parse_otti(raw: Option<&Value>, context: &str) -> Result<Option<Value>, ConfigError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let raw_object = get_object(raw, context)?;
    if raw_object.contains_key(keys::INVENTORY_KEY) {
        return parse_inventory_otti(raw_object, context).map(Some);
    }
    let mut native_services = Vec::new();
    for service in get_optional_array_field(raw_object, keys::NATIVE_SERVICES_KEY) {
        native_services.push(parse_native_service(service, context)?);
    }
    Ok(Some(parse_agent_otti(raw_object, native_services)))
}

/// Builds one endpoint URL from its scheme, address, port and path.
fn build_native_endpoint_url(endpoint_object: &Map<String, Value>, address: &str) -> String {
    let scheme = endpoint_object
        .get(keys::SCHEME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut url = format!("{scheme}://{address}");
    if let Some(port) = endpoint_object.get(keys::PORT_KEY)
        && !port.is_null()
    {
        url.push_str(&format!(":{port}"));
    }
    if let Some(path_value) = endpoint_object.get(keys::PATH_KEY).and_then(Value::as_str) {
        url.push_str(path_value);
    }
    url
}

/// Derives lan and mesh URLs for one native service from its raw endpoints.
fn derive_native_service_endpoint_urls(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_service: &Value,
    service: &mut Value,
    index: usize,
    service_index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    let service_name = service
        .get(keys::NAME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    for (address_key, endpoint_key, url_key) in [
        (keys::LAN_KEY, keys::LAN_ENDPOINT_KEY, keys::LAN_URL_KEY),
        (keys::MESH_KEY, keys::MESH_ENDPOINT_KEY, keys::MESH_URL_KEY),
    ] {
        let Some(endpoint) = raw_service.get(endpoint_key) else {
            continue;
        };
        let endpoint_object = get_object(endpoint, "native service endpoint")?;
        let metadata = service
            .get_mut(keys::METADATA_KEY)
            .and_then(Value::as_object_mut)
            .ok_or_else(|| fail("native service metadata must be a mapping"))?;
        if metadata.contains_key(url_key) {
            return Err(fail(format!(
                "{}: {}[{index}]{}[{service_index}]: \
                 native service `{service_name}` sets both `{endpoint_key}` \
                 and {}.{url_key}",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_OTTI_NATIVE_SERVICES_PATH,
                keys::METADATA_KEY
            )));
        }
        let Some(address) = addresses.get(address_key).and_then(Value::as_str) else {
            return Err(fail(format!(
                "{}: {}[{index}]{}[{service_index}].{endpoint_key}: \
                 host `{host_id}` has no {address_key} address",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_OTTI_NATIVE_SERVICES_PATH
            )));
        };
        let url = build_native_endpoint_url(endpoint_object, address);
        metadata.insert(url_key.to_string(), Value::String(url));
    }
    Ok(())
}

/// Applies endpoint URL derivation to every native service of one agent host.
fn derive_native_services_endpoints(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_services: &[Value],
    services: &mut [Value],
    index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    for (service_index, service) in services.iter_mut().enumerate() {
        let raw_service = &raw_services[service_index];
        derive_native_service_endpoint_urls(
            host_id,
            addresses,
            raw_service,
            service,
            index,
            service_index,
            path,
        )?;
    }
    Ok(())
}

/// Derives `lan_url`/`mesh_url` metadata from native service endpoints.
fn derive_native_service_endpoints(
    host_id: &str,
    addresses: &Map<String, Value>,
    raw_otti: Option<&Value>,
    otti: Option<&mut Value>,
    index: usize,
    path: &Path,
) -> Result<(), ConfigError> {
    let Some(otti) = otti else {
        return Ok(());
    };
    if otti.get(keys::KIND_KEY).and_then(Value::as_str) != Some(keys::OTTI_AGENT_KIND) {
        return Ok(());
    }
    let raw_services: Vec<Value> = raw_otti
        .and_then(Value::as_object)
        .map(|raw_object| get_optional_array_field(raw_object, keys::NATIVE_SERVICES_KEY).to_vec())
        .unwrap_or_default();
    let services = otti
        .get_mut(keys::NATIVE_SERVICES_KEY)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| fail("otti native_services must be a list"))?;
    derive_native_services_endpoints(host_id, addresses, &raw_services, services, index, path)
}

/// Parses and validates the address fields of one host.
fn parse_host_addresses(
    raw_object: &Map<String, Value>,
    networks: &BTreeMap<String, (u32, u32)>,
    context: &str,
    host_id: &str,
) -> Result<Map<String, Value>, ConfigError> {
    let mut addresses = Map::new();
    for key in keys::ADDRESS_KEYS {
        let Some(raw_address) = raw_object.get(key) else {
            continue;
        };
        let address_text = raw_address.as_str().unwrap_or_default();
        let parsed: Ipv4Addr = Ipv4Addr::from_str(address_text).map_err(|error| {
            fail(format!(
                "{context}.{key}: invalid IPv4 address `{address_text}` ({error})"
            ))
        })?;
        let address_number = u32::from(parsed);
        if key == keys::MESH_KEY && !networks.contains_key(keys::MESH_KEY) {
            return Err(fail(format!(
                "{context}.{key}: host `{host_id}` sets mesh address \
                 but instance.yaml has no networks.mesh"
            )));
        }
        if let Some(network) = networks.get(key)
            && !ipv4_in_network(address_number, *network)
        {
            return Err(fail(format!(
                "{context}.{key}: `{parsed}` is outside networks.{key} `{}`",
                format_ipv4_network(*network)
            )));
        }
        addresses.insert(key.to_string(), Value::String(parsed.to_string()));
    }
    Ok(addresses)
}

/// Normalizes the ssh block of one host, defaulting its alias to the host alias.
fn parse_host_ssh(
    raw_object: &Map<String, Value>,
    alias: &Option<String>,
    context: &str,
) -> Result<Value, ConfigError> {
    let mut ssh_value = Value::Null;
    if let Some(raw_ssh) = raw_object.get(keys::SSH_KEY)
        && !raw_ssh.is_null()
    {
        let mut ssh_object = get_object(raw_ssh, context)?.clone();
        let ssh_alias = ssh_object
            .get(keys::ALIAS_KEY)
            .cloned()
            .unwrap_or_else(|| match alias {
                Some(text) => Value::String(text.clone()),
                None => Value::Null,
            });
        ssh_object.insert(keys::ALIAS_KEY.to_string(), ssh_alias);
        ssh_object.insert(
            keys::IDENTITY_FILE_KEY.to_string(),
            ssh_object
                .get(keys::IDENTITY_FILE_KEY)
                .cloned()
                .unwrap_or(Value::Null),
        );
        ssh_value = Value::Object(ssh_object);
    }
    Ok(ssh_value)
}

/// Rejects duplicate native service names on one agent host.
fn validate_native_service_names(
    otti_value: &Option<Value>,
    context: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    let Some(otti) = otti_value else {
        return Ok(());
    };
    if otti.get(keys::KIND_KEY).and_then(Value::as_str) != Some(keys::OTTI_AGENT_KIND) {
        return Ok(());
    }
    let mut names: HashSet<String> = HashSet::new();
    for service in get_native_services(otti) {
        let name = service
            .get(keys::NAME_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !names.insert(name.clone()) {
            return Err(fail(format!(
                "{context}.otti: host `{host_id}`: \
                 duplicate native service `{name}`"
            )));
        }
    }
    Ok(())
}

/// Rejects a node exporter job host on a host without a lan address.
fn validate_host_monitoring(
    monitoring_value: &Value,
    addresses: &Map<String, Value>,
    context: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    if let Some(monitoring) = monitoring_value.as_object()
        && monitoring
            .get(keys::NODE_EXPORTER_JOB_HOST_KEY)
            .is_some_and(|value| !value.is_null())
        && !addresses.contains_key(keys::LAN_KEY)
    {
        return Err(fail(format!(
            "{context}.monitoring.node_exporter_job_host: \
             host `{host_id}` has no lan address"
        )));
    }
    Ok(())
}

/// The parsed parts of one host that its normalized document is built from.
struct HostValueParts {
    addresses: Map<String, Value>,
    ssh_value: Value,
    deploy_value: Value,
    otti_value: Option<Value>,
    monitoring_value: Value,
}

/// Builds the normalized document of one host from its parsed parts.
fn build_host_value(
    host_id: String,
    alias: Option<String>,
    raw_object: &Map<String, Value>,
    context: &str,
    parts: HostValueParts,
) -> Result<Value, ConfigError> {
    let HostValueParts {
        addresses,
        ssh_value,
        deploy_value,
        otti_value,
        monitoring_value,
    } = parts;
    let mut host = Map::new();
    host.insert(keys::ID_KEY.to_string(), Value::String(host_id));
    host.insert(
        keys::ALIAS_KEY.to_string(),
        alias.map(Value::String).unwrap_or(Value::Null),
    );
    host.insert(
        keys::KIND_KEY.to_string(),
        get_field(raw_object, keys::KIND_KEY, context)?.clone(),
    );
    host.insert(
        keys::PARENT_KEY.to_string(),
        raw_object
            .get(keys::PARENT_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    host.insert(keys::ADDRESSES_KEY.to_string(), Value::Object(addresses));
    host.insert(keys::SSH_KEY.to_string(), ssh_value);
    host.insert(keys::DEPLOY_KEY.to_string(), deploy_value);
    host.insert(
        keys::OTTI_KEY.to_string(),
        otti_value.unwrap_or(Value::Null),
    );
    host.insert(keys::MONITORING_KEY.to_string(), monitoring_value);
    Ok(Value::Object(host))
}

/// Returns the id and alias of one host, claiming both as seen.
fn get_host_identity(
    raw_object: &Map<String, Value>,
    context: &str,
    seen_ids: &mut HashSet<String>,
    seen_aliases: &mut HashSet<String>,
) -> Result<(String, Option<String>), ConfigError> {
    let host_id = get_string_field(raw_object, keys::ID_KEY, context)?;
    require_unique(seen_ids, &host_id, &format!("{context}.id"), "host id")?;
    let alias = get_optional_string_field(raw_object, keys::ALIAS_KEY);
    if let Some(alias_text) = &alias {
        require_unique(
            seen_aliases,
            alias_text,
            &format!("{context}.alias"),
            "host alias",
        )?;
    }
    Ok((host_id, alias))
}

/// Parses one `hosts.yaml` entry into its normalized document.
fn parse_host(
    raw: &Value,
    index: usize,
    path: &Path,
    networks: &BTreeMap<String, (u32, u32)>,
    seen_ids: &mut HashSet<String>,
    seen_aliases: &mut HashSet<String>,
) -> Result<Value, ConfigError> {
    let context = format!("{}: {}[{index}]", path.display(), keys::HOSTS_JSON_PATH);
    let raw_object = get_object(raw, &context)?;
    let (host_id, alias) = get_host_identity(raw_object, &context, seen_ids, seen_aliases)?;
    let addresses = parse_host_addresses(raw_object, networks, &context, &host_id)?;
    let ssh_value = parse_host_ssh(raw_object, &alias, &context)?;
    let deploy_value = raw_object
        .get(keys::DEPLOY_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let mut otti_value = parse_otti(raw_object.get(keys::OTTI_KEY), &context)?;
    derive_native_service_endpoints(
        &host_id,
        &addresses,
        raw_object.get(keys::OTTI_KEY),
        otti_value.as_mut(),
        index,
        path,
    )?;
    validate_native_service_names(&otti_value, &context, &host_id)?;
    let monitoring_value = raw_object
        .get(keys::MONITORING_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    validate_host_monitoring(&monitoring_value, &addresses, &context, &host_id)?;
    build_host_value(
        host_id,
        alias,
        raw_object,
        &context,
        HostValueParts {
            addresses,
            ssh_value,
            deploy_value,
            otti_value,
            monitoring_value,
        },
    )
}

/// Indexes normalized host documents by their id.
fn get_hosts_by_id(hosts: &[Value]) -> BTreeMap<String, Value> {
    let mut hosts_by_id: BTreeMap<String, Value> = BTreeMap::new();
    for host in hosts {
        hosts_by_id.insert(
            host.get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            host.clone(),
        );
    }
    hosts_by_id
}

/// Rejects host and ssh aliases that collide with ids or each other.
fn validate_host_aliases(
    hosts: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    for (index, host) in hosts.iter().enumerate() {
        if let Some(alias) = host.get(keys::ALIAS_KEY).and_then(Value::as_str)
            && hosts_by_id.contains_key(alias)
        {
            return Err(fail(format!(
                "{}: {}[{index}]{}: `{alias}` collides with a host id",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_ALIAS_PATH_SUFFIX
            )));
        }
    }
    let mut seen_ssh_aliases: HashSet<String> = HashSet::new();
    for (index, host) in hosts.iter().enumerate() {
        let Some(ssh) = host.get(keys::SSH_KEY).filter(|value| !value.is_null()) else {
            continue;
        };
        let Some(ssh_alias) = ssh.get(keys::ALIAS_KEY).and_then(Value::as_str) else {
            continue;
        };
        let ssh_alias = ssh_alias.to_string();
        require_unique(
            &mut seen_ssh_aliases,
            &ssh_alias,
            &format!(
                "{}: {}[{index}]{}",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_SSH_ALIAS_SUFFIX
            ),
            "host alias",
        )?;
        let host_id = host
            .get(keys::ID_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if hosts_by_id.contains_key(&ssh_alias) && ssh_alias != host_id {
            return Err(fail(format!(
                "{}: {}[{index}]{}: `{ssh_alias}` collides with a host id",
                path.display(),
                keys::HOSTS_JSON_PATH,
                keys::HOST_SSH_ALIAS_SUFFIX
            )));
        }
    }
    Ok(())
}

/// Loads, validates and normalizes `hosts.yaml`.
fn parse_hosts(
    config_directory: &Path,
    networks: &BTreeMap<String, (u32, u32)>,
) -> Result<(Vec<Value>, BTreeMap<String, Value>), ConfigError> {
    let path = config_directory.join(keys::HOSTS_FILE);
    let document = load_checked_document(&path, keys::SCHEMA_HOSTS)?;
    let document_object = get_object(&document, keys::HOSTS_DOCUMENT_LABEL)?;
    let mut hosts: Vec<Value> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_aliases: HashSet<String> = HashSet::new();
    for (index, raw) in
        get_array_field(document_object, keys::HOSTS_KEY, keys::HOSTS_DOCUMENT_LABEL)?
            .iter()
            .enumerate()
    {
        hosts.push(parse_host(
            raw,
            index,
            &path,
            networks,
            &mut seen_ids,
            &mut seen_aliases,
        )?);
    }
    let hosts_by_id = get_hosts_by_id(&hosts);
    validate_host_aliases(&hosts, &hosts_by_id, &path)?;
    Ok((hosts, hosts_by_id))
}

/// Returns true when a reference's first segment names a registry host.
fn first_segment_is_registry(first: &str) -> bool {
    first.contains('.') || first.contains(':') || first == keys::LOCALHOST
}

/// Returns true when an image reference names an explicit registry host.
pub(crate) fn image_is_registry_qualified(image: &str) -> bool {
    match image.split_once('/') {
        Some((first, _)) => first_segment_is_registry(first),
        None => false,
    }
}

/// Returns one compiled image pattern by name.
fn image_pattern(pattern: &'static str) -> &'static regex::Regex {
    let cell = match pattern {
        keys::IMAGE_REGISTRY_PATTERN => &keys::IMAGE_REGISTRY_CACHE,
        keys::IMAGE_REPOSITORY_COMPONENT_PATTERN => &keys::IMAGE_REPOSITORY_COMPONENT_CACHE,
        keys::IMAGE_TAG_PATTERN => &keys::IMAGE_TAG_CACHE,
        _ => &keys::IMAGE_DIGEST_CACHE,
    };
    cell.get_or_init(|| regex::Regex::new(pattern).expect("image pattern compiles"))
}

/// Returns the compiled project name pattern.
pub(crate) fn get_project_name_pattern() -> &'static regex::Regex {
    &keys::PROJECT_NAME_CACHE
}

/// Returns the compiled hostname label pattern.
fn get_hostname_label_pattern() -> &'static regex::Regex {
    &keys::HOSTNAME_LABEL_CACHE
}

/// Splits the sha256 digest off an image reference, validating its shape.
fn split_image_digest(
    reference: &str,
    label: &str,
) -> Result<(String, Option<String>), ConfigError> {
    if !reference.contains('@') {
        return Ok((reference.to_string(), None));
    }
    if reference.matches('@').count() != 1 {
        return Err(fail(format!("{label} has a malformed digest")));
    }
    let (name_part, digest_part) = reference.split_once('@').expect("one @");
    if !image_pattern(keys::IMAGE_DIGEST_PATTERN).is_match(digest_part) {
        return Err(fail(format!(
            "{label} must use a sha256 digest like `{}`",
            keys::SHA256_DIGEST_EXAMPLE
        )));
    }
    Ok((name_part.to_string(), Some(digest_part.to_string())))
}

/// Splits the tag off an image reference, rejecting unpinned tags.
fn split_image_tag(reference: &str, label: &str) -> Result<(String, Option<String>), ConfigError> {
    let last_slash = reference.rfind('/');
    let colon = reference.rfind(':');
    match colon {
        Some(colon_index) if last_slash.is_none_or(|slash| colon_index > slash) => {
            let name = reference[..colon_index].to_string();
            let tag_text = &reference[colon_index + 1..];
            if tag_text.is_empty() {
                return Err(fail(format!(
                    "{label} must include an explicit tag; \
                     untagged images are not allowed"
                )));
            }
            if tag_text == keys::LOCAL_IMAGE_TAG {
                return Err(fail(format!(
                    "{label} must not use the `:{}` tag; pin a registry image tag",
                    keys::LOCAL_IMAGE_TAG
                )));
            }
            if tag_text == keys::LATEST_IMAGE_TAG {
                return Err(fail(format!(
                    "{label} must not use the `:{}` tag; pin a registry image tag",
                    keys::LATEST_IMAGE_TAG
                )));
            }
            if !image_pattern(keys::IMAGE_TAG_PATTERN).is_match(tag_text) {
                return Err(fail(format!("{label} has invalid tag `{tag_text}`")));
            }
            Ok((name, Some(tag_text.to_string())))
        }
        _ => Ok((reference.to_string(), None)),
    }
}

/// Returns the repository path of an image name, validating every component.
fn get_image_repository(name: &str, label: &str) -> Result<String, ConfigError> {
    let repository: String = match name.split_once('/') {
        Some((first, rest)) if first_segment_is_registry(first) => {
            if !image_pattern(keys::IMAGE_REGISTRY_PATTERN).is_match(first) {
                return Err(fail(format!("{label} has invalid registry `{first}`")));
            }
            rest.to_string()
        }
        _ => name.to_string(),
    };
    if repository.is_empty() {
        return Err(fail(format!("{label} has an empty repository path")));
    }
    for component in repository.split('/') {
        if !image_pattern(keys::IMAGE_REPOSITORY_COMPONENT_PATTERN).is_match(component) {
            return Err(fail(format!(
                "{label} has invalid repository path `{repository}`"
            )));
        }
    }
    Ok(repository)
}

/// Returns true when the instance declares a forge registry.
fn instance_has_forge_registry(instance: &Value) -> bool {
    instance
        .get(keys::FORGE_KEY)
        .and_then(Value::as_object)
        .and_then(|forge| forge.get(keys::REGISTRY_KEY))
        .is_some_and(|value| !value.is_null())
}

/// Rejects malformed, unpinned or unresolved workload image references.
fn validate_workload_image(
    instance: &Value,
    image: &str,
    path: &Path,
    project: &str,
) -> Result<(), ConfigError> {
    let label = format!(
        "{}: {}: workload `{project}` image `{image}`",
        path.display(),
        keys::IMAGE_JSON_PATH
    );
    let (reference, digest) = split_image_digest(image, &label)?;
    let (name, tag) = split_image_tag(&reference, &label)?;
    if digest.is_none() && tag.is_none() {
        return Err(fail(format!(
            "{label} must include an explicit tag; untagged images are not allowed"
        )));
    }
    if name.is_empty() {
        return Err(fail(format!("{label} has an empty repository path")));
    }
    get_image_repository(&name, &label)?;
    if !image_is_registry_qualified(image) && !instance_has_forge_registry(instance) {
        return Err(fail(format!(
            "{label} is not registry-qualified and instance.yaml has no forge.registry"
        )));
    }
    Ok(())
}

/// Lists the workload files of the workloads directory in file name order.
fn get_workload_paths(directory: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    match directory.is_dir() {
        false => Err(fail(format!(
            "{}: missing workloads directory",
            directory.display()
        ))),
        true => get_workload_yaml_paths(directory),
    }
}

/// Lists the `*.yaml` entries of the workloads directory in file name order.
///
/// Entries are attempted as workloads even when they are not plain files,
/// matching Python's `Path.glob` enumeration.
fn get_workload_yaml_paths(directory: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    let entries =
        std::fs::read_dir(directory).map_err(|error| fail(format_os_error(directory, &error)))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| fail(format_os_error(directory, &error)))?;
        let path = entry.path();
        if is_yaml_path(&path) {
            paths.push(path);
        }
    }
    paths.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_default()
    });
    match paths.is_empty() {
        true => Err(fail(format!(
            "{}: no workload files found",
            directory.display()
        ))),
        false => Ok(paths),
    }
}

/// Returns true when a path names a `.yaml` entry.
fn is_yaml_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == keys::YAML_EXTENSION)
}

/// Rejects a workload whose env sets IMAGE instead of the top-level field.
fn validate_workload_env(
    env_value: &Value,
    context: &str,
    project: &str,
) -> Result<(), ConfigError> {
    if let Some(env_object) = env_value.as_object()
        && env_object.contains_key(keys::IMAGE_ENVIRONMENT_KEY)
    {
        return Err(fail(format!(
            "{context}: {}: workload `{project}` must not set \
             IMAGE in env; set the top-level `image:` field instead",
            keys::ENV_IMAGE_JSON_PATH
        )));
    }
    Ok(())
}

/// Rejects workload host and build_on references to unknown or undeployable hosts.
fn validate_workload_hosts(
    document_object: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
    context: &str,
    project: &str,
) -> Result<(String, Option<String>), ConfigError> {
    let build_on = get_optional_string_field(document_object, keys::BUILD_ON_KEY);
    let host_field = get_string_field(document_object, keys::HOST_KEY, context)?;
    for (field, host_id) in [
        (keys::HOST_KEY, Some(host_field.as_str())),
        (keys::BUILD_ON_KEY, build_on.as_deref()),
    ] {
        let Some(host_id) = host_id else {
            continue;
        };
        let Some(host) = hosts_by_id.get(host_id) else {
            return Err(fail(format!(
                "{context}: $.{field}: workload `{project}`.{field} \
                 references unknown host `{host_id}`"
            )));
        };
        if host.get(keys::DEPLOY_KEY).is_none_or(Value::is_null) {
            let kind = match field {
                keys::HOST_KEY => keys::HOST_KEY,
                _ => keys::BUILD_ON_HOST_LABEL,
            };
            return Err(fail(format!(
                "{context}: $.{field}: workload `{project}` {kind} \
                 `{host_id}` has no deploy configuration"
            )));
        }
    }
    Ok((host_field, build_on))
}

/// Normalizes the scrape block of one workload, when it has one.
fn parse_workload_scrape(
    document_object: &Map<String, Value>,
    context: &str,
) -> Result<Value, ConfigError> {
    match document_object.get(keys::SCRAPE_KEY) {
        Some(scrape) if !scrape.is_null() => {
            let scrape_object = get_object(scrape, context)?;
            let mut normalized = Map::new();
            normalized.insert(
                keys::JOB_KEY.to_string(),
                get_field(scrape_object, keys::JOB_KEY, context)?.clone(),
            );
            normalized.insert(
                keys::PORT_KEY.to_string(),
                get_field(scrape_object, keys::PORT_KEY, context)?.clone(),
            );
            normalized.insert(
                keys::LABELS_KEY.to_string(),
                get_labels_object_value(scrape_object),
            );
            Ok(Value::Object(normalized))
        }
        _ => Ok(Value::Null),
    }
}

/// The normalized field values written back into one workload document.
struct WorkloadFieldValues {
    env_value: Value,
    image: Option<String>,
    build_on: Option<String>,
    scrape_value: Value,
}

/// Writes the normalized fields back into one workload document.
fn normalize_workload_document(
    document: &mut Value,
    document_object: &Map<String, Value>,
    context: &str,
    values: WorkloadFieldValues,
) -> Result<(), ConfigError> {
    let object = get_object_mut(document, context)?;
    object.remove(keys::FORMAT_KEY);
    object.insert(
        keys::BUILD_ON_KEY.to_string(),
        values.build_on.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        keys::IMAGE_KEY.to_string(),
        values.image.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        keys::MODE_KEY.to_string(),
        document_object
            .get(keys::MODE_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::WORKLOAD_MODE_PIPELINE.to_string())),
    );
    object.insert(
        keys::REASON_KEY.to_string(),
        document_object
            .get(keys::REASON_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    object.insert(
        keys::WORKFLOW_KEY.to_string(),
        document_object
            .get(keys::WORKFLOW_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    object.insert(keys::ENV_KEY.to_string(), values.env_value);
    object.insert(keys::SCRAPE_KEY.to_string(), values.scrape_value);
    Ok(())
}

/// Loads and normalizes one workload file under its project name.
fn load_workload(
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    instance: &Value,
    project_pattern: &regex::Regex,
) -> Result<(String, Value), ConfigError> {
    let project = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !project_pattern.is_match(&project) {
        return Err(fail(format!(
            "{}: workload file `{}` must be a lowercase identifier",
            path.display(),
            path.file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default()
        )));
    }
    let mut document = load_checked_document(path, keys::SCHEMA_WORKLOAD)?;
    let context = path.display().to_string();
    let env_value = document
        .get(keys::ENV_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    validate_workload_env(&env_value, &context, &project)?;
    let image = get_optional_string_field(get_object(&document, &context)?, keys::IMAGE_KEY);
    if let Some(image_text) = &image {
        validate_workload_image(instance, image_text, path, &project)?;
    }
    let document_object = get_object(&document.clone(), &context)?.clone();
    let (_host_field, build_on) =
        validate_workload_hosts(&document_object, hosts_by_id, &context, &project)?;
    let scrape_value = parse_workload_scrape(&document_object, &context)?;
    normalize_workload_document(
        &mut document,
        &document_object,
        &context,
        WorkloadFieldValues {
            env_value,
            image,
            build_on,
            scrape_value,
        },
    )?;
    Ok((project, document))
}

/// Loads, validates and normalizes `config/workloads/*.yaml`.
fn load_workloads(
    config_directory: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    instance: &Value,
) -> Result<BTreeMap<String, Value>, ConfigError> {
    let directory = config_directory.join(keys::WORKLOADS_DIRECTORY);
    let paths = get_workload_paths(&directory)?;
    let project_pattern = get_project_name_pattern();
    let mut workloads = BTreeMap::new();
    for path in paths {
        let (project, document) = load_workload(&path, hosts_by_id, instance, project_pattern)?;
        workloads.insert(project, document);
    }
    Ok(workloads)
}

/// Shared inputs and seen sets for parsing one routes document.
struct RouteParseState<'a> {
    zone: &'a str,
    portal_host: String,
    portal: bool,
    reserved_labels: HashSet<String>,
    hostname_pattern: &'a regex::Regex,
    hosts_by_id: &'a BTreeMap<String, Value>,
    workloads: &'a BTreeMap<String, Value>,
    seen_hostnames: HashSet<String>,
    seen_names: HashSet<String>,
    seen_compose_services: HashSet<(String, String)>,
    management_routes: usize,
}

/// Validates the hostname of one route and claims it as seen.
fn validate_route_hostname(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<String, ConfigError> {
    let hostname = get_string_field(raw_object, keys::HOSTNAME_KEY, prefix)?;
    let (label, suffix) = hostname.split_once('.').unwrap_or((hostname.as_str(), ""));
    if !hostname.contains('.') || suffix != state.zone || !state.hostname_pattern.is_match(label) {
        return Err(fail(format!(
            "{prefix}.hostname: route `{hostname}`: hostname must be \
             one label under zone `{}`",
            state.zone
        )));
    }
    if hostname == state.portal_host {
        return Err(fail(format!(
            "{prefix}.hostname: route hostname `{hostname}` is reserved"
        )));
    }
    if state.reserved_labels.contains(label) {
        return Err(fail(format!(
            "{prefix}.hostname: route hostname `{hostname}` is reserved \
             by reserved_hostnames"
        )));
    }
    require_unique(
        &mut state.seen_hostnames,
        &hostname,
        &format!("{prefix}.hostname"),
        "route hostname",
    )?;
    Ok(hostname)
}

/// Returns the name of one route, claiming it as seen when it has one.
fn get_route_name(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<Option<String>, ConfigError> {
    let name = get_optional_string_field(raw_object, keys::NAME_KEY);
    if let Some(route_name) = &name {
        require_unique(
            &mut state.seen_names,
            route_name,
            &format!("{prefix}.name"),
            "route name",
        )?;
    }
    Ok(name)
}

/// The validated access fields of one route.
struct RouteAccessValues {
    via: String,
    bypass_paths: Vec<Value>,
    allow_groups: Vec<Value>,
}

/// Rejects a second traefik_management route and its access violations.
fn validate_traefik_management_route(
    state: &mut RouteParseState,
    prefix: &str,
    hostname: &str,
    access: &str,
    bypass_paths: &[Value],
) -> Result<(), ConfigError> {
    state.management_routes += 1;
    if state.management_routes > 1 {
        return Err(fail(format!(
            "{prefix}.via: only one `traefik_management` route is allowed"
        )));
    }
    if access != keys::ACCESS_BROWSER_MFA {
        return Err(fail(format!(
            "{prefix}.access: route `{hostname}` via \
             traefik_management must use browser-mfa"
        )));
    }
    if !bypass_paths.is_empty() {
        return Err(fail(format!(
            "{prefix}.mfa_bypass_paths: route `{hostname}` via \
             traefik_management forbids mfa_bypass_paths"
        )));
    }
    Ok(())
}

/// Validates the via, access and group fields of one route.
fn validate_route_access(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
) -> Result<RouteAccessValues, ConfigError> {
    let via = get_string_field(raw_object, keys::VIA_KEY, prefix)?;
    let access = get_string_field(raw_object, keys::ACCESS_KEY, prefix)?;
    let bypass_paths: Vec<Value> =
        get_optional_array_field(raw_object, keys::MFA_BYPASS_PATHS_KEY).to_vec();
    if access == keys::ACCESS_BROWSER_MFA && !state.portal {
        return Err(fail(format!(
            "{prefix}.access: route `{hostname}` browser-mfa \
             requires the login portal"
        )));
    }
    if via == keys::VIA_TRAEFIK_MANAGEMENT {
        validate_traefik_management_route(state, prefix, hostname, &access, &bypass_paths)?;
    }
    let allow_groups: Vec<Value> =
        get_optional_array_field(raw_object, keys::ALLOW_GROUPS_KEY).to_vec();
    if !allow_groups.is_empty() && access != keys::ACCESS_BROWSER_MFA {
        return Err(fail(format!(
            "{prefix}.allow_groups: route `{hostname}` allow_groups \
             requires access browser-mfa"
        )));
    }
    if !allow_groups.is_empty() && via == keys::VIA_TRAEFIK_MANAGEMENT {
        return Err(fail(format!(
            "{prefix}.allow_groups: route `{hostname}` via \
             traefik_management forbids allow_groups"
        )));
    }
    Ok(RouteAccessValues {
        via,
        bypass_paths,
        allow_groups,
    })
}

/// Builds the normalized target block of one route.
fn build_route_target_value(
    target_object: &Map<String, Value>,
    target_host: String,
    target_path: Value,
    prefix: &str,
) -> Result<Value, ConfigError> {
    let mut target = Map::new();
    target.insert(keys::HOST_KEY.to_string(), Value::String(target_host));
    target.insert(
        keys::PORT_KEY.to_string(),
        get_field(target_object, keys::PORT_KEY, prefix)?.clone(),
    );
    target.insert(
        keys::SCHEME_KEY.to_string(),
        target_object
            .get(keys::SCHEME_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::DEFAULT_TARGET_SCHEME.to_string())),
    );
    target.insert(keys::PATH_KEY.to_string(), target_path);
    Ok(Value::Object(target))
}

/// Rejects a fixed Traefik file name claimed by a named route.
fn validate_traefik_file_name(
    prefix: &str,
    hostname: &str,
    name: &Option<String>,
) -> Result<(), ConfigError> {
    if name
        .as_deref()
        .is_some_and(|route_name| keys::RESERVED_TRAEFIK_FILE_NAMES.contains(&route_name))
    {
        return Err(fail(format!(
            "{prefix}.name: route `{hostname}` fixed Traefik file \
             name `{}` is reserved",
            name.as_deref().unwrap_or_default()
        )));
    }
    Ok(())
}

/// Parses the target block of one route, when it has one.
fn parse_route_target(
    state: &RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
    via: &str,
    name: &Option<String>,
) -> Result<Value, ConfigError> {
    let Some(target_raw) = raw_object
        .get(keys::TARGET_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let target_object = get_object(target_raw, prefix)?;
    let target_host = get_string_field(target_object, keys::HOST_KEY, prefix)?;
    let Some(target_host_value) = state.hosts_by_id.get(&target_host) else {
        return Err(fail(format!(
            "{prefix}.target.host: route `{hostname}` target \
             references unknown host `{target_host}`"
        )));
    };
    if !host_has_address(target_host_value, keys::MESH_KEY) {
        return Err(fail(format!(
            "{prefix}.target.host: route `{hostname}`: target host \
             `{target_host}` has no mesh address"
        )));
    }
    let target_path = target_object
        .get(keys::PATH_KEY)
        .cloned()
        .unwrap_or(Value::Null);
    if via == keys::VIA_TRAEFIK && !target_path.is_null() && target_path.as_str() != Some("/") {
        return Err(fail(format!(
            "{prefix}.target.path: route `{hostname}` Traefik target \
             must be an HTTP(S) origin without a path"
        )));
    }
    let target_value = build_route_target_value(target_object, target_host, target_path, prefix)?;
    if via == keys::VIA_TRAEFIK {
        validate_traefik_file_name(prefix, hostname, name)?;
    }
    Ok(target_value)
}

/// Parses the compose block of one route, when it has one.
fn parse_route_compose(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
) -> Result<Value, ConfigError> {
    let Some(compose_raw) = raw_object
        .get(keys::COMPOSE_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let compose_object = get_object(compose_raw, prefix)?;
    let project = get_string_field(compose_object, keys::PROJECT_KEY, prefix)?;
    let Some(workload) = state.workloads.get(&project) else {
        return Err(fail(format!(
            "{prefix}.compose.project: route `{hostname}` compose \
             references unknown workload `{project}`"
        )));
    };
    let workload_host_id = workload
        .get(keys::HOST_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let workload_host = state
        .hosts_by_id
        .get(&workload_host_id)
        .expect("workload host validated during workload load");
    if !host_has_address(workload_host, keys::MESH_KEY) {
        return Err(fail(format!(
            "{prefix}.compose.project: route `{hostname}`: target \
             host `{workload_host_id}` has no mesh address"
        )));
    }
    let service = get_string_field(compose_object, keys::SERVICE_KEY, prefix)?;
    if !state
        .seen_compose_services
        .insert((project.clone(), service.clone()))
    {
        return Err(fail(format!(
            "{prefix}.compose.service: duplicate compose service \
             `{project}/{service}`"
        )));
    }
    Ok(Value::Object(compose_object.clone()))
}

/// Parses the workload block of one route, when it has one.
fn parse_route_workload(
    state: &RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
    hostname: &str,
    compose_value: &Value,
    target_value: &Value,
) -> Result<Value, ConfigError> {
    let Some(workload_raw) = raw_object
        .get(keys::WORKLOAD_KEY)
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let workload_object = get_object(workload_raw, prefix)?;
    if !compose_value.is_null() || target_value.is_null() {
        return Err(fail(format!(
            "{prefix}.workload: route `{hostname}` workload requires \
             a fixed target and no compose block"
        )));
    }
    let workload_project = get_string_field(workload_object, keys::PROJECT_KEY, prefix)?;
    if !state.workloads.contains_key(&workload_project) {
        return Err(fail(format!(
            "{prefix}.workload.project: route `{hostname}` workload \
             references unknown workload `{workload_project}`"
        )));
    }
    Ok(Value::Object(workload_object.clone()))
}

/// The compose, target and workload blocks of one normalized route.
struct RouteBlockValues {
    compose_value: Value,
    target_value: Value,
    workload_value: Value,
}

/// Fills the pass-through fields of a route with their defaults.
fn insert_route_passthrough_fields(route: &mut Map<String, Value>) {
    route.insert(
        keys::PROBE_SERVICE_KEY.to_string(),
        route
            .get(keys::PROBE_SERVICE_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    route.insert(
        keys::NATIVE_REASON_KEY.to_string(),
        route
            .get(keys::NATIVE_REASON_KEY)
            .cloned()
            .unwrap_or(Value::Null),
    );
    route.insert(
        keys::PROBE_PATH_KEY.to_string(),
        route
            .get(keys::PROBE_PATH_KEY)
            .cloned()
            .unwrap_or_else(|| Value::String(keys::DEFAULT_PROBE_PATH.to_string())),
    );
    route.insert(
        keys::LABEL_KEY.to_string(),
        route.get(keys::LABEL_KEY).cloned().unwrap_or(Value::Null),
    );
    route.insert(
        keys::NOTE_KEY.to_string(),
        route.get(keys::NOTE_KEY).cloned().unwrap_or(Value::Null),
    );
}

/// Builds the normalized document of one route from its parsed parts.
fn build_route_value(
    mut route: Map<String, Value>,
    name: Option<String>,
    bypass_paths: Vec<Value>,
    allow_groups: Vec<Value>,
    probe_module: Option<String>,
    blocks: RouteBlockValues,
) -> Value {
    route.insert(
        keys::NAME_KEY.to_string(),
        name.map(Value::String).unwrap_or(Value::Null),
    );
    route.insert(keys::COMPOSE_KEY.to_string(), blocks.compose_value);
    route.insert(keys::TARGET_KEY.to_string(), blocks.target_value);
    insert_route_passthrough_fields(&mut route);
    route.insert(
        keys::MFA_BYPASS_PATHS_KEY.to_string(),
        Value::Array(bypass_paths),
    );
    route.insert(
        keys::ALLOW_GROUPS_KEY.to_string(),
        Value::Array(allow_groups),
    );
    route.insert(
        keys::PROBE_MODULE_KEY.to_string(),
        probe_module.map(Value::String).unwrap_or(Value::Null),
    );
    route.insert(keys::WORKLOAD_KEY.to_string(), blocks.workload_value);
    Value::Object(route)
}

/// Parses one route entry into its normalized document.
fn parse_route_entry(
    state: &mut RouteParseState,
    raw_object: &Map<String, Value>,
    prefix: &str,
) -> Result<Value, ConfigError> {
    let hostname = validate_route_hostname(state, raw_object, prefix)?;
    let name = get_route_name(state, raw_object, prefix)?;
    let access_values = validate_route_access(state, raw_object, prefix, &hostname)?;
    let target_value = parse_route_target(
        state,
        raw_object,
        prefix,
        &hostname,
        &access_values.via,
        &name,
    )?;
    let compose_value = parse_route_compose(state, raw_object, prefix, &hostname)?;
    let workload_value = parse_route_workload(
        state,
        raw_object,
        prefix,
        &hostname,
        &compose_value,
        &target_value,
    )?;
    let probe_module = get_optional_string_field(raw_object, keys::PROBE_MODULE_KEY);
    if probe_module.as_deref() == Some(keys::MODULE_TCP_CONNECT) {
        return Err(fail(format!(
            "{prefix}.probe_module: route `{hostname}` probe module \
             must be an HTTP module"
        )));
    }
    Ok(build_route_value(
        raw_object.clone(),
        name,
        access_values.bypass_paths,
        access_values.allow_groups,
        probe_module,
        RouteBlockValues {
            compose_value,
            target_value,
            workload_value,
        },
    ))
}

/// Returns the routes a protected entry references and that match its hostname.
fn get_protected_route_matches<'a>(
    routes: &'a [Value],
    entry_route: &str,
    entry_hostname: &Option<String>,
    prefix: &str,
) -> Result<Vec<&'a Value>, ConfigError> {
    let references: Vec<&Value> = routes
        .iter()
        .filter(|route| {
            route.get(keys::NAME_KEY).and_then(Value::as_str) == Some(entry_route)
                || get_route_project(route, keys::COMPOSE_KEY) == Some(entry_route)
        })
        .collect();
    if references.is_empty() {
        return Err(fail(format!(
            "{prefix}.route: protected route `{entry_route}` \
             references unknown route"
        )));
    }
    let matches: Vec<&Value> = references
        .iter()
        .copied()
        .filter(|route| {
            entry_hostname.is_none()
                || route
                    .get(keys::HOSTNAME_KEY)
                    .and_then(Value::as_str)
                    .map(|hostname| hostname.split('.').next().unwrap_or_default())
                    == entry_hostname.as_deref()
        })
        .collect();
    if matches.is_empty() {
        let hostname = references[0]
            .get(keys::HOSTNAME_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Err(fail(format!(
            "{prefix}.hostname: protected route `{hostname}` \
             requires hostname label `{}`",
            entry_hostname.as_deref().unwrap_or_default()
        )));
    }
    Ok(matches)
}

/// Rejects a matched route whose target disagrees with a protected entry.
fn validate_protected_route_target(
    route: &Value,
    prefix: &str,
    hostname: &str,
    target: &Value,
) -> Result<(), ConfigError> {
    let required_host = target
        .get(keys::HOST_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let required_port = target.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
    let route_target = route.get(keys::TARGET_KEY).filter(|value| !value.is_null());
    let matches_target = route_target.is_some_and(|actual| {
        actual.get(keys::HOST_KEY).and_then(Value::as_str) == Some(required_host)
            && actual.get(keys::PORT_KEY) == Some(&required_port)
    });
    if !matches_target {
        return Err(fail(format!(
            "{prefix}.target: protected route `{hostname}` \
             requires target `{required_host}:{required_port}`"
        )));
    }
    Ok(())
}

/// Rejects a matched route that disagrees with a protected entry.
fn validate_protected_route_match(
    route: &Value,
    prefix: &str,
    required_via: &Option<String>,
    required_access: &Option<String>,
    entry_allow_bypass: bool,
    target: &Option<Value>,
) -> Result<(), ConfigError> {
    let hostname = route
        .get(keys::HOSTNAME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if let Some(required_via) = required_via
        && route.get(keys::VIA_KEY).and_then(Value::as_str) != Some(required_via.as_str())
    {
        return Err(fail(format!(
            "{prefix}.via: protected route `{hostname}` \
             requires via `{required_via}`"
        )));
    }
    if let Some(required_access) = required_access
        && route.get(keys::ACCESS_KEY).and_then(Value::as_str) != Some(required_access.as_str())
    {
        return Err(fail(format!(
            "{prefix}.access: protected route `{hostname}` \
             requires access `{required_access}`"
        )));
    }
    let route_bypass = route
        .get(keys::MFA_BYPASS_PATHS_KEY)
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    if !entry_allow_bypass && route_bypass {
        return Err(fail(format!(
            "{prefix}.allow_mfa_bypass: protected route `{hostname}` \
             forbids mfa_bypass_paths"
        )));
    }
    if let Some(required_target) = target {
        validate_protected_route_target(route, prefix, &hostname, required_target)?;
    }
    Ok(())
}

/// Builds the normalized document of one protected route entry.
fn build_protected_route_value(
    entry_route: String,
    entry_hostname: Option<String>,
    entry_via: Option<String>,
    entry_access: Option<String>,
    entry_allow_bypass: bool,
    target: Option<Value>,
) -> Value {
    let mut entry = Map::new();
    entry.insert(keys::ROUTE_KEY.to_string(), Value::String(entry_route));
    entry.insert(
        keys::HOSTNAME_KEY.to_string(),
        entry_hostname.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::VIA_KEY.to_string(),
        entry_via.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::ACCESS_KEY.to_string(),
        entry_access.map(Value::String).unwrap_or(Value::Null),
    );
    entry.insert(
        keys::ALLOW_MFA_BYPASS_KEY.to_string(),
        Value::Bool(entry_allow_bypass),
    );
    entry.insert(keys::TARGET_KEY.to_string(), target.unwrap_or(Value::Null));
    Value::Object(entry)
}

/// Rejects a protected entry whose target host is unknown.
fn validate_protected_target_host(
    raw_object: &Map<String, Value>,
    target: &Option<Value>,
    hosts_by_id: &BTreeMap<String, Value>,
    prefix: &str,
) -> Result<(), ConfigError> {
    if let Some(target_value) = target {
        let target_host = target_value
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !hosts_by_id.contains_key(target_host) {
            return Err(fail(format!(
                "{prefix}.target.host: protected route `{}` target \\
                 references unknown host `{target_host}`",
                raw_object
                    .get(keys::ROUTE_KEY)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )));
        }
    }
    Ok(())
}

/// Parses one protected route entry into its normalized document.
fn parse_protected_route(
    raw: &Value,
    index: usize,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: &[Value],
) -> Result<Value, ConfigError> {
    let prefix = format!(
        "{}: {}[{index}]",
        path.display(),
        keys::PROTECTED_ROUTES_JSON_PATH
    );
    let raw_object = get_object(raw, &prefix)?;
    let target = raw_object
        .get(keys::TARGET_KEY)
        .filter(|value| !value.is_null())
        .cloned();
    validate_protected_target_host(raw_object, &target, hosts_by_id, &prefix)?;
    let entry_route = get_string_field(raw_object, keys::ROUTE_KEY, &prefix)?;
    let entry_hostname = get_optional_string_field(raw_object, keys::HOSTNAME_KEY);
    let entry_via = get_optional_string_field(raw_object, keys::VIA_KEY);
    let entry_access = get_optional_string_field(raw_object, keys::ACCESS_KEY);
    let entry_allow_bypass = raw_object
        .get(keys::ALLOW_MFA_BYPASS_KEY)
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let matches = get_protected_route_matches(routes, &entry_route, &entry_hostname, &prefix)?;
    for route in &matches {
        validate_protected_route_match(
            route,
            &prefix,
            &entry_via,
            &entry_access,
            entry_allow_bypass,
            &target,
        )?;
    }
    Ok(build_protected_route_value(
        entry_route,
        entry_hostname,
        entry_via,
        entry_access,
        entry_allow_bypass,
        target,
    ))
}

/// Parses every protected route entry of a routes document.
fn parse_protected_routes(
    document_object: &Map<String, Value>,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: &[Value],
) -> Result<Vec<Value>, ConfigError> {
    let mut protected_routes: Vec<Value> = Vec::new();
    for (index, raw) in get_optional_array_field(document_object, keys::PROTECTED_ROUTES_KEY)
        .iter()
        .enumerate()
    {
        protected_routes.push(parse_protected_route(
            raw,
            index,
            path,
            hosts_by_id,
            routes,
        )?);
    }
    Ok(protected_routes)
}

/// Parses one OIDC client entry into its normalized document.
fn parse_oidc_client(
    raw: &Value,
    index: usize,
    path: &Path,
    route_by_name: &BTreeMap<String, Value>,
    seen_client_ids: &mut HashSet<String>,
) -> Result<Value, ConfigError> {
    let prefix = format!(
        "{}: {}[{index}]",
        path.display(),
        keys::OIDC_CLIENTS_JSON_PATH
    );
    let mut client = get_object(raw, &prefix)?.clone();
    let client_id = get_string_field(&client, keys::ID_KEY, &prefix)?;
    require_unique(
        seen_client_ids,
        &client_id,
        &format!("{prefix}.id"),
        "OIDC client id",
    )?;
    let route_name = get_string_field(&client, keys::ROUTE_KEY, &prefix)?;
    if !route_by_name.contains_key(&route_name) {
        return Err(fail(format!(
            "{prefix}.route: OIDC client `{client_id}` references \
             unknown route `{route_name}`"
        )));
    }
    client.insert(
        keys::ALLOW_GROUPS_KEY.to_string(),
        Value::Array(get_optional_array_field(&client.clone(), keys::ALLOW_GROUPS_KEY).to_vec()),
    );
    Ok(Value::Object(client))
}

/// Parses every OIDC client entry of a routes document.
fn parse_oidc_clients(
    document_object: &Map<String, Value>,
    path: &Path,
    route_by_name: &BTreeMap<String, Value>,
    seen_client_ids: &mut HashSet<String>,
) -> Result<Vec<Value>, ConfigError> {
    let mut oidc_clients: Vec<Value> = Vec::new();
    for (index, raw) in get_optional_array_field(document_object, keys::OIDC_CLIENTS_KEY)
        .iter()
        .enumerate()
    {
        oidc_clients.push(parse_oidc_client(
            raw,
            index,
            path,
            route_by_name,
            seen_client_ids,
        )?);
    }
    Ok(oidc_clients)
}

/// Builds the normalized routes document from its parsed parts.
fn build_routes_document(
    document_object: &Map<String, Value>,
    portal: bool,
    reserved_labels: HashSet<String>,
    oidc_clients: Vec<Value>,
    protected_routes: Vec<Value>,
    routes: Vec<Value>,
) -> Result<Value, ConfigError> {
    let mut normalized = Map::new();
    normalized.insert(keys::PORTAL_KEY.to_string(), Value::Bool(portal));
    insert_optional_bool_field(&mut normalized, document_object, keys::METRICS_KEY);
    normalized.insert(
        keys::SESSION_COOKIE_KEY.to_string(),
        get_field(
            document_object,
            keys::SESSION_COOKIE_KEY,
            keys::ROUTES_DOCUMENT_LABEL,
        )?
        .clone(),
    );
    normalized.insert(
        keys::TRAEFIK_LABEL_KEY.to_string(),
        get_field(
            document_object,
            keys::TRAEFIK_LABEL_KEY,
            keys::ROUTES_DOCUMENT_LABEL,
        )?
        .clone(),
    );
    insert_optional_bool_field(&mut normalized, document_object, keys::WILDCARD_CERT_KEY);
    let mut reserved: Vec<String> = reserved_labels.into_iter().collect();
    reserved.sort();
    normalized.insert(
        keys::RESERVED_HOSTNAMES_KEY.to_string(),
        Value::Array(reserved.into_iter().map(Value::String).collect()),
    );
    normalized.insert(
        keys::OIDC_CLIENTS_KEY.to_string(),
        Value::Array(oidc_clients),
    );
    normalized.insert(
        keys::PROTECTED_ROUTES_KEY.to_string(),
        Value::Array(protected_routes),
    );
    normalized.insert(keys::ROUTES_KEY.to_string(), Value::Array(routes));
    Ok(Value::Object(normalized))
}

/// Rejects a routes document when the instance lacks a required field.
fn validate_instance_for_routes(
    instance_object: &Map<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    for required_field in [keys::ZONE_KEY, keys::OWNER_KEY] {
        if !instance_object.contains_key(required_field) {
            return Err(fail(format!(
                "{}: routes.yaml requires instance.yaml `{required_field}`",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Returns the reserved hostname labels declared by a routes document.
fn get_reserved_labels(document_object: &Map<String, Value>) -> HashSet<String> {
    get_optional_array_field(document_object, keys::RESERVED_HOSTNAMES_KEY)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// Parses every route entry of a routes document.
fn parse_route_entries(
    state: &mut RouteParseState,
    document_object: &Map<String, Value>,
    path: &Path,
) -> Result<Vec<Value>, ConfigError> {
    let mut routes: Vec<Value> = Vec::new();
    for (index, raw) in get_array_field(
        document_object,
        keys::ROUTES_KEY,
        keys::ROUTES_DOCUMENT_LABEL,
    )?
    .iter()
    .enumerate()
    {
        let prefix = format!("{}: {}[{index}]", path.display(), keys::ROUTES_JSON_PATH);
        let raw_object = get_object(raw, &prefix)?.clone();
        routes.push(parse_route_entry(state, &raw_object, &prefix)?);
    }
    Ok(routes)
}

/// Loads, validates and normalizes the optional `routes.yaml`.
fn parse_routes(
    config_directory: &Path,
    instance: &Value,
    hosts_by_id: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Option<Value>, ConfigError> {
    let path = config_directory.join(keys::ROUTES_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let instance_object = get_object(instance, keys::INSTANCE_DOCUMENT_LABEL)?;
    validate_instance_for_routes(instance_object, &path)?;
    let document = load_checked_document(&path, keys::SCHEMA_ROUTES)?;
    let document_object = get_object(&document, keys::ROUTES_DOCUMENT_LABEL)?;
    let zone = get_string_field(
        instance_object,
        keys::ZONE_KEY,
        keys::INSTANCE_DOCUMENT_LABEL,
    )?;
    let reserved_labels = get_reserved_labels(document_object);
    let portal = get_optional_bool_field(document_object, keys::PORTAL_KEY);
    let hostname_pattern = get_hostname_label_pattern();
    let mut state = RouteParseState {
        zone: &zone,
        portal_host: format!("login.{zone}"),
        portal,
        reserved_labels,
        hostname_pattern,
        hosts_by_id,
        workloads,
        seen_hostnames: HashSet::new(),
        seen_names: HashSet::new(),
        seen_compose_services: HashSet::new(),
        management_routes: 0,
    };
    let routes = parse_route_entries(&mut state, document_object, &path)?;
    let protected_routes = parse_protected_routes(document_object, &path, hosts_by_id, &routes)?;
    let route_by_name = get_routes_by_name(&routes);
    let mut seen_client_ids: HashSet<String> = HashSet::new();
    let oidc_clients =
        parse_oidc_clients(document_object, &path, &route_by_name, &mut seen_client_ids)?;
    let reserved_labels = state.reserved_labels;
    build_routes_document(
        document_object,
        portal,
        reserved_labels,
        oidc_clients,
        protected_routes,
        routes,
    )
    .map(Some)
}

/// Selects the IP for a local probe from a host.
fn resolve_probe_address(
    host: &Value,
    explicit_address: Option<&str>,
) -> Result<String, ConfigError> {
    let addresses = host
        .get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .ok_or_else(|| fail("probe: host has no addresses"))?;
    let selected = match explicit_address {
        Some(key) => addresses.get(key),
        None => addresses
            .get(keys::LAN_KEY)
            .or_else(|| addresses.get(keys::MESH_KEY)),
    };
    selected
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| fail("probe: host has no probe address"))
}

/// Builds one local probe's target string from its host and definition.
pub(crate) fn local_probe_target(
    host: Option<&Value>,
    probe: &Value,
) -> Result<String, ConfigError> {
    if let Some(internal) = probe
        .get(keys::INTERNAL_TARGET_KEY)
        .filter(|value| !value.is_null())
    {
        return Ok(internal.as_str().unwrap_or_default().to_string());
    }
    let host = host.ok_or_else(|| fail("local probe has no host"))?;
    let explicit = probe.get(keys::ADDRESS_KEY).and_then(Value::as_str);
    let ip = resolve_probe_address(host, explicit)?;
    let module = probe
        .get(keys::MODULE_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    if module == keys::MODULE_TCP_CONNECT {
        let port = probe.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
        return Ok(format!("{ip}:{port}"));
    }
    let port_suffix = match probe.get(keys::PORT_KEY) {
        Some(port) if !port.is_null() => format!(":{port}"),
        _ => String::new(),
    };
    let scheme = probe
        .get(keys::SCHEME_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let path_value = probe
        .get(keys::PATH_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(format!("{scheme}://{ip}{port_suffix}{path_value}"))
}

/// Returns the route documents of a routes document, or an empty slice.
pub(crate) fn get_route_documents(routes: &Value) -> &[Value] {
    routes
        .as_object()
        .map(|object| get_optional_array_field(object, keys::ROUTES_KEY))
        .unwrap_or(&[])
}

/// Returns the project named under one route section, when it has one.
///
/// The section is the route's `compose` or `workload` mapping, each of
/// which names its project under the same `project` key.
pub(crate) fn get_route_project<'a>(route: &'a Value, key: &str) -> Option<&'a str> {
    route
        .get(key)
        .and_then(|section| section.get(keys::PROJECT_KEY))
        .and_then(Value::as_str)
}

/// Indexes route documents by their `name`, when they have one.
fn get_routes_by_name(routes: &[Value]) -> BTreeMap<String, Value> {
    let mut by_name = BTreeMap::new();
    for route in routes {
        if let Some(name) = route.get(keys::NAME_KEY).and_then(Value::as_str) {
            by_name.insert(name.to_string(), route.clone());
        }
    }
    by_name
}

/// Maps route names and compose projects to their route definitions.
fn build_route_probe_lookup(routes: Option<&Value>) -> BTreeMap<String, Value> {
    let mut lookup = match routes {
        Some(routes) => get_routes_by_name(get_route_documents(routes)),
        None => BTreeMap::new(),
    };
    if let Some(routes) = routes {
        insert_route_compose_projects(&mut lookup, get_route_documents(routes));
    }
    lookup
}

/// Adds route definitions by compose project to a route lookup.
fn insert_route_compose_projects(lookup: &mut BTreeMap<String, Value>, routes: &[Value]) {
    for route in routes {
        if let Some(project) = get_route_project(route, keys::COMPOSE_KEY) {
            lookup
                .entry(project.to_string())
                .or_insert_with(|| route.clone());
        }
    }
}

/// Returns the workload host id and TCP port a route targets.
fn route_probe_host_port(
    route: &Value,
    workloads: &BTreeMap<String, Value>,
) -> Result<(String, Value), ConfigError> {
    if let Some(compose) = route
        .get(keys::COMPOSE_KEY)
        .filter(|value| !value.is_null())
    {
        let project = get_route_project(route, keys::COMPOSE_KEY)
            .unwrap_or_default()
            .to_string();
        let host = workloads
            .get(&project)
            .and_then(|workload| workload.get(keys::HOST_KEY))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Ok((
            host,
            compose.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null),
        ));
    }
    let Some(target) = route.get(keys::TARGET_KEY).filter(|value| !value.is_null()) else {
        let name = route
            .get(keys::NAME_KEY)
            .map(|value| match value.as_str() {
                Some(text) => text.to_string(),
                None => keys::JSON_SCALAR_TOKENS[2].1.to_string(),
            })
            .unwrap_or_else(|| keys::JSON_SCALAR_TOKENS[2].1.to_string());
        return Err(fail(format!(
            "route `{name}` has no host or port for a probe"
        )));
    };
    Ok((
        target
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        target.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null),
    ))
}

/// Returns true when a host document carries the given address key.
fn host_has_address(host: &Value, address_key: &str) -> bool {
    host.get(keys::ADDRESSES_KEY)
        .and_then(Value::as_object)
        .is_some_and(|addresses| addresses.contains_key(address_key))
}

/// Builds the normalized probe for a probe with an internal target.
fn parse_internal_target_probe(probe: &Map<String, Value>) -> Option<Value> {
    let internal_target = probe
        .get(keys::INTERNAL_TARGET_KEY)
        .filter(|value| !value.is_null())
        .cloned()?;
    let module = probe
        .get(keys::MODULE_KEY)
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| keys::MODULE_HTTP_2XX.to_string());
    let mut probe = probe.clone();
    probe.insert(keys::HOST_KEY.to_string(), Value::Null);
    probe.insert(keys::PORT_KEY.to_string(), Value::Null);
    probe.insert(keys::SCHEME_KEY.to_string(), Value::Null);
    probe.insert(keys::PATH_KEY.to_string(), Value::Null);
    probe.insert(keys::ADDRESS_KEY.to_string(), Value::Null);
    probe.insert(keys::MODULE_KEY.to_string(), Value::String(module));
    probe.insert(keys::INTERNAL_TARGET_KEY.to_string(), internal_target);
    probe.insert(keys::ROUTE_KEY.to_string(), Value::Null);
    Some(Value::Object(probe))
}

/// Resolves the host, port and module of a probe that references a route.
fn resolve_route_probe_target(
    probe: &Map<String, Value>,
    route_key_text: &str,
    prefix: &str,
    service: &str,
    lookup: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<(String, Value, String), ConfigError> {
    let route = lookup.get(route_key_text).ok_or_else(|| {
        fail(format!(
            "{prefix}.route: probe `{service}` references \
             unknown route `{route_key_text}`"
        ))
    })?;
    let (route_host, route_port) = route_probe_host_port(route, workloads)?;
    let port = probe
        .get(keys::PORT_KEY)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(route_port);
    let module = get_optional_string_field(probe, keys::MODULE_KEY).unwrap_or_else(|| {
        route
            .get(keys::PROBE_MODULE_KEY)
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| keys::MODULE_HTTP_2XX.to_string())
    });
    Ok((route_host, port, module))
}

/// Rejects a probe whose address selection the host cannot serve.
fn validate_probe_address(
    host: &Value,
    explicit_address: &Option<String>,
    prefix: &str,
    service: &str,
    host_id: &str,
) -> Result<(), ConfigError> {
    match explicit_address {
        Some(explicit) => {
            if !host_has_address(host, explicit) {
                return Err(fail(format!(
                    "{prefix}.address: probe `{service}`: host `{host_id}` \
                     has no {explicit} address"
                )));
            }
        }
        None => {
            if !host_has_address(host, keys::LAN_KEY) && !host_has_address(host, keys::MESH_KEY) {
                return Err(fail(format!(
                    "{prefix}.host: probe `{service}`: host `{host_id}` has no \
                     lan or mesh address"
                )));
            }
        }
    }
    Ok(())
}

/// Returns the scheme and path values of a probe for its module.
fn build_probe_scheme_path(
    module: &str,
    port: &Value,
    probe: &Map<String, Value>,
    prefix: &str,
    service: &str,
) -> Result<(Value, Value), ConfigError> {
    if module != keys::MODULE_TCP_CONNECT {
        return Ok((
            probe
                .get(keys::SCHEME_KEY)
                .cloned()
                .unwrap_or_else(|| Value::String(keys::DEFAULT_TARGET_SCHEME.to_string())),
            probe
                .get(keys::PATH_KEY)
                .cloned()
                .unwrap_or_else(|| Value::String(keys::DEFAULT_PROBE_PATH.to_string())),
        ));
    }
    if port.is_null() {
        return Err(fail(format!(
            "{prefix}.port: probe `{service}` tcp_connect requires a port"
        )));
    }
    Ok((Value::Null, Value::Null))
}

/// Writes the resolved fields back into one probe document.
fn finish_probe(
    probe: &mut Map<String, Value>,
    host_id: String,
    port: Value,
    scheme_path: (Value, Value),
    explicit_address: Option<String>,
    module: String,
    route_key: Option<String>,
) {
    let (scheme_value, path_value) = scheme_path;
    probe.insert(keys::HOST_KEY.to_string(), Value::String(host_id));
    probe.insert(keys::PORT_KEY.to_string(), port);
    probe.insert(keys::SCHEME_KEY.to_string(), scheme_value);
    probe.insert(keys::PATH_KEY.to_string(), path_value);
    probe.insert(
        keys::ADDRESS_KEY.to_string(),
        explicit_address.map(Value::String).unwrap_or(Value::Null),
    );
    probe.insert(keys::MODULE_KEY.to_string(), Value::String(module));
    probe.insert(keys::INTERNAL_TARGET_KEY.to_string(), Value::Null);
    probe.insert(
        keys::ROUTE_KEY.to_string(),
        route_key.map(Value::String).unwrap_or(Value::Null),
    );
}

/// Parses one `probes.yaml` entry into its normalized document.
fn parse_probe(
    raw: &Value,
    index: usize,
    path: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    lookup: &BTreeMap<String, Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Value, ConfigError> {
    let prefix = format!("{}: {}[{index}]", path.display(), keys::PROBES_JSON_PATH);
    let mut probe = get_object(raw, &prefix)?.clone();
    let service = get_string_field(&probe, keys::SERVICE_KEY, &prefix)?;
    if let Some(internal) = parse_internal_target_probe(&probe) {
        return Ok(internal);
    }
    let route_key = get_optional_string_field(&probe, keys::ROUTE_KEY);
    let (host_id, port, module) = match &route_key {
        Some(route_key_text) => resolve_route_probe_target(
            &probe,
            route_key_text,
            &prefix,
            &service,
            lookup,
            workloads,
        )?,
        None => {
            let host_id = get_string_field(&probe, keys::HOST_KEY, &prefix)?;
            let port = probe.get(keys::PORT_KEY).cloned().unwrap_or(Value::Null);
            let module = get_string_field(&probe, keys::MODULE_KEY, &prefix)?;
            (host_id, port, module)
        }
    };
    let Some(host) = hosts_by_id.get(&host_id) else {
        return Err(fail(format!(
            "{prefix}.host: probe `{service}` references unknown host `{host_id}`"
        )));
    };
    let explicit_address = get_optional_string_field(&probe, keys::ADDRESS_KEY);
    validate_probe_address(host, &explicit_address, &prefix, &service, &host_id)?;
    let (scheme_value, path_value) =
        build_probe_scheme_path(&module, &port, &probe, &prefix, &service)?;
    finish_probe(
        &mut probe,
        host_id,
        port,
        (scheme_value, path_value),
        explicit_address,
        module,
        route_key,
    );
    Ok(Value::Object(probe))
}

/// Rejects probes that resolve to the same local target twice.
fn validate_unique_probes(
    probes: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
    path: &Path,
) -> Result<(), ConfigError> {
    let mut seen_probes: HashSet<(String, String, String)> = HashSet::new();
    for probe in probes {
        let host = probe
            .get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .and_then(|host_id| hosts_by_id.get(host_id));
        let target = local_probe_target(host, probe)?;
        let key = (
            target.clone(),
            probe
                .get(keys::MODULE_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            probe
                .get(keys::SERVICE_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        );
        if !seen_probes.insert(key) {
            return Err(fail(format!(
                "{}: duplicate probe `{}` for `{target}`",
                path.display(),
                probe
                    .get(keys::SERVICE_KEY)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )));
        }
    }
    Ok(())
}

/// Loads, validates and normalizes the optional `probes.yaml`.
fn parse_probes(
    config_directory: &Path,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: Option<&Value>,
    workloads: &BTreeMap<String, Value>,
) -> Result<Vec<Value>, ConfigError> {
    let path = config_directory.join(keys::PROBES_FILE);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let document = load_checked_document(&path, keys::SCHEMA_PROBES)?;
    let document_object = get_object(&document, keys::PROBES_DOCUMENT_LABEL)?;
    let lookup = build_route_probe_lookup(routes);
    let mut probes: Vec<Value> = Vec::new();
    for (index, raw) in get_array_field(
        document_object,
        keys::PROBES_KEY,
        keys::PROBES_DOCUMENT_LABEL,
    )?
    .iter()
    .enumerate()
    {
        probes.push(parse_probe(
            raw,
            index,
            &path,
            hosts_by_id,
            &lookup,
            workloads,
        )?);
    }
    validate_unique_probes(&probes, hosts_by_id, &path)?;
    Ok(probes)
}

/// Validates `svc:<host>/...` references in one label mapping.
fn validate_label_service_references(
    labels: &Map<String, Value>,
    owner: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for (label_key, label_value) in labels {
        let Some(text) = label_value.as_str() else {
            continue;
        };
        for segment in text.split(',') {
            let segment = segment.trim();
            let Some(target) = segment.strip_prefix("svc:") else {
                continue;
            };
            let referenced_host = target.split('/').next().unwrap_or_default();
            if !target.contains('/') || referenced_host.is_empty() {
                return Err(fail(format!(
                    "{owner} label `{label_key}` has malformed service \
                     target `{segment}`"
                )));
            }
            if !hosts_by_id.contains_key(referenced_host) {
                return Err(fail(format!(
                    "{owner} label `{label_key}` references unknown host \
                     `{referenced_host}`"
                )));
            }
        }
    }
    Ok(())
}

/// Returns the native service documents of an agent host document.
fn get_native_services(otti: &Value) -> &[Value] {
    otti.as_object()
        .map(|object| get_optional_array_field(object, keys::NATIVE_SERVICES_KEY))
        .unwrap_or(&[])
}

/// Returns the otti document of a host when the host is an agent host.
fn get_agent_otti(host: &Value) -> Option<&Value> {
    let otti = host.get(keys::OTTI_KEY).filter(|value| !value.is_null())?;
    match otti.get(keys::KIND_KEY).and_then(Value::as_str) {
        Some(keys::OTTI_AGENT_KIND) => Some(otti),
        _ => None,
    }
}

/// Rejects role references to unknown hosts.
fn validate_role_host_references(
    roles: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for (role, host_id) in roles {
        let host_text = host_id.as_str().unwrap_or_default();
        if !hosts_by_id.contains_key(host_text) {
            return Err(fail(format!(
                "instance.roles.{role} references unknown host `{host_text}`"
            )));
        }
    }
    Ok(())
}

/// Rejects a host parent that is unknown or forms a cycle.
fn validate_host_parent(
    host_id: &str,
    parent_id: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    if !hosts_by_id.contains_key(parent_id) {
        return Err(fail(format!(
            "host `{host_id}` parent references unknown host `{parent_id}`"
        )));
    }
    let mut seen: HashSet<String> = HashSet::from([host_id.to_string()]);
    let mut current = Some(parent_id.to_string());
    while let Some(current_id) = current {
        if !seen.insert(current_id.clone()) {
            return Err(fail(format!("host `{host_id}` parent cycle")));
        }
        current = hosts_by_id
            .get(&current_id)
            .and_then(|value| value.get(keys::PARENT_KEY))
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    Ok(())
}

/// Rejects an agent whose otti server has no address for the chosen key.
fn validate_otti_server_address(
    otti: &Value,
    roles: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    let server_host_id = roles
        .get(keys::ROLE_OTTI_SERVER)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let server_host = &hosts_by_id[server_host_id];
    let server_key = otti
        .get(keys::SERVER_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !host_has_address(server_host, &server_key) {
        return Err(fail(format!(
            "role `otti_server` host `{server_host_id}` has no {server_key} address"
        )));
    }
    Ok(())
}

/// Validates the label service references of one agent host document.
fn validate_host_labels(
    otti: &Value,
    host_id: &str,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    if let Some(labels) = otti.get(keys::LABELS_KEY).and_then(Value::as_object) {
        validate_label_service_references(labels, &format!("host `{host_id}`"), hosts_by_id)?;
    }
    for service in get_native_services(otti) {
        if let Some(labels) = service.get(keys::LABELS_KEY).and_then(Value::as_object) {
            let service_name = service
                .get(keys::NAME_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default();
            validate_label_service_references(
                labels,
                &format!("host `{host_id}` native service `{service_name}`"),
                hosts_by_id,
            )?;
        }
    }
    Ok(())
}

/// Validates role, parent and otti server references across hosts.
fn validate_host_references(
    instance: &Value,
    hosts: &[Value],
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    let instance_object = get_object(instance, keys::INSTANCE_DOCUMENT_LABEL)?;
    let roles = get_object_field(
        instance_object,
        keys::ROLES_KEY,
        keys::INSTANCE_DOCUMENT_LABEL,
    )?;
    validate_role_host_references(roles, hosts_by_id)?;
    for host in hosts {
        let host_id = host
            .get(keys::ID_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(parent_id) = host
            .get(keys::PARENT_KEY)
            .and_then(Value::as_str)
            .map(str::to_string)
            .as_deref()
        {
            validate_host_parent(&host_id, parent_id, hosts_by_id)?;
        }
        if let Some(otti) = get_agent_otti(host) {
            validate_otti_server_address(otti, roles, hosts_by_id)?;
        }
    }
    for host in hosts {
        if let Some(otti) = get_agent_otti(host) {
            let host_id = host
                .get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default();
            validate_host_labels(otti, host_id, hosts_by_id)?;
        }
    }
    Ok(())
}

/// Rejects routes when the ingress roles or their mesh addresses are missing.
fn validate_ingress_role_addresses(
    instance_object: &Map<String, Value>,
    hosts_by_id: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    let roles = get_object_field(
        instance_object,
        keys::ROLES_KEY,
        keys::INSTANCE_DOCUMENT_LABEL,
    )?;
    for role_key in [keys::ROLE_INGRESS_ROUTING, keys::ROLE_INGRESS_EDGE] {
        if !roles.contains_key(role_key) {
            return Err(fail(format!(
                "routes.yaml requires instance.roles.{role_key}"
            )));
        }
    }
    let routing_id = roles
        .get(keys::ROLE_INGRESS_ROUTING)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let edge_id = roles
        .get(keys::ROLE_INGRESS_EDGE)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !host_has_address(&hosts_by_id[routing_id.as_str()], keys::MESH_KEY) {
        return Err(fail(format!(
            "role `ingress_routing` host `{routing_id}` has no mesh address"
        )));
    }
    if !host_has_address(&hosts_by_id[edge_id.as_str()], keys::MESH_KEY) {
        return Err(fail(format!(
            "role `ingress_edge` host `{edge_id}` has no mesh address"
        )));
    }
    Ok(())
}

/// Rejects native services whose route is unknown or not native access.
fn validate_native_service_routes(
    otti: &Value,
    host_id: &str,
    route_by_name: &BTreeMap<String, Value>,
) -> Result<(), ConfigError> {
    for service in get_native_services(otti) {
        let Some(route_name) = service.get(keys::ROUTE_KEY).and_then(Value::as_str) else {
            continue;
        };
        let service_name = service
            .get(keys::NAME_KEY)
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(route) = route_by_name.get(route_name) else {
            return Err(fail(format!(
                "host `{host_id}` native service `{service_name}` \
                 route references unknown route `{route_name}`"
            )));
        };
        if route.get(keys::ACCESS_KEY).and_then(Value::as_str) != Some(keys::ACCESS_NATIVE) {
            return Err(fail(format!(
                "host `{host_id}` native service `{service_name}` \
                 route `{route_name}` must have native access"
            )));
        }
    }
    Ok(())
}

/// Validates role-based listener addresses and native route labels.
fn validate_route_references(
    instance: &Value,
    hosts_by_id: &BTreeMap<String, Value>,
    routes: Option<&Value>,
) -> Result<(), ConfigError> {
    let instance_object = get_object(instance, keys::INSTANCE_DOCUMENT_LABEL)?;
    let mut route_by_name: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(routes_value) = routes {
        validate_ingress_role_addresses(instance_object, hosts_by_id)?;
        route_by_name = get_routes_by_name(get_route_documents(routes_value));
    }
    for host in hosts_by_id.values() {
        if let Some(otti) = get_agent_otti(host) {
            let host_id = host
                .get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default();
            validate_native_service_routes(otti, host_id, &route_by_name)?;
        }
    }
    Ok(())
}

/// Resolves one configured blueprint overlay directory, or reports it.
fn get_blueprint_directory(
    config_directory: &Path,
    entry_text: &str,
) -> Result<PathBuf, ConfigError> {
    let directory = config_directory.join(entry_text);
    match directory.canonicalize() {
        Ok(canonical) if canonical.is_dir() => Ok(canonical),
        _ => Err(fail(format!(
            "{}: {}: `{entry_text}` is not a directory",
            config_directory.join(keys::INSTANCE_FILE).display(),
            keys::BLUEPRINT_DIRECTORIES_JSON_PATH
        ))),
    }
}

/// Resolves configured blueprint overlay directories relative to the config.
fn resolve_blueprint_directories(
    config_directory: &Path,
    instance: &Value,
) -> Result<Vec<PathBuf>, ConfigError> {
    let mut directories = Vec::new();
    let entries = instance
        .as_object()
        .map(|object| get_optional_array_field(object, keys::BLUEPRINT_DIRECTORIES_KEY).to_vec())
        .unwrap_or_default();
    for entry in entries {
        let entry_text = entry.as_str().unwrap_or_default().to_string();
        directories.push(get_blueprint_directory(config_directory, &entry_text)?);
    }
    Ok(directories)
}

/// Loads and fully validates one config directory.
pub fn load_config(config_directory: &Path) -> Result<Config, ConfigError> {
    if !config_directory.is_dir() {
        return Err(fail(format!(
            "{}: config directory not found",
            config_directory.display()
        )));
    }
    let instance = parse_instance(config_directory)?;
    let blueprint_directories = resolve_blueprint_directories(config_directory, &instance)?;
    let networks = get_instance_networks(&instance);
    let (hosts, hosts_by_id) = parse_hosts(config_directory, &networks)?;
    let workloads = load_workloads(config_directory, &hosts_by_id, &instance)?;
    let routes = parse_routes(config_directory, &instance, &hosts_by_id, &workloads)?;
    let probes = parse_probes(config_directory, &hosts_by_id, routes.as_ref(), &workloads)?;
    validate_host_references(&instance, &hosts, &hosts_by_id)?;
    validate_route_references(&instance, &hosts_by_id, routes.as_ref())?;
    Ok(Config {
        instance,
        hosts,
        hosts_by_id,
        routes,
        probes,
        workloads,
        blueprint_directories,
    })
}
