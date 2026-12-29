//! Compose wait/pull parsing and health verification helpers.

use super::{ApplyArguments, get_service_value};
use crate::bundle::{Bundle, select_compose_file};
use crate::constant as keys;
use crate::env_file::split_env_lines;
use crate::error::ApplyError;
use crate::otti_client::{convert_json_value_to_text, is_json_value_truthy};
use crate::text::build_templated_text;
use crate::text::strip_python_whitespace;
use serde_json::Value;

/// Returns the integer text of a service wait conversion, when it succeeds.
fn get_python_int_text(value: &Value) -> Option<String> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .map(|integer| integer.to_string())
            .or_else(|| number.as_u64().map(|integer| integer.to_string()))
            .or_else(|| number.as_f64().and_then(get_float_int_text)),
        Value::String(text) => get_string_int_text(text),
        _ => None,
    }
}

/// Returns the integer text of truncating one float, when finite.
fn get_float_int_text(number: f64) -> Option<String> {
    if !number.is_finite() {
        return None;
    }
    let truncated = number.trunc();
    if truncated == 0.0 {
        return Some(keys::JSON_ZERO_TEXT.to_string());
    }
    let text = format!("{:.0}", truncated);
    Some(text.trim_start_matches(keys::POSITIVE_SIGN).to_string())
}

/// Returns the integer text of parsing one string like Python `int()`.
fn get_string_int_text(text: &str) -> Option<String> {
    let (negative, digits) = parse_python_integer_digits(text, 10)?;
    let joined: String = digits
        .iter()
        .map(|digit| char::from_digit(u32::from(*digit), 10).unwrap_or_default())
        .collect();
    let normalized = joined.trim_start_matches('0');
    let normalized = if normalized.is_empty() {
        keys::JSON_ZERO_TEXT
    } else {
        normalized
    };
    if normalized == keys::JSON_ZERO_TEXT {
        return Some(keys::JSON_ZERO_TEXT.to_string());
    }
    if negative {
        Some(format!("{}{}", keys::NEGATIVE_SIGN, normalized))
    } else {
        Some(normalized.to_string())
    }
}

