//! Minimal Otti HTTP client for deployment change records.
//!
//! Ported from otti-platform `platform/apply/otti_client.py` (Apache-2.0).

use crate::bundle::strip_python_whitespace;
use crate::config::build_python_string_repr;
use crate::constant as keys;
use crate::error::OttiError;
use crate::render_emitters::build_templated_text;
use serde::Serialize;
use serde_json::{Map, Value};
use std::fmt;
use std::io;
use std::time::Duration;

/// One JSON HTTP request to the Otti server.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// HTTP method.
    pub method: String,
    /// Absolute request URL.
    pub url: String,
    /// Bearer token for the authorization header.
    pub token: String,
    /// JSON request body bytes.
    pub body: Vec<u8>,
    /// Timeout in seconds.
    pub timeout_seconds: u64,
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("token", &keys::REDACTED_TOKEN_TEXT)
            .field("body", &self.body)
            .field("timeout_seconds", &self.timeout_seconds)
            .finish()
    }
}

/// One raw HTTP response from the Otti server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response body bytes.
    pub body: Vec<u8>,
}

/// Sends HTTP requests to the Otti server.
pub trait HttpRequester {
    /// Sends one request; the error text describes a connection failure.
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String>;
}

/// Sends Otti requests through ureq over rustls.
pub struct UreqHttpRequester;

impl HttpRequester for UreqHttpRequester {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(request.timeout_seconds)))
            .http_status_as_error(false)
            .build();
        let agent = ureq::Agent::new_with_config(config);
        let authorization = format!("{}{}", keys::HTTP_BEARER_PREFIX, request.token);
        match request.method.as_str() {
            keys::HTTP_METHOD_POST => {
                let response = agent
                    .post(&request.url)
                    .header(keys::HTTP_AUTHORIZATION_HEADER, &authorization)
                    .header(keys::HTTP_CONTENT_TYPE_HEADER, keys::OTTI_JSON_CONTENT_TYPE)
                    .header(keys::HTTP_ACCEPT_HEADER, keys::OTTI_JSON_CONTENT_TYPE)
                    .send(request.body.clone());
                convert_ureq_response(response)
            }
            keys::HTTP_METHOD_GET => {
                let response = agent
                    .get(&request.url)
                    .header(keys::HTTP_AUTHORIZATION_HEADER, &authorization)
                    .header(keys::HTTP_CONTENT_TYPE_HEADER, keys::OTTI_JSON_CONTENT_TYPE)
                    .header(keys::HTTP_ACCEPT_HEADER, keys::OTTI_JSON_CONTENT_TYPE)
                    .call();
                convert_ureq_response(response)
            }
            other => Err(build_templated_text(
                keys::OTTI_UNSUPPORTED_METHOD_MESSAGE,
                &[(keys::METHOD_PLACEHOLDER, other)],
            )),
        }
    }
}

