//! YAML parsing with duplicate-key rejection and file/UTF-8 error formatting.

use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::text::build_python_string_repr;
use serde::Deserialize;
use serde::de::{Error as DeError, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fmt;
use std::path::Path;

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

/// Formats one filesystem error the way Python's `OSError` string does.
pub(super) fn format_os_error(path: &Path, error: &std::io::Error) -> String {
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

/// Formats one YAML parse error with its source path.
pub(super) fn format_yaml_error(path: &Path, error: &serde_yaml::Error) -> String {
    format!("{}: {error}", path.display())
}

/// Reads one document file as text, reporting decoding errors like Python.
pub(super) fn read_document_text(path: &Path) -> Result<String, ConfigError> {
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