/// Parses one Python `int()` string into a sign and its digit values.
///
/// Python's `int()` trims Unicode whitespace except U+001C through U+001F and
/// accepts any Unicode decimal digit (category Nd).
fn parse_python_integer_digits(text: &str, radix: u32) -> Option<(bool, Vec<u8>)> {
    let stripped =
        text.trim_matches(|ch: char| ch.is_whitespace() && !matches!(ch, '\u{1c}'..='\u{1f}'));
    if stripped.is_empty() {
        return None;
    }
    let (negative, digits) = match stripped.strip_prefix(keys::NEGATIVE_SIGN) {
        Some(rest) => (true, rest),
        None => match stripped.strip_prefix(keys::POSITIVE_SIGN) {
            Some(rest) => (false, rest),
            None => (false, stripped),
        },
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
    {
        return None;
    }
    let mut values: Vec<u8> = Vec::new();
    for character in digits.chars() {
        if character == '_' {
            continue;
        }
        let codepoint = character as u32;
        let digit = keys::UNICODE_DECIMAL_DIGIT_ZERO_STARTS
            .iter()
            .find(|&&start| (start..start + 10).contains(&codepoint))
            .map(|&start| codepoint - start)?;
        if digit >= radix {
            return None;
        }
        values.push(digit as u8);
    }
    if values.is_empty() {
        return None;
    }
    Some((negative, values))
}

/// Builds one service wait error naming the target.
fn build_wait_seconds_error(bundle: &Bundle, message: &str) -> ApplyError {
    ApplyError::new(build_templated_text(
        message,
        &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
    ))
}

/// Builds one compose container error with name and one detail field.
fn build_compose_entry_error(
    message: &str,
    name: &str,
    placeholder: &str,
    value: &str,
) -> ApplyError {
    ApplyError::new(build_templated_text(
        message,
        &[(keys::NAME_PLACEHOLDER, name), (placeholder, value)],
    ))
}

/// Returns the service.yaml wait timeout of a bundle as decimal text.
pub(super) fn compose_wait_seconds(bundle: &Bundle) -> Result<String, ApplyError> {
    let value = match get_service_value(bundle, keys::SERVICE_WAIT_KEY) {
        Some(value) => value.clone(),
        None => {
            return Ok(keys::DEFAULT_WAIT_SECONDS.to_string());
        }
    };
    if value.is_boolean() {
        return Err(build_wait_seconds_error(
            bundle,
            keys::SERVICE_WAIT_INTEGER_MESSAGE,
        ));
    }
    let text = match get_python_int_text(&value) {
        Some(text) => text,
        None => {
            return Err(build_wait_seconds_error(
                bundle,
                keys::SERVICE_WAIT_INTEGER_MESSAGE,
            ));
        }
    };
    let is_positive = !text.starts_with(keys::NEGATIVE_SIGN) && text != keys::JSON_ZERO_TEXT;
    if !is_positive {
        return Err(build_wait_seconds_error(
            bundle,
            keys::SERVICE_WAIT_POSITIVE_MESSAGE,
        ));
    }
    Ok(text)
}

/// Returns whether pull should run and whether a full pull was requested.
pub(super) fn should_pull(arguments: &ApplyArguments, bundle: &Bundle) -> (bool, bool) {
    if arguments.no_pull {
        return (false, false);
    }
    if arguments.pull {
        return (true, true);
    }
    let is_never = match get_service_value(bundle, keys::PULL_FLAG) {
        Some(Value::String(text)) => {
            strip_python_whitespace(text).to_lowercase() == keys::PULL_NEVER_VALUE
        }
        _ => false,
    };
    if is_never {
        return (false, false);
    }
    (true, false)
}

/// Parses docker compose ps JSON array or NDJSON output into entries.
fn parse_compose_ps_entries(output: &str) -> Result<Vec<Value>, ApplyError> {
    let text = strip_python_whitespace(output);
    if text.is_empty() {
        return Err(ApplyError::new(keys::COMPOSE_PS_EMPTY_MESSAGE));
    }
    let entries = match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(items)) => items,
        Ok(document @ Value::Object(_)) => vec![document],
        Ok(_) => {
            return Err(ApplyError::new(keys::COMPOSE_PS_SHAPE_MESSAGE));
        }
        Err(_) => parse_compose_ps_ndjson(text)?,
    };
    if entries.is_empty() {
        return Err(ApplyError::new(keys::COMPOSE_PS_NONE_MESSAGE));
    }
    Ok(entries)
}

/// Parses each non-empty line of compose ps output as one JSON entry.
fn parse_compose_ps_ndjson(text: &str) -> Result<Vec<Value>, ApplyError> {
    let mut entries = Vec::new();
    for line in split_env_lines(text) {
        let line_text = strip_python_whitespace(&line).to_string();
        if line_text.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(&line_text) {
            Ok(entry) => entries.push(entry),
            Err(error) => {
                return Err(ApplyError::new(build_templated_text(
                    keys::COMPOSE_PS_PARSE_MESSAGE,
                    &[(keys::ERROR_PLACEHOLDER, &error.to_string())],
                )));
            }
        }
    }
    Ok(entries)
}

/// Returns the first truthy member text of a compose ps entry, if any.
fn get_truthy_member_text(entry: &Value, keys_to_try: &[&str]) -> Option<String> {
    for key in keys_to_try {
        if let Some(value) = entry.get(*key)
            && is_json_value_truthy(value)
        {
            return Some(convert_json_value_to_text(value));
        }
    }
    None
}

/// Returns the text spelling of one member, or empty when falsy.
fn get_ps_member_text(entry: &Value, key: &str) -> String {
    match entry.get(key) {
        Some(value) if is_json_value_truthy(value) => convert_json_value_to_text(value),
        _ => String::new(),
    }
}