/// Converts one ureq result into a raw HTTP response.
fn convert_ureq_response(
    result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<HttpResponse, String> {
    match result {
        Ok(mut response) => {
            let status = response.status().as_u16();
            let body = response
                .body_mut()
                .read_to_vec()
                .map_err(|error| error.to_string());
            build_http_response(status, body)
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Builds one HTTP response from a status and a body-read result.
///
/// A failed body read on an error status keeps the status with an empty
/// body, like a Python HTTPError whose body cannot be read: the conflict
/// and HTTP-error classification must survive the read failure.
fn build_http_response(status: u16, body: Result<Vec<u8>, String>) -> Result<HttpResponse, String> {
    match body {
        Ok(body) => Ok(HttpResponse { status, body }),
        Err(_) if is_http_error_status(status) => Ok(HttpResponse {
            status,
            body: Vec::new(),
        }),
        Err(error) => Err(error),
    }
}

/// Returns whether one status is an HTTP error status.
fn is_http_error_status(status: u16) -> bool {
    (keys::OTTI_HTTP_ERROR_STATUS_MIN..=keys::OTTI_HTTP_ERROR_STATUS_MAX).contains(&status)
}

/// Calls the Otti change open and close endpoints with a bearer token.
pub struct OttiClient {
    server_url: String,
    token: String,
    timeout_seconds: u64,
    requester: Box<dyn HttpRequester>,
}

impl fmt::Debug for OttiClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OttiClient")
            .field("server_url", &self.server_url)
            .field("token", &keys::REDACTED_TOKEN_TEXT)
            .field("timeout_seconds", &self.timeout_seconds)
            .finish_non_exhaustive()
    }
}

impl OttiClient {
    /// Creates a client using the HTTP requester of the platform.
    pub fn new(server_url: &str, token: &str) -> Result<Self, OttiError> {
        Self::with_requester(
            server_url,
            token,
            keys::OTTI_DEFAULT_TIMEOUT_SECONDS,
            Box::new(UreqHttpRequester),
        )
    }

    /// Creates a client sending requests through a given requester.
    pub fn with_requester(
        server_url: &str,
        token: &str,
        timeout_seconds: u64,
        requester: Box<dyn HttpRequester>,
    ) -> Result<Self, OttiError> {
        if server_url.is_empty() {
            return Err(OttiError::new(keys::OTTI_SERVER_URL_REQUIRED_MESSAGE));
        }
        if token.is_empty() {
            return Err(OttiError::new(keys::OTTI_TOKEN_REQUIRED_MESSAGE));
        }
        Ok(Self {
            server_url: server_url
                .trim_end_matches(keys::PATH_SEPARATOR)
                .to_string(),
            token: token.to_string(),
            timeout_seconds,
            requester,
        })
    }

    /// Opens one Otti change and returns its id.
    pub fn open_change(
        &self,
        intent: &str,
        actor: &str,
        touches: &[String],
    ) -> Result<String, OttiError> {
        let mut payload = Map::new();
        payload.insert(
            keys::INTENT_KEY.to_string(),
            Value::String(intent.to_string()),
        );
        payload.insert(
            keys::ACTOR_KEY.to_string(),
            Value::String(actor.to_string()),
        );
        payload.insert(
            keys::TOUCHES_KEY.to_string(),
            Value::Array(
                touches
                    .iter()
                    .map(|touch| Value::String(touch.clone()))
                    .collect(),
            ),
        );
        let response = self.request_json(
            keys::HTTP_METHOD_POST,
            keys::OTTI_CHANGES_PATH,
            &Value::Object(payload),
        )?;
        if !response.is_object() {
            return Err(OttiError::new(keys::OTTI_OPEN_NOT_OBJECT_MESSAGE));
        }
        let mut change_id = response.get(keys::ID_KEY).filter(|value| !value.is_null());
        if change_id.is_none()
            && let Some(change) = response
                .get(keys::CHANGE_KEY)
                .filter(|value| value.is_object())
        {
            change_id = change.get(keys::ID_KEY).filter(|value| !value.is_null());
        }
        let Some(id_value) = change_id else {
            return Err(OttiError::new(keys::OTTI_OPEN_MISSING_ID_MESSAGE));
        };
        let id_text = convert_value_to_python_str(id_value);
        if strip_python_whitespace(&id_text).is_empty() {
            return Err(OttiError::new(keys::OTTI_OPEN_MISSING_ID_MESSAGE));
        }
        Ok(id_text)
    }

    /// Closes one open Otti change.
    pub fn close_change(&self, change_id: &str) -> Result<Value, OttiError> {
        let quoted_id = quote_path_segment(change_id);
        let path = format!(
            "{}{}{}{}",
            keys::OTTI_CHANGES_PATH,
            keys::PATH_SEPARATOR,
            quoted_id,
            keys::OTTI_CHANGE_CLOSE_SUFFIX
        );
        self.request_json(keys::HTTP_METHOD_POST, &path, &Value::Object(Map::new()))
    }

    /// Sends one JSON request and returns the decoded JSON response.
    fn request_json(&self, method: &str, path: &str, payload: &Value) -> Result<Value, OttiError> {
        let url = format!("{}{}", self.server_url, path);
        let request = HttpRequest {
            method: method.to_string(),
            url,
            token: self.token.clone(),
            body: build_python_json_bytes(payload),
            timeout_seconds: self.timeout_seconds,
        };
        let response = self.requester.send(&request).map_err(|error| {
            OttiError::new(build_templated_text(
                keys::OTTI_UNREACHABLE_MESSAGE,
                &[
                    (keys::SERVER_PLACEHOLDER, self.server_url.as_str()),
                    (keys::ERROR_PLACEHOLDER, &redact_token(&error, &self.token)),
                ],
            ))
        })?;
        if response.status == keys::OTTI_CONFLICT_STATUS {
            let detail = self.build_error_detail(&response.body, Some(response.status));
            return Err(OttiError::new_conflict(build_templated_text(
                keys::OTTI_CONFLICT_MESSAGE,
                &[
                    (keys::METHOD_PLACEHOLDER, method),
                    (keys::PATH_PLACEHOLDER, path),
                    (keys::DETAIL_PLACEHOLDER, detail.as_str()),
                ],
            )));
        }
        if is_http_error_status(response.status) {
            let detail = self.build_error_detail(&response.body, Some(response.status));
            return Err(OttiError::new(build_templated_text(
                keys::OTTI_REQUEST_FAILED_MESSAGE,
                &[
                    (keys::METHOD_PLACEHOLDER, method),
                    (keys::PATH_PLACEHOLDER, path),
                    (keys::CODE_PLACEHOLDER, &response.status.to_string()),
                    (keys::DETAIL_PLACEHOLDER, detail.as_str()),
                ],
            )));
        }
        if response.body.is_empty() {
            return Ok(Value::Object(Map::new()));
        }
        let text = decode_response_text(&response.body)
            .map_err(|message| self.build_invalid_json_error(method, path, &message))?;
        match serde_json::from_str::<Value>(&text) {
            Ok(document) => Ok(document),
            Err(error) => Err(self.build_invalid_json_error(
                method,
                path,
                &find_python_json_error(&text).unwrap_or_else(|| error.to_string()),
            )),
        }
    }

    /// Describes one error body with the token redacted before truncation,
    /// so a token straddling the truncation boundary never leaks a prefix.
    fn build_error_detail(&self, body: &[u8], status: Option<u16>) -> String {
        let detail = redact_token(&describe_response_body(body, status), &self.token);
        truncate_characters(&detail, keys::OTTI_RESPONSE_DETAIL_LIMIT)
    }

    /// Builds the invalid-JSON error for one request.
    fn build_invalid_json_error(&self, method: &str, path: &str, message: &str) -> OttiError {
        OttiError::new(build_templated_text(
            keys::OTTI_INVALID_JSON_MESSAGE,
            &[
                (keys::METHOD_PLACEHOLDER, method),
                (keys::PATH_PLACEHOLDER, path),
                (keys::ERROR_PLACEHOLDER, message),
            ],
        ))
    }
}

/// Removes the bearer token from one error detail, like the Python engine.
fn redact_token(detail: &str, token: &str) -> String {
    if token.is_empty() {
        detail.to_string()
    } else {
        detail.replace(token, keys::REDACTED_TEXT)
    }
}

/// Returns a concise non-secret description of an HTTP response body.
///
/// The caller redacts the token and truncates to the detail limit.
fn describe_response_body(body: &[u8], status: Option<u16>) -> String {
    let text_lossy = String::from_utf8_lossy(body).into_owned();
    let text = strip_python_whitespace(&text_lossy);
    if text.is_empty() {
        return keys::EMPTY_RESPONSE_BODY_MESSAGE.to_string();
    }
    let document = match serde_json::from_str::<Value>(text) {
        Ok(document) => document,
        Err(_) => {
            return match status {
                Some(code) => build_templated_text(
                    keys::HTTP_NON_JSON_RESPONSE_MESSAGE,
                    &[(keys::STATUS_PLACEHOLDER, &code.to_string())],
                ),
                None => keys::NON_JSON_RESPONSE_MESSAGE.to_string(),
            };
        }
    };
    if let Value::Object(map) = &document {
        let mut parts: Vec<String> = Vec::new();
        for key in keys::OTTI_RESPONSE_DETAIL_KEYS {
            if let Some(Value::String(value)) = map.get(key) {
                let stripped = strip_python_whitespace(value);
                if !stripped.is_empty() {
                    parts.push(stripped.to_string());
                }
            }
        }
        if let Some(conflicts) = map
            .get(keys::CONFLICTS_KEY)
            .filter(|value| !value.is_null())
        {
            parts.push(format!(
                "{}{}",
                keys::CONFLICTS_PART_PREFIX,
                build_python_compact_json(conflicts)
            ));
        }
        if !parts.is_empty() {
            return parts.join(keys::COLON_SPACE);
        }
    }
    build_python_compact_json(&document)
}

/// Decodes one successful response body like Python `json.loads` on bytes:
/// a UTF-8 BOM is skipped and invalid UTF-8 yields a Python decode error.
fn decode_response_text(body: &[u8]) -> Result<String, String> {
    let text_bytes = body
        .strip_prefix(keys::UTF8_BOM_BYTES.as_slice())
        .unwrap_or(body);
    validate_utf8_like_python(text_bytes)?;
    Ok(String::from_utf8_lossy(text_bytes).into_owned())
}

/// Validates UTF-8 like the CPython decoder, returning its error wording.
///
/// Sequences encoding UTF-16 surrogates are rejected here although CPython
/// accepts them: Rust strings cannot represent lone surrogates.
fn validate_utf8_like_python(bytes: &[u8]) -> Result<(), String> {
    let mut index = 0;
    while index < bytes.len() {
        let lead = bytes[index];
        if is_ascii_byte(lead) {
            index += 1;
            continue;
        }
        let Some((width, second_range)) = get_utf8_sequence_shape(lead) else {
            return Err(format_utf8_byte_error(
                index,
                lead,
                keys::UTF8_INVALID_START_BYTE_REASON,
            ));
        };
        for offset in 1..width {
            let Some(&next) = bytes.get(index + offset) else {
                break;
            };
            let in_range = if offset == 1 {
                second_range.contains(&next)
            } else {
                keys::UTF8_CONTINUATION_RANGE.contains(&next)
            };
            if !in_range {
                return Err(format_utf8_byte_error(
                    index,
                    lead,
                    keys::UTF8_INVALID_CONTINUATION_BYTE_REASON,
                ));
            }
        }
        if index + width > bytes.len() {
            return Err(format_utf8_range_error(index, bytes.len() - 1));
        }
        index += width;
    }
    Ok(())
}

/// Returns whether one byte is ASCII.
fn is_ascii_byte(byte: u8) -> bool {
    byte < 0x80
}

/// Returns the width and second-byte range of one utf-8 sequence.
fn get_utf8_sequence_shape(lead: u8) -> Option<(usize, std::ops::RangeInclusive<u8>)> {
    if keys::UTF8_TWO_BYTE_LEAD_RANGE.contains(&lead) {
        Some((2, keys::UTF8_CONTINUATION_RANGE.clone()))
    } else if keys::UTF8_THREE_BYTE_LEAD_RANGE.contains(&lead) {
        let second_range = match lead {
            0xE0 => keys::UTF8_E0_SECOND_RANGE.clone(),
            0xED => keys::UTF8_ED_SECOND_RANGE.clone(),
            _ => keys::UTF8_CONTINUATION_RANGE.clone(),
        };
        Some((3, second_range))
    } else if keys::UTF8_FOUR_BYTE_LEAD_RANGE.contains(&lead) {
        let second_range = match lead {
            0xF0 => keys::UTF8_F0_SECOND_RANGE.clone(),
            0xF4 => keys::UTF8_F4_SECOND_RANGE.clone(),
            _ => keys::UTF8_CONTINUATION_RANGE.clone(),
        };
        Some((4, second_range))
    } else {
        None
    }
}

/// Formats one single-byte Python utf-8 decode error.
fn format_utf8_byte_error(position: usize, byte: u8, reason: &str) -> String {
    format!(
        "{}{}{}{}{}{}{}",
        keys::UTF8_DECODE_ERROR_PREFIX,
        keys::UTF8_DECODE_BYTE_PREFIX,
        format_byte_hex(byte),
        keys::UTF8_DECODE_POSITION_SEPARATOR,
        position,
        keys::COLON_SPACE,
        reason
    )
}

/// Formats one truncated-sequence Python utf-8 decode error.
fn format_utf8_range_error(start: usize, end: usize) -> String {
    format!(
        "{}{}{}{}{}{}{}{}{}",
        keys::UTF8_DECODE_ERROR_PREFIX,
        keys::UTF8_DECODE_BYTES_PREFIX,
        start,
        keys::NEGATIVE_SIGN,
        end,
        keys::UTF8_DECODE_POSITION_SEPARATOR,
        start,
        keys::COLON_SPACE,
        keys::UTF8_UNEXPECTED_END_REASON
    )
}

/// Formats one byte as lowercase hex without a leading zero digit.
fn format_byte_hex(byte: u8) -> String {
    let high = get_lowercase_hex_digit(u32::from(byte >> 4));
    let low = get_lowercase_hex_digit(u32::from(byte) & keys::JSON_HEX_NIBBLE_MASK);
    if high == b'0' {
        (low as char).to_string()
    } else {
        format!("{}{}", high as char, low as char)
    }
}

/// Truncates one text to a character limit, like Python string slicing.
fn truncate_characters(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// Renders one JSON value the way Python `str()` would.
fn convert_value_to_python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ => format_python_repr_value(value),
    }
}

/// Renders one JSON value the way Python `repr()` would.
fn format_python_repr_value(value: &Value) -> String {
    match value {
        Value::Null => keys::PYTHON_NONE_VALUE.to_string(),
        Value::Bool(true) => keys::PYTHON_TRUE_VALUE.to_string(),
        Value::Bool(false) => keys::PYTHON_FALSE_VALUE.to_string(),
        Value::Number(number) => format_python_number_repr(number),
        Value::String(text) => build_python_string_repr(text),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(format_python_repr_value)
                .collect::<Vec<String>>()
                .join(keys::COMMA_SEPARATOR)
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, item)| format!(
                    "{}{}{}",
                    build_python_string_repr(key),
                    keys::COLON_SPACE,
                    format_python_repr_value(item)
                ))
                .collect::<Vec<String>>()
                .join(keys::COMMA_SEPARATOR)
        ),
    }
}

