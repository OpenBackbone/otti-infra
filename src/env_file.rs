//! Environment file parsing, merging and validation helpers.
//!
//! Ported from otti-platform `platform/apply/bundle.py` (Apache-2.0).

use crate::constant as keys;
use crate::error::EnvError;
use crate::text::{
    build_templated_text, is_python_whitespace, strip_python_whitespace,
    trim_end_python_whitespace, trim_start_python_whitespace,
};
use std::collections::BTreeMap;

/// Parses `KEY=VALUE` env text, ignoring blank and comment lines.
pub fn parse_env(text: &str) -> Result<BTreeMap<String, String>, EnvError> {
    let mut values = BTreeMap::new();
    if text.is_empty() {
        return Ok(values);
    }
    let lines = split_env_lines(text);
    let mut index = 0;
    while index < lines.len() {
        let line_number = index + 1;
        let stripped = strip_python_whitespace(&lines[index]);
        index += 1;
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        let Some(equals_index) = stripped.find(keys::ENV_EQUALS_SIGN) else {
            return Err(EnvError::new(build_templated_text(
                keys::ENV_LINE_MESSAGE,
                &[("{line}", &line_number.to_string())],
            )));
        };
        let key = strip_python_whitespace(&stripped[..equals_index]);
        if !is_valid_env_key(key) {
            return Err(EnvError::new(build_templated_text(
                keys::ENV_KEY_MESSAGE,
                &[("{line}", &line_number.to_string())],
            )));
        }
        let mut value =
            strip_python_whitespace(&stripped[equals_index + keys::ENV_EQUALS_SIGN.len()..])
                .to_string();
        if !value.is_empty() && !is_quoted_value_terminated(&value) {
            let mut parts = vec![value];
            while !is_quoted_value_terminated(&parts.join(keys::LINE_ENDING)) {
                if index >= lines.len() {
                    return Err(EnvError::new(build_templated_text(
                        keys::ENV_UNTERMINATED_MESSAGE,
                        &[("{line}", &line_number.to_string())],
                    )));
                }
                parts.push(lines[index].clone());
                index += 1;
            }
            value = strip_python_whitespace(&parts.join(keys::LINE_ENDING)).to_string();
        }
        values.insert(key.to_string(), value);
    }
    Ok(values)
}

/// Merges rendered and host-only env text, with host keys winning.
pub fn merge_env(rendered_text: &str, host_text: &str) -> Result<String, EnvError> {
    let mut merged = parse_env(rendered_text)?;
    merged.extend(parse_env(host_text)?);
    let mut text = String::new();
    for (key, value) in &merged {
        text.push_str(key);
        text.push_str(keys::ENV_EQUALS_SIGN);
        text.push_str(value);
        text.push_str(keys::LINE_ENDING);
    }
    Ok(text)
}

/// Fails when any required key is missing or empty in merged env values.
pub fn validate_env_keys(
    env_values: &BTreeMap<String, String>,
    required_keys: &[String],
) -> Result<(), EnvError> {
    for key in required_keys {
        let is_present = match env_values.get(key) {
            Some(value) => !strip_python_whitespace(&unquote_env_value(value)).is_empty(),
            None => false,
        };
        if !is_present {
            return Err(EnvError::new(build_templated_text(
                keys::ENV_REQUIRED_MESSAGE,
                &[("{key}", key)],
            )));
        }
    }
    Ok(())
}

/// Splits env text into lines on Python `splitlines` boundaries.
pub(crate) fn split_env_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' => {
                if characters.peek() == Some(&'\n') {
                    characters.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            ch if keys::CHANGED_PATH_LINE_BREAKS.contains(&ch) => {
                lines.push(std::mem::take(&mut current));
            }
            ch => current.push(ch),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Returns whether one env key matches the `KEY` pattern.
fn is_valid_env_key(key: &str) -> bool {
    let mut characters = key.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Returns the byte offset of the matching closing quote, honoring `\"` escapes.
fn find_closing_quote(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (index, character) in text.char_indices().skip(1) {
        if quote == '"' && escaped {
            escaped = false;
            continue;
        }
        if quote == '"' && character == '\\' {
            escaped = true;
            continue;
        }
        if character == quote {
            return Some(index);
        }
    }
    None
}

/// Returns whether a quoted value beginning with its quote is closed.
fn is_quoted_value_terminated(value: &str) -> bool {
    let mut characters = value.chars();
    let Some(quote) = characters.next() else {
        return true;
    };
    if quote != '\'' && quote != '"' {
        return true;
    }
    find_closing_quote(value, quote).is_some()
}

/// Returns an env value with quotes and inline comments stripped.
pub(crate) fn unquote_env_value(value: &str) -> String {
    let text = strip_python_whitespace(value);
    let mut quoted_indices = text.char_indices();
    if let Some((_, quote)) = quoted_indices.next()
        && (quote == '\'' || quote == '"')
    {
        if let Some(index) = find_closing_quote(text, quote) {
            let trailing = trim_start_python_whitespace(&text[index + quote.len_utf8()..]);
            if trailing.is_empty() || trailing.starts_with('#') {
                return text[quote.len_utf8()..index].to_string();
            }
        }
        return text.to_string();
    }
    let mut previous: Option<char> = None;
    for (index, character) in text.char_indices() {
        if character == '#' && (index == 0 || previous.is_some_and(is_python_whitespace)) {
            return trim_end_python_whitespace(&text[..index]).to_string();
        }
        previous = Some(character);
    }
    text.to_string()
}