/// Returns the normalized health text of a compose ps entry.
fn get_ps_health_text(entry: &Value) -> String {
    match entry.get(keys::PS_HEALTH_KEY) {
        Some(value) if !value.is_null() => {
            strip_python_whitespace(&convert_json_value_to_text(value)).to_lowercase()
        }
        _ => String::new(),
    }
}

/// Verifies every Compose container is running and healthy when checked.
pub(super) fn verify_compose_health(output: &str) -> Result<(), ApplyError> {
    for entry in parse_compose_ps_entries(output)? {
        if !entry.is_object() {
            return Err(ApplyError::new(keys::COMPOSE_PS_ENTRY_MESSAGE));
        }
        let name = get_truthy_member_text(&entry, &[keys::PS_NAME_KEY, keys::PS_SERVICE_KEY])
            .unwrap_or_else(|| keys::CONTAINER_FALLBACK_NAME.to_string());
        let state =
            strip_python_whitespace(&get_ps_member_text(&entry, keys::PS_STATE_KEY)).to_lowercase();
        let status = get_ps_member_text(&entry, keys::PS_STATUS_KEY);
        let status_lower = status.to_lowercase();
        if !state.is_empty() {
            if state != keys::CONTAINER_RUNNING_STATE {
                return Err(build_compose_entry_error(
                    keys::COMPOSE_NOT_RUNNING_STATE_MESSAGE,
                    &name,
                    keys::STATE_PLACEHOLDER,
                    &state,
                ));
            }
        } else {
            let is_not_running = !status_lower.starts_with(keys::COMPOSE_UP_COMMAND)
                || status_lower.contains(keys::CONTAINER_UNHEALTHY_TEXT)
                || status_lower.contains(keys::CONTAINER_EXITED_TEXT);
            if is_not_running {
                return Err(build_compose_entry_error(
                    keys::COMPOSE_NOT_RUNNING_STATUS_MESSAGE,
                    &name,
                    keys::STATUS_PLACEHOLDER,
                    &status,
                ));
            }
        }
        let health = get_ps_health_text(&entry);
        if !health.is_empty()
            && health != keys::CONTAINER_HEALTHY_VALUE
            && health != keys::CONTAINER_NO_HEALTH_VALUE
        {
            return Err(build_compose_entry_error(
                keys::COMPOSE_NOT_HEALTHY_HEALTH_MESSAGE,
                &name,
                keys::HEALTH_PLACEHOLDER,
                &health,
            ));
        }
        if status_lower.contains(keys::CONTAINER_UNHEALTHY_MARKER)
            || status_lower.contains(keys::CONTAINER_STARTING_MARKER)
        {
            return Err(build_compose_entry_error(
                keys::COMPOSE_NOT_HEALTHY_STATUS_MESSAGE,
                &name,
                keys::STATUS_PLACEHOLDER,
                &status,
            ));
        }
    }
    Ok(())
}

/// Returns the compose `-f` arguments of one bundle.
pub(super) fn get_compose_args(bundle: &Bundle) -> Result<Vec<String>, crate::error::BundleError> {
    let compose_file = select_compose_file(bundle)?;
    let mut compose_args = vec![keys::COMPOSE_FILE_FLAG.to_string(), compose_file];
    if bundle
        .files
        .contains_key(keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME)
    {
        compose_args.push(keys::COMPOSE_FILE_FLAG.to_string());
        compose_args.push(keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME.to_string());
    }
    Ok(compose_args)
}

/// Returns the compose pull command parts for one pull mode.
pub(super) fn get_pull_parts(full_pull: bool) -> Vec<String> {
    if full_pull {
        return vec![keys::PULL_FLAG.to_string()];
    }
    vec![
        keys::PULL_FLAG.to_string(),
        keys::DEFAULT_PULL_FLAG.to_string(),
        keys::DEFAULT_PULL_POLICY.to_string(),
    ]
}