/// Renders one JSON number the way Python `repr()` would.
fn format_python_number_repr(number: &serde_json::Number) -> String {
    if let Some(integer) = number.as_i64() {
        integer.to_string()
    } else if let Some(integer) = number.as_u64() {
        integer.to_string()
    } else {
        format_python_float_repr(number.as_f64().unwrap_or(0.0))
    }
}

/// Renders one float the way Python `repr()` would.
///
/// Rust's shortest-round-trip digits are reshaped into Python's style:
/// decimal notation for decimal-point positions in (-4, 16], exponential
/// notation outside, always-signed exponents of at least two digits.
fn format_python_float_repr(value: f64) -> String {
    if value.is_nan() {
        return keys::PYTHON_NAN_VALUE.to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            keys::PYTHON_INF_VALUE.to_string()
        } else {
            format!("{}{}", keys::NEGATIVE_SIGN, keys::PYTHON_INF_VALUE)
        };
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            format!("{}{}", keys::NEGATIVE_SIGN, keys::PYTHON_FLOAT_ZERO_TEXT)
        } else {
            keys::PYTHON_FLOAT_ZERO_TEXT.to_string()
        };
    }
    let (negative, digits, exponent) = parse_shortest_float_digits(value);
    let decpt = exponent + 1;
    let body = if decpt <= keys::PYTHON_FLOAT_FIXED_MIN_DECPT
        || decpt > keys::PYTHON_FLOAT_FIXED_MAX_DECPT
    {
        format_float_exponential(&digits, exponent)
    } else {
        format_float_decimal(&digits, decpt)
    };
    if negative {
        format!("{}{}", keys::NEGATIVE_SIGN, body)
    } else {
        body
    }
}

/// Splits one finite nonzero float into sign, shortest digits and the
/// decimal exponent of the first digit.
fn parse_shortest_float_digits(value: f64) -> (bool, String, i32) {
    let scientific = format!("{:e}", value);
    let (mantissa, exponent_text) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent_text.parse().unwrap_or(0);
    let negative = mantissa.starts_with(keys::NEGATIVE_SIGN);
    let digits: String = mantissa
        .chars()
        .filter(|character| character.is_ascii_digit())
        .collect();
    (negative, digits, exponent)
}

/// Formats shortest digits in Python decimal float style.
fn format_float_decimal(digits: &str, decpt: i32) -> String {
    let length = i32::try_from(digits.len()).unwrap_or(0);
    if decpt <= 0 {
        format!(
            "0.{}{}",
            "0".repeat(usize::try_from(-decpt).unwrap_or(0)),
            digits
        )
    } else if decpt >= length {
        format!(
            "{}{}.0",
            digits,
            "0".repeat(usize::try_from(decpt - length).unwrap_or(0))
        )
    } else {
        let split = usize::try_from(decpt).unwrap_or(0);
        format!("{}.{}", &digits[..split], &digits[split..])
    }
}

/// Formats shortest digits in Python exponential float style.
fn format_float_exponential(digits: &str, exponent: i32) -> String {
    let mut body = String::new();
    let mut digit_chars = digits.chars();
    if let Some(first) = digit_chars.next() {
        body.push(first);
    }
    let rest: String = digit_chars.collect();
    if !rest.is_empty() {
        body.push('.');
        body.push_str(&rest);
    }
    body.push('e');
    body.push(if exponent < 0 { '-' } else { '+' });
    let magnitude = exponent.unsigned_abs().to_string();
    if magnitude.len() == 1 {
        body.push('0');
    }
    body.push_str(&magnitude);
    body
}

/// Renders one float the way Python `json.dumps` would.
fn format_python_json_float(value: f64) -> String {
    if value.is_nan() {
        keys::PYTHON_JSON_NAN_VALUE.to_string()
    } else if value.is_infinite() {
        if value > 0.0 {
            keys::PYTHON_JSON_INFINITY_VALUE.to_string()
        } else {
            format!(
                "{}{}",
                keys::NEGATIVE_SIGN,
                keys::PYTHON_JSON_INFINITY_VALUE
            )
        }
    } else {
        format_python_float_repr(value)
    }
}

/// Serializes one value like Python `json.dumps` with compact separators
/// and `ensure_ascii=False`.
fn build_python_compact_json(value: &Value) -> String {
    let mut output = String::new();
    write_python_compact_json_value(&mut output, value);
    output
}

/// Writes one value in Python compact JSON form.
fn write_python_compact_json_value(output: &mut String, value: &Value) {
    match value {
        Value::Null => output.push_str(keys::TYPE_NULL),
        Value::Bool(true) => output.push_str(keys::JSON_TRUE_VALUE),
        Value::Bool(false) => output.push_str(keys::JSON_FALSE_VALUE),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                output.push_str(&integer.to_string());
            } else if let Some(integer) = number.as_u64() {
                output.push_str(&integer.to_string());
            } else {
                output.push_str(&format_python_json_float(number.as_f64().unwrap_or(0.0)));
            }
        }
        Value::String(text) => write_python_compact_json_string(output, text),
        Value::Array(items) => {
            output.push('[');
            for (position, item) in items.iter().enumerate() {
                if position > 0 {
                    output.push_str(keys::VIA_SEPARATOR);
                }
                write_python_compact_json_value(output, item);
            }
            output.push(']');
        }
        Value::Object(map) => {
            output.push('{');
            for (position, (key, item)) in map.iter().enumerate() {
                if position > 0 {
                    output.push_str(keys::VIA_SEPARATOR);
                }
                write_python_compact_json_string(output, key);
                output.push_str(keys::JSON_COMPACT_COLON_SEPARATOR);
                write_python_compact_json_value(output, item);
            }
            output.push('}');
        }
    }
}

/// Writes one string in Python compact JSON form, keeping non-ASCII literal.
fn write_python_compact_json_string(output: &mut String, text: &str) {
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str(keys::JSON_ESCAPE_DOUBLE_QUOTE),
            '\\' => output.push_str(keys::BYTE_ESCAPE_BACKSLASH),
            '\n' => output.push_str(keys::BYTE_ESCAPE_NEWLINE),
            '\r' => output.push_str(keys::BYTE_ESCAPE_CARRIAGE),
            '\t' => output.push_str(keys::BYTE_ESCAPE_TAB),
            '\u{8}' => output.push_str(keys::JSON_ESCAPE_BACKSPACE),
            '\u{c}' => output.push_str(keys::JSON_ESCAPE_FORM_FEED),
            character if u32::from(character) < 0x20 => {
                push_json_unicode_escape(output, u32::from(character));
            }
            character => output.push(character),
        }
    }
    output.push('"');
}

/// Pushes one `\uXXXX` JSON escape for a codepoint below the BMP.
fn push_json_unicode_escape(output: &mut String, codepoint: u32) {
    output.push_str(keys::BYTE_ESCAPE_UNICODE_PREFIX);
    for shift in keys::JSON_UNICODE_ESCAPE_SHIFTS {
        output.push(
            get_lowercase_hex_digit((codepoint >> shift) & keys::JSON_HEX_NIBBLE_MASK) as char,
        );
    }
}

/// Percent-quotes one path segment like Python `quote(value, safe="")`.
fn quote_path_segment(value: &str) -> String {
    let mut quoted = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                quoted.push(char::from(byte));
            }
            _ => {
                quoted.push_str(keys::PERCENT_SIGN);
                quoted.push(get_uppercase_hex_digit(byte >> 4));
                quoted.push(get_uppercase_hex_digit(byte & 0x0f));
            }
        }
    }
    quoted
}

/// Returns one uppercase hex digit for a nibble value.
fn get_uppercase_hex_digit(nibble: u8) -> char {
    keys::UPPERCASE_HEX_DIGITS
        .chars()
        .nth(usize::from(nibble & 0x0f))
        .expect("nibble is below 16")
}

/// Serializes one value like Python `json.dumps` with default settings.
///
/// Separators are `", "` and `": "`, and non-ASCII text is escaped.
fn build_python_json_bytes(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, PythonJsonFormatter);
    match value.serialize(&mut serializer) {
        Ok(()) => bytes,
        Err(_) => Vec::new(),
    }
}

/// JSON formatter matching Python `json.dumps` default separators.
struct PythonJsonFormatter;

impl serde_json::ser::Formatter for PythonJsonFormatter {
    fn begin_array_value<W>(&mut self, writer: &mut W, first: bool) -> io::Result<()>
    where
        W: ?Sized + io::Write,
    {
        if first {
            Ok(())
        } else {
            writer.write_all(keys::COMMA_SEPARATOR.as_bytes())
        }
    }

    fn begin_object_key<W>(&mut self, writer: &mut W, first: bool) -> io::Result<()>
    where
        W: ?Sized + io::Write,
    {
        if first {
            Ok(())
        } else {
            writer.write_all(keys::COMMA_SEPARATOR.as_bytes())
        }
    }

    fn begin_object_value<W>(&mut self, writer: &mut W) -> io::Result<()>
    where
        W: ?Sized + io::Write,
    {
        writer.write_all(keys::COLON_SPACE.as_bytes())
    }

    fn write_string_fragment<W>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()>
    where
        W: ?Sized + io::Write,
    {
        for character in fragment.chars() {
            match character {
                '"' => writer.write_all(keys::JSON_ESCAPE_DOUBLE_QUOTE.as_bytes())?,
                '\\' => writer.write_all(keys::BYTE_ESCAPE_BACKSLASH.as_bytes())?,
                '\n' => writer.write_all(keys::BYTE_ESCAPE_NEWLINE.as_bytes())?,
                '\r' => writer.write_all(keys::BYTE_ESCAPE_CARRIAGE.as_bytes())?,
                '\t' => writer.write_all(keys::BYTE_ESCAPE_TAB.as_bytes())?,
                '\u{8}' => writer.write_all(keys::JSON_ESCAPE_BACKSPACE.as_bytes())?,
                '\u{c}' => writer.write_all(keys::JSON_ESCAPE_FORM_FEED.as_bytes())?,
                character if u32::from(character) <= keys::JSON_ASCII_LITERAL_MAX => {
                    let mut buffer = [0u8; 4];
                    writer.write_all(character.encode_utf8(&mut buffer).as_bytes())?;
                }
                character => write_unicode_escape(writer, u32::from(character))?,
            }
        }
        Ok(())
    }
}

/// Writes one codepoint as JSON unicode escapes, with surrogate pairs.
fn write_unicode_escape<W>(writer: &mut W, codepoint: u32) -> io::Result<()>
where
    W: ?Sized + io::Write,
{
    if codepoint < keys::JSON_SUPPLEMENTARY_PLANE_START {
        return write_hex_escape(writer, codepoint);
    }
    let offset = codepoint - keys::JSON_SUPPLEMENTARY_PLANE_START;
    let high = keys::JSON_HIGH_SURROGATE_START + (offset >> keys::JSON_SURROGATE_SHIFT);
    let low = keys::JSON_LOW_SURROGATE_START + (offset & keys::JSON_SURROGATE_MASK);
    write_hex_escape(writer, high)?;
    write_hex_escape(writer, low)
}

/// Writes one `\uXXXX` JSON escape for a codepoint or surrogate half.
fn write_hex_escape<W>(writer: &mut W, codepoint: u32) -> io::Result<()>
where
    W: ?Sized + io::Write,
{
    writer.write_all(keys::BYTE_ESCAPE_UNICODE_PREFIX.as_bytes())?;
    for shift in keys::JSON_UNICODE_ESCAPE_SHIFTS {
        writer.write_all(&[get_lowercase_hex_digit(
            (codepoint >> shift) & keys::JSON_HEX_NIBBLE_MASK,
        )])?;
    }
    Ok(())
}

/// Returns one lowercase hex byte for a nibble value.
fn get_lowercase_hex_digit(nibble: u32) -> u8 {
    keys::JSON_LOWERCASE_HEX_DIGITS
        .as_bytes()
        .get(usize::try_from(nibble & keys::JSON_HEX_NIBBLE_MASK).unwrap_or(0))
        .copied()
        .unwrap_or(b'0')
}

/// Finds the Python `json` decode error for one text, when there is one.
///
/// Mirrors the CPython scanner's messages and positions. Returns None when
/// the text scans cleanly (serde may still reject it, e.g. lone surrogates,
/// which Python accepts).
fn find_python_json_error(text: &str) -> Option<String> {
    let characters: Vec<char> = text.chars().collect();
    let mut scanner = PythonJsonScanner { characters };
    match scanner.scan_document() {
        Ok(()) => None,
        Err((message, position)) => Some(scanner.render_error(message, position)),
    }
}

/// A scanner mirroring CPython's json scanner error reporting.
struct PythonJsonScanner {
    characters: Vec<char>,
}

/// One scanner failure: message constant and character position.
type ScanFailure = (&'static str, usize);

impl PythonJsonScanner {
    /// Scans a whole document and rejects trailing data.
    fn scan_document(&mut self) -> Result<(), ScanFailure> {
        let mut position = self.skip_whitespace(0);
        if position >= self.characters.len() {
            return Err((keys::PYTHON_JSON_EXPECTING_VALUE_MESSAGE, position));
        }
        position = self.scan_value(position)?;
        position = self.skip_whitespace(position);
        if position < self.characters.len() {
            return Err((keys::PYTHON_JSON_EXTRA_DATA_MESSAGE, position));
        }
        Ok(())
    }

    /// Renders one failure like CPython's JSONDecodeError text.
    fn render_error(&self, message: &str, position: usize) -> String {
        let mut line = 1;
        let mut last_break: i64 = -1;
        for (index, character) in self.characters.iter().enumerate().take(position) {
            if *character == '\n' {
                line += 1;
                last_break = index as i64;
            }
        }
        let column = position as i64 - last_break;
        build_templated_text(
            keys::PYTHON_JSON_ERROR_TEMPLATE,
            &[
                (keys::JSON_ERROR_MESSAGE_PLACEHOLDER, message),
                (keys::JSON_ERROR_LINE_PLACEHOLDER, &line.to_string()),
                (keys::JSON_ERROR_COLUMN_PLACEHOLDER, &column.to_string()),
                (keys::JSON_ERROR_POSITION_PLACEHOLDER, &position.to_string()),
            ],
        )
    }

    /// Returns the first position at or after `position` that is not JSON
    /// whitespace.
    fn skip_whitespace(&self, mut position: usize) -> usize {
        while position < self.characters.len()
            && matches!(self.characters[position], ' ' | '\t' | '\n' | '\r')
        {
            position += 1;
        }
        position
    }

    /// Returns the character at one position, when present.
    fn character_at(&self, position: usize) -> Option<char> {
        self.characters.get(position).copied()
    }

    /// Scans one value starting at one position.
    fn scan_value(&mut self, position: usize) -> Result<usize, ScanFailure> {
        match self.character_at(position) {
            Some('{') => self.scan_object(position),
            Some('[') => self.scan_array(position),
            Some('"') => self.scan_string(position).map(|(_, end)| end),
            Some('t') => self.scan_literal(position, "true"),
            Some('f') => self.scan_literal(position, "false"),
            Some('n') => self.scan_literal(position, "null"),
            Some('N') => self.scan_literal(position, "NaN"),
            Some('I') => self.scan_literal(position, "Infinity"),
            Some('-') => {
                if self.starts_with(position, "-Infinity") {
                    Ok(position + "-Infinity".len())
                } else {
                    self.scan_number(position)
                }
            }
            Some(character) if character.is_ascii_digit() => self.scan_number(position),
            _ => Err((keys::PYTHON_JSON_EXPECTING_VALUE_MESSAGE, position)),
        }
    }

    /// Returns whether the text at one position starts with a word.
    fn starts_with(&self, position: usize, word: &str) -> bool {
        word.chars()
            .enumerate()
            .all(|(offset, expected)| self.character_at(position + offset) == Some(expected))
    }

    /// Scans one literal word starting at one position.
    fn scan_literal(&mut self, position: usize, word: &str) -> Result<usize, ScanFailure> {
        if self.starts_with(position, word) {
            Ok(position + word.len())
        } else {
            Err((keys::PYTHON_JSON_EXPECTING_VALUE_MESSAGE, position))
        }
    }

    /// Scans one number starting at one position, like the CPython scanner:
    /// a fraction or exponent is consumed only when complete.
    fn scan_number(&mut self, position: usize) -> Result<usize, ScanFailure> {
        let mut cursor = position;
        if self.character_at(cursor) == Some('-') {
            cursor += 1;
        }
        match self.character_at(cursor) {
            Some('0') => cursor += 1,
            Some(character) if ('1'..='9').contains(&character) => {
                cursor += 1;
                cursor = self.scan_digits(cursor);
            }
            _ => return Err((keys::PYTHON_JSON_EXPECTING_VALUE_MESSAGE, position)),
        }
        if self.character_at(cursor) == Some('.')
            && self
                .character_at(cursor + 1)
                .is_some_and(|character| character.is_ascii_digit())
        {
            cursor = self.scan_digits(cursor + 2);
        }
        if matches!(self.character_at(cursor), Some('e' | 'E')) {
            let mut exponent_end = cursor + 1;
            if matches!(self.character_at(exponent_end), Some('+' | '-')) {
                exponent_end += 1;
            }
            if self
                .character_at(exponent_end)
                .is_some_and(|character| character.is_ascii_digit())
            {
                cursor = self.scan_digits(exponent_end);
            }
        }
        Ok(cursor)
    }

    /// Returns the position after the digit run starting at one position.
    fn scan_digits(&self, mut position: usize) -> usize {
        while self
            .character_at(position)
            .is_some_and(|character| character.is_ascii_digit())
        {
            position += 1;
        }
        position
    }

    /// Scans one string starting at one position; returns its content span
    /// end (the position after the closing quote).
    fn scan_string(&mut self, position: usize) -> Result<(usize, usize), ScanFailure> {
        let mut cursor = position + 1;
        loop {
            let Some(character) = self.character_at(cursor) else {
                return Err((keys::PYTHON_JSON_UNTERMINATED_STRING_MESSAGE, position));
            };
            match character {
                '"' => return Ok((position, cursor + 1)),
                '\\' => {
                    let escape_position = cursor;
                    cursor += 1;
                    let Some(escape) = self.character_at(cursor) else {
                        return Err((keys::PYTHON_JSON_UNTERMINATED_STRING_MESSAGE, position));
                    };
                    match escape {
                        '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' => cursor += 1,
                        'u' => {
                            let digits: Vec<Option<char>> = (1..=4)
                                .map(|offset| self.character_at(cursor + offset))
                                .collect();
                            if digits
                                .iter()
                                .any(|digit| digit.is_none_or(|d| !d.is_ascii_hexdigit()))
                            {
                                return Err((
                                    keys::PYTHON_JSON_INVALID_UNICODE_ESCAPE_MESSAGE,
                                    cursor,
                                ));
                            }
                            cursor += 5;
                        }
                        _ => {
                            return Err((
                                keys::PYTHON_JSON_INVALID_ESCAPE_MESSAGE,
                                escape_position,
                            ));
                        }
                    }
                }
                character if u32::from(character) < 0x20 => {
                    return Err((keys::PYTHON_JSON_INVALID_CONTROL_MESSAGE, cursor));
                }
                _ => cursor += 1,
            }
        }
    }

    /// Scans one object starting at one position.
    fn scan_object(&mut self, position: usize) -> Result<usize, ScanFailure> {
        let mut cursor = self.skip_whitespace(position + 1);
        if self.character_at(cursor) == Some('}') {
            return Ok(cursor + 1);
        }
        if self.character_at(cursor) != Some('"') {
            return Err((keys::PYTHON_JSON_EXPECTING_PROPERTY_NAME_MESSAGE, cursor));
        }
        loop {
            let (_, after_key) = self.scan_string(cursor)?;
            cursor = self.skip_whitespace(after_key);
            if self.character_at(cursor) != Some(':') {
                return Err((keys::PYTHON_JSON_EXPECTING_COLON_MESSAGE, cursor));
            }
            cursor = self.skip_whitespace(cursor + 1);
            cursor = self.scan_value(cursor)?;
            cursor = self.skip_whitespace(cursor);
            match self.character_at(cursor) {
                Some(',') => {
                    let comma_position = cursor;
                    cursor = self.skip_whitespace(cursor + 1);
                    if self.character_at(cursor) == Some('}') {
                        return Err((
                            keys::PYTHON_JSON_TRAILING_COMMA_OBJECT_MESSAGE,
                            comma_position,
                        ));
                    }
                    if self.character_at(cursor) != Some('"') {
                        return Err((keys::PYTHON_JSON_EXPECTING_PROPERTY_NAME_MESSAGE, cursor));
                    }
                }
                Some('}') => return Ok(cursor + 1),
                _ => return Err((keys::PYTHON_JSON_EXPECTING_COMMA_MESSAGE, cursor)),
            }
        }
    }

    /// Scans one array starting at one position.
    fn scan_array(&mut self, position: usize) -> Result<usize, ScanFailure> {
        let mut cursor = self.skip_whitespace(position + 1);
        if self.character_at(cursor) == Some(']') {
            return Ok(cursor + 1);
        }
        loop {
            cursor = self.scan_value(cursor)?;
            cursor = self.skip_whitespace(cursor);
            match self.character_at(cursor) {
                Some(',') => {
                    let comma_position = cursor;
                    cursor = self.skip_whitespace(cursor + 1);
                    if self.character_at(cursor) == Some(']') {
                        return Err((
                            keys::PYTHON_JSON_TRAILING_COMMA_ARRAY_MESSAGE,
                            comma_position,
                        ));
                    }
                }
                Some(']') => return Ok(cursor + 1),
                _ => return Err((keys::PYTHON_JSON_EXPECTING_COMMA_MESSAGE, cursor)),
            }
        }
    }
}
