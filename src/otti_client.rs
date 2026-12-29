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
use std::collections::HashMap;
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
    /// Extra headers to send, as `(name, value)` pairs.
    pub headers: Vec<(String, String)>,
}

/// Returns header pairs safe to print, redacting credential values.
pub(crate) fn get_debug_headers<'a>(
    headers: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<(&'a str, &'a str)> {
    headers
        .into_iter()
        .map(|(name, value)| {
            let shown = match name.eq_ignore_ascii_case(keys::HTTP_AUTHORIZATION_HEADER) {
                true => keys::REDACTED_TOKEN_TEXT,
                false => value,
            };
            (name, shown)
        })
        .collect()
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
            .field(
                "headers",
                &get_debug_headers(
                    self.headers
                        .iter()
                        .map(|(name, value)| (name.as_str(), value.as_str())),
                ),
            )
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
    /// Response headers as `(lowercase name, value)` pairs.
    pub headers: Vec<(String, String)>,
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
                let mut builder = agent
                    .post(&request.url)
                    .header(keys::HTTP_AUTHORIZATION_HEADER, &authorization)
                    .header(keys::HTTP_CONTENT_TYPE_HEADER, keys::OTTI_JSON_CONTENT_TYPE)
                    .header(keys::HTTP_ACCEPT_HEADER, keys::OTTI_JSON_CONTENT_TYPE);
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                let response = builder.send(request.body.clone());
                convert_ureq_response(response)
            }
            keys::HTTP_METHOD_GET => {
                let mut builder = agent
                    .get(&request.url)
                    .header(keys::HTTP_AUTHORIZATION_HEADER, &authorization)
                    .header(keys::HTTP_CONTENT_TYPE_HEADER, keys::OTTI_JSON_CONTENT_TYPE)
                    .header(keys::HTTP_ACCEPT_HEADER, keys::OTTI_JSON_CONTENT_TYPE);
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                let response = builder.call();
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
            let headers: Vec<(String, String)> = response
                .headers()
                .iter()
                .map(|(name, value)| {
                    (
                        name.as_str().to_ascii_lowercase(),
                        value.to_str().unwrap_or_default().to_string(),
                    )
                })
                .collect();
            let body = response
                .body_mut()
                .read_to_vec()
                .map_err(|error| error.to_string());
            build_http_response(status, headers, body)
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Builds one HTTP response from a status and a body-read result.
///
/// A failed body read on an error status keeps the status with an empty
/// body, like a Python HTTPError whose body cannot be read: the conflict
/// and HTTP-error classification must survive the read failure.
fn build_http_response(
    status: u16,
    headers: Vec<(String, String)>,
    body: Result<Vec<u8>, String>,
) -> Result<HttpResponse, String> {
    match body {
        Ok(body) => Ok(HttpResponse {
            status,
            body,
            headers,
        }),
        Err(_) if is_http_error_status(status) => Ok(HttpResponse {
            status,
            body: Vec::new(),
            headers,
        }),
        Err(error) => Err(error),
    }
}

/// Returns whether one status is an HTTP error status.
fn is_http_error_status(status: u16) -> bool {
    (keys::HTTP_ERROR_STATUS_MINIMUM..=keys::HTTP_ERROR_STATUS_MAXIMUM).contains(&status)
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
            keys::DEFAULT_TIMEOUT_SECONDS,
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
        let PythonJsonValue::Table(_) = &response else {
            return Err(OttiError::new(keys::OTTI_OPEN_NOT_OBJECT_MESSAGE));
        };
        let mut change_id =
            get_table_member(&response, keys::ID_KEY).filter(|value| !value.is_null());
        if change_id.is_none()
            && let Some(change) =
                get_table_member(&response, keys::CHANGE_KEY).filter(|value| value.is_table())
        {
            change_id = get_table_member(change, keys::ID_KEY).filter(|value| !value.is_null());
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
        let document =
            self.request_json(keys::HTTP_METHOD_POST, &path, &Value::Object(Map::new()))?;
        Ok(convert_to_serde_value(&document))
    }

    /// Sends one JSON request and returns the decoded JSON document.
    fn request_json(
        &self,
        method: &str,
        path: &str,
        payload: &Value,
    ) -> Result<PythonJsonValue, OttiError> {
        let url = format!("{}{}", self.server_url, path);
        let request = HttpRequest {
            method: method.to_string(),
            url,
            token: self.token.clone(),
            body: build_python_json_bytes(payload),
            timeout_seconds: self.timeout_seconds,
            headers: Vec::new(),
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
            return Ok(PythonJsonValue::Table(Vec::new()));
        }
        let text = decode_response_text(&response.body)
            .map_err(|message| self.build_invalid_json_error(method, path, &message))?;
        parse_python_json_document(&text)
            .map_err(|message| self.build_invalid_json_error(method, path, &message))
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
pub(crate) fn redact_token(detail: &str, token: &str) -> String {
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
    let document = match parse_python_json_document(text) {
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
    if let PythonJsonValue::Table(entries) = &document {
        let mut parts: Vec<String> = Vec::new();
        for key in keys::OTTI_RESPONSE_DETAIL_KEYS {
            if let Some(PythonJsonValue::Text(value)) = lookup_table_entry(entries, key) {
                let stripped = strip_python_whitespace(value);
                if !stripped.is_empty() {
                    parts.push(stripped.to_string());
                }
            }
        }
        if let Some(conflicts) =
            lookup_table_entry(entries, keys::CONFLICTS_KEY).filter(|value| !value.is_null())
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

/// Decodes one successful response body like Python `json.loads` on text
/// decoded as UTF-8: invalid UTF-8 yields the CPython codec error wording.
fn decode_response_text(body: &[u8]) -> Result<String, String> {
    validate_utf8_like_python(body)?;
    Ok(String::from_utf8(body.to_vec()).unwrap_or_default())
}

/// Validates UTF-8 like the CPython decoder, returning its error wording
/// including byte spans: a valid prefix of a broken sequence is reported
/// as a range, a single bad byte on its own.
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
            return Err(format_utf8_decode_error(
                index,
                index + 1,
                lead,
                keys::UTF8_INVALID_START_BYTE_REASON,
            ));
        };
        for offset in 1..width {
            let Some(&next) = bytes.get(index + offset) else {
                return Err(format_utf8_decode_error(
                    index,
                    bytes.len(),
                    lead,
                    keys::UTF8_UNEXPECTED_END_REASON,
                ));
            };
            let in_range = if offset == 1 {
                second_range.contains(&next)
            } else {
                keys::UTF8_CONTINUATION_RANGE.contains(&next)
            };
            if !in_range {
                return Err(format_utf8_decode_error(
                    index,
                    index + offset,
                    lead,
                    keys::UTF8_INVALID_CONTINUATION_BYTE_REASON,
                ));
            }
        }
        index += width;
    }
    Ok(())
}

/// Returns whether one byte is ASCII.
fn is_ascii_byte(byte: u8) -> bool {
    byte < keys::UTF8_ASCII_BOUNDARY
}

/// Returns the width and second-byte range of one utf-8 sequence.
fn get_utf8_sequence_shape(lead: u8) -> Option<(usize, std::ops::RangeInclusive<u8>)> {
    match lead {
        0xC2..=0xDF => Some((2, keys::UTF8_CONTINUATION_RANGE.clone())),
        0xE0 => Some((3, keys::UTF8_E0_SECOND_RANGE.clone())),
        0xE1..=0xEC => Some((3, keys::UTF8_CONTINUATION_RANGE.clone())),
        0xED => Some((3, keys::UTF8_ED_SECOND_RANGE.clone())),
        0xEE..=0xEF => Some((3, keys::UTF8_CONTINUATION_RANGE.clone())),
        0xF0 => Some((4, keys::UTF8_F0_SECOND_RANGE.clone())),
        0xF1..=0xF3 => Some((4, keys::UTF8_CONTINUATION_RANGE.clone())),
        0xF4 => Some((4, keys::UTF8_F4_SECOND_RANGE.clone())),
        _ => None,
    }
}

/// Formats one Python utf-8 decode error over a byte span.
fn format_utf8_decode_error(
    start: usize,
    end_exclusive: usize,
    first_byte: u8,
    reason: &str,
) -> String {
    let mut message = String::new();
    message.push_str(keys::UTF8_DECODE_ERROR_PREFIX);
    if end_exclusive - start == 1 {
        message.push_str(keys::UTF8_DECODE_BYTE_PREFIX);
        message.push_str(&format_byte_hex(first_byte));
        message.push_str(keys::UTF8_DECODE_POSITION_SEPARATOR);
        message.push_str(&start.to_string());
    } else {
        message.push_str(keys::UTF8_DECODE_BYTES_PREFIX);
        message.push_str(&start.to_string());
        message.push_str(keys::NEGATIVE_SIGN);
        message.push_str(&(end_exclusive - 1).to_string());
    }
    message.push_str(keys::COLON_SPACE);
    message.push_str(reason);
    message
}

/// Formats one byte as lowercase hex without a leading zero digit.
fn format_byte_hex(byte: u8) -> String {
    let high = get_lowercase_hex_digit(u32::from(byte >> 4));
    let low = get_lowercase_hex_digit(u32::from(byte) & keys::JSON_HEX_NIBBLE_MASK);
    let mut text = String::new();
    if high != b'0' {
        text.push(high as char);
    }
    text.push(low as char);
    text
}

/// Truncates one text to a character limit, like Python string slicing.
fn truncate_characters(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// One JSON document value with Python semantics: arbitrary-precision
/// integers (kept as decimal text) and non-finite floats are preserved,
/// unlike serde_json's `Value`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PythonJsonValue {
    /// JSON null.
    Null,
    /// JSON boolean.
    Bool(bool),
    /// JSON integer as normalized decimal text.
    Integer(String),
    /// JSON float (including NaN and infinities, like Python).
    Float(f64),
    /// JSON string.
    Text(String),
    /// JSON array.
    List(Vec<PythonJsonValue>),
    /// JSON object with document order and Python dict semantics.
    Table(Vec<(String, PythonJsonValue)>),
}

impl PythonJsonValue {
    /// Returns whether the value is JSON null.
    pub(crate) fn is_null(&self) -> bool {
        matches!(self, PythonJsonValue::Null)
    }

    /// Returns whether the value is a JSON object.
    fn is_table(&self) -> bool {
        matches!(self, PythonJsonValue::Table(_))
    }
}

/// Returns one member of a table value by key.
pub(crate) fn get_table_member<'a>(
    value: &'a PythonJsonValue,
    key: &str,
) -> Option<&'a PythonJsonValue> {
    match value {
        PythonJsonValue::Table(entries) => lookup_table_entry(entries, key),
        _ => None,
    }
}

/// Returns one entry value from a table's entries by key.
fn lookup_table_entry<'a>(
    entries: &'a [(String, PythonJsonValue)],
    key: &str,
) -> Option<&'a PythonJsonValue> {
    entries
        .iter()
        .find(|(entry_key, _value)| entry_key == key)
        .map(|(_entry_key, value)| value)
}

/// Inserts one member with Python dict semantics: a repeated key keeps its
/// first position and takes the latest value. The position index keeps
/// insertion linear even for large objects with distinct keys.
fn insert_table_member(
    entries: &mut Vec<(String, PythonJsonValue)>,
    positions: &mut HashMap<String, usize>,
    key: String,
    value: PythonJsonValue,
) {
    match positions.get(&key) {
        Some(&position) => entries[position].1 = value,
        None => {
            positions.insert(key.clone(), entries.len());
            entries.push((key, value));
        }
    }
}

/// Converts one integer token to a serde number, degrading beyond u64
/// range to the nearest float (or null when unrepresentable).
fn convert_integer_to_serde_value(text: &str) -> Value {
    match text.parse::<i64>() {
        Ok(integer) => Value::Number(integer.into()),
        Err(_) => match text.parse::<u64>() {
            Ok(integer) => Value::Number(integer.into()),
            Err(_) => match text.parse::<f64>() {
                Ok(number) => {
                    serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
                }
                Err(_) => Value::Null,
            },
        },
    }
}

/// Converts one parsed document to serde's Value for the public API.
///
/// Integers beyond u64 and non-finite floats cannot be represented in
/// serde_json numbers; they degrade to float or null respectively.
fn convert_to_serde_value(value: &PythonJsonValue) -> Value {
    match value {
        PythonJsonValue::Null => Value::Null,
        PythonJsonValue::Bool(flag) => Value::Bool(*flag),
        PythonJsonValue::Integer(text) => convert_integer_to_serde_value(text),
        PythonJsonValue::Float(number) => {
            serde_json::Number::from_f64(*number).map_or(Value::Null, Value::Number)
        }
        PythonJsonValue::Text(text) => Value::String(text.clone()),
        PythonJsonValue::List(items) => {
            Value::Array(items.iter().map(convert_to_serde_value).collect())
        }
        PythonJsonValue::Table(entries) => {
            let mut map = Map::new();
            for (key, item) in entries {
                map.insert(key.clone(), convert_to_serde_value(item));
            }
            Value::Object(map)
        }
    }
}

/// Renders one JSON value the way Python `str()` would.
pub(crate) fn convert_value_to_python_str(value: &PythonJsonValue) -> String {
    match value {
        PythonJsonValue::Text(text) => text.clone(),
        _ => format_python_repr_value(value),
    }
}

/// Renders one JSON value the way Python `repr()` would.
fn format_python_repr_value(value: &PythonJsonValue) -> String {
    match value {
        PythonJsonValue::Null => keys::PYTHON_NONE_VALUE.to_string(),
        PythonJsonValue::Bool(true) => keys::PYTHON_TRUE_VALUE.to_string(),
        PythonJsonValue::Bool(false) => keys::PYTHON_FALSE_VALUE.to_string(),
        PythonJsonValue::Integer(text) => text.clone(),
        PythonJsonValue::Float(number) => format_python_float_repr(*number),
        PythonJsonValue::Text(text) => build_python_string_repr(text),
        PythonJsonValue::List(items) => {
            let mut rendered = String::new();
            rendered.push_str(keys::OPEN_BRACKET);
            for (position, item) in items.iter().enumerate() {
                if position > 0 {
                    rendered.push_str(keys::COMMA_SEPARATOR);
                }
                rendered.push_str(&format_python_repr_value(item));
            }
            rendered.push_str(keys::CLOSE_BRACKET);
            rendered
        }
        PythonJsonValue::Table(entries) => {
            let mut rendered = String::new();
            rendered.push_str(keys::OPEN_BRACE);
            for (position, (key, item)) in entries.iter().enumerate() {
                if position > 0 {
                    rendered.push_str(keys::COMMA_SEPARATOR);
                }
                rendered.push_str(&build_python_string_repr(key));
                rendered.push_str(keys::COLON_SPACE);
                rendered.push_str(&format_python_repr_value(item));
            }
            rendered.push_str(keys::CLOSE_BRACE);
            rendered
        }
    }
}

/// Renders one infinity the way Python `repr()` would.
fn format_infinity_text(negative: bool) -> String {
    if negative {
        let mut text = String::new();
        text.push_str(keys::NEGATIVE_SIGN);
        text.push_str(keys::PYTHON_INF_VALUE);
        text
    } else {
        keys::PYTHON_INF_VALUE.to_string()
    }
}

/// Renders one float the way Python `repr()` would.
///
/// Digits come from exact decimal arithmetic with round-half-to-even
/// shortening (like CPython's David Gay shortest mode); notation follows
/// Python's thresholds: decimal for decimal-point positions in (-4, 16],
/// exponential outside.
fn format_python_float_repr(value: f64) -> String {
    if value.is_nan() {
        return keys::PYTHON_NAN_VALUE.to_string();
    }
    if value.is_infinite() {
        return format_infinity_text(value.is_sign_negative());
    }
    if value == 0.0 {
        let mut text = String::new();
        if value.is_sign_negative() {
            text.push_str(keys::NEGATIVE_SIGN);
        }
        text.push_str(keys::PYTHON_FLOAT_ZERO_TEXT);
        return text;
    }
    let (digits, decpt) = get_shortest_float_digits(value.abs());
    let body = if decpt <= keys::PYTHON_FLOAT_FIXED_MIN_DECPT
        || decpt > keys::PYTHON_FLOAT_FIXED_MAX_DECPT
    {
        format_float_exponential(&digits, decpt - 1)
    } else {
        format_float_decimal(&digits, decpt)
    };
    if value.is_sign_negative() {
        let mut text = String::new();
        text.push_str(keys::NEGATIVE_SIGN);
        text.push_str(&body);
        text
    } else {
        body
    }
}

/// Returns the shortest decimal digits and decimal-point position of a
/// positive finite nonzero float, chosen like CPython's repr: fewest
/// digits that parse back to the same value. At each precision both
/// neighboring candidates are considered, because rounding intervals are
/// asymmetric at powers of two; when both round-trip, the closer one wins
/// (ties to an even last digit).
fn get_shortest_float_digits(value: f64) -> (String, i32) {
    let (exact_digits, decpt) = get_exact_decimal_digits(value);
    for length in 1..=keys::PYTHON_FLOAT_SHORTEST_MAX_DIGITS {
        if let Some(chosen) = choose_shortest_candidate(&exact_digits, decpt, length, value) {
            return chosen;
        }
        if length >= exact_digits.len() {
            break;
        }
    }
    // Unreachable: 17 significant digits always round-trip an f64.
    (trim_decimal_digits(&exact_digits), decpt)
}

/// Chooses the shortest round-tripping neighbor candidate at one length.
fn choose_shortest_candidate(
    exact_digits: &[u8],
    decpt: i32,
    length: usize,
    value: f64,
) -> Option<(String, i32)> {
    let (floor, ceil) = get_neighbor_candidates(exact_digits, decpt, length);
    let floor_roundtrips = candidate_roundtrips(&floor.0, floor.1, value);
    let ceil_roundtrips = candidate_roundtrips(&ceil.0, ceil.1, value);
    match (floor_roundtrips, ceil_roundtrips) {
        (false, false) => None,
        (true, false) => Some(floor),
        (false, true) => Some(ceil),
        (true, true) => Some(choose_closer_candidate(exact_digits, length, floor, ceil)),
    }
}

/// Returns the truncation and incremented candidates at one length.
fn get_neighbor_candidates(
    exact_digits: &[u8],
    decpt: i32,
    length: usize,
) -> ((String, i32), (String, i32)) {
    if length >= exact_digits.len() {
        let candidate = (trim_decimal_digits(exact_digits), decpt);
        return (candidate.clone(), candidate);
    }
    let truncated = &exact_digits[..length];
    let floor = (trim_decimal_digits(truncated), decpt);
    let ceil = increment_decimal_digits(truncated, decpt);
    (floor, ceil)
}

/// Increments truncated decimal digits by one unit in the last place.
fn increment_decimal_digits(truncated: &[u8], decpt: i32) -> (String, i32) {
    let mut digits: Vec<u8> = truncated.to_vec();
    let mut result_decpt = decpt;
    let mut position = digits.len();
    loop {
        if position == 0 {
            digits = vec![1];
            result_decpt += 1;
            break;
        }
        position -= 1;
        if digits[position] == keys::DECIMAL_MAX_DIGIT {
            digits[position] = 0;
            if position == 0 {
                digits = vec![1];
                result_decpt += 1;
                break;
            }
        } else {
            digits[position] += 1;
            break;
        }
    }
    (trim_decimal_digits(&digits), result_decpt)
}

/// Picks the candidate closer to the exact digits; an exact half rounds
/// to the candidate whose last digit is even.
fn choose_closer_candidate(
    exact_digits: &[u8],
    length: usize,
    floor: (String, i32),
    ceil: (String, i32),
) -> (String, i32) {
    let dropped = &exact_digits[length..];
    match get_rounding_preference(dropped) {
        RoundingPreference::Ceil => ceil,
        RoundingPreference::Floor => floor,
        RoundingPreference::Tie => {
            if last_digit_is_even(&floor.0) {
                floor
            } else {
                ceil
            }
        }
    }
}

/// Which neighbor is closer for one dropped remainder.
enum RoundingPreference {
    /// The truncated candidate is closer.
    Floor,
    /// The incremented candidate is closer.
    Ceil,
    /// Exactly half way between the candidates.
    Tie,
}

/// Compares one dropped remainder against half of the last kept place.
fn get_rounding_preference(dropped: &[u8]) -> RoundingPreference {
    match dropped.first().copied() {
        Some(0..=4) => RoundingPreference::Floor,
        Some(6..=9) => RoundingPreference::Ceil,
        Some(_) => {
            if dropped[1..].iter().any(|digit| *digit != 0) {
                RoundingPreference::Ceil
            } else {
                RoundingPreference::Tie
            }
        }
        None => RoundingPreference::Floor,
    }
}

/// Returns whether the last digit of one digit text is even.
fn last_digit_is_even(digits: &str) -> bool {
    digits
        .chars()
        .last()
        .and_then(|character| character.to_digit(keys::DECIMAL_BASE))
        .is_none_or(|digit| digit % 2 == 0)
}

/// Returns the exact decimal digits and decimal-point position of a
/// positive finite nonzero float.
///
/// The value is mantissa * 2^exp2; the exact digits are computed with
/// small decimal multiplications (by 2 or by 5).
fn get_exact_decimal_digits(value: f64) -> (Vec<u8>, i32) {
    let bits = value.to_bits();
    let exponent_field = i32::try_from(
        (bits >> keys::PYTHON_FLOAT_FRACTION_BITS) & keys::PYTHON_FLOAT_EXPONENT_FIELD_MASK,
    )
    .unwrap_or(0);
    let fraction = bits & ((1u64 << keys::PYTHON_FLOAT_FRACTION_BITS) - 1);
    let (mantissa, exp2) = if exponent_field == 0 {
        (fraction, keys::PYTHON_FLOAT_SUBNORMAL_EXPONENT)
    } else {
        (
            fraction | (1u64 << keys::PYTHON_FLOAT_FRACTION_BITS),
            exponent_field + keys::PYTHON_FLOAT_NORMAL_EXPONENT_ADJUSTMENT,
        )
    };
    let mut digits: Vec<u8> = mantissa
        .to_string()
        .bytes()
        .map(|byte| byte - b'0')
        .collect();
    if exp2 >= 0 {
        for _ in 0..exp2 {
            multiply_decimal_digits(&mut digits, keys::EXACT_DECIMAL_POSITIVE_EXPONENT_FACTOR);
        }
        let decpt = i32::try_from(digits.len()).unwrap_or(0);
        (digits, decpt)
    } else {
        for _ in 0..-exp2 {
            multiply_decimal_digits(&mut digits, keys::EXACT_DECIMAL_NEGATIVE_EXPONENT_FACTOR);
        }
        let length = i32::try_from(digits.len()).unwrap_or(0);
        (digits, length + exp2)
    }
}

/// Multiplies decimal digit values (most significant first) by a small
/// single-digit factor in place.
fn multiply_decimal_digits(digits: &mut Vec<u8>, factor: u8) {
    let base = u16::try_from(keys::DECIMAL_BASE).unwrap_or(10);
    let mut carry: u16 = 0;
    for digit in digits.iter_mut().rev() {
        let product = u16::from(*digit) * u16::from(factor) + carry;
        *digit = (product % base) as u8;
        carry = product / base;
    }
    while carry > 0 {
        digits.insert(0, (carry % base) as u8);
        carry /= base;
    }
}

/// Trims trailing zero digits (keeping one) and returns the digit text.
fn trim_decimal_digits(digits: &[u8]) -> String {
    let mut end = digits.len();
    while end > 1 && digits[end - 1] == 0 {
        end -= 1;
    }
    digits[..end]
        .iter()
        .map(|digit| (b'0' + digit) as char)
        .collect()
}

/// Returns whether candidate digits at a decimal-point position parse
/// back to the original float value.
fn candidate_roundtrips(digits: &str, decpt: i32, value: f64) -> bool {
    let mut candidate = String::new();
    candidate.push_str(digits);
    candidate.push_str(keys::PYTHON_FLOAT_EXPONENT_TEXT);
    let exponent = decpt - i32::try_from(digits.len()).unwrap_or(0);
    candidate.push_str(&exponent.to_string());
    candidate.parse::<f64>().is_ok_and(|parsed| parsed == value)
}

/// Formats shortest digits in Python decimal float style.
fn format_float_decimal(digits: &str, decpt: i32) -> String {
    let length = i32::try_from(digits.len()).unwrap_or(0);
    let mut text = String::new();
    if decpt <= 0 {
        text.push_str(keys::JSON_ZERO_TEXT);
        text.push_str(keys::PYTHON_FLOAT_DECIMAL_POINT_TEXT);
        for _ in 0..-decpt {
            text.push_str(keys::JSON_ZERO_TEXT);
        }
        text.push_str(digits);
        return text;
    }
    if decpt >= length {
        text.push_str(digits);
        for _ in 0..(decpt - length) {
            text.push_str(keys::JSON_ZERO_TEXT);
        }
        text.push_str(keys::PYTHON_FLOAT_DECIMAL_POINT_TEXT);
        text.push_str(keys::JSON_ZERO_TEXT);
        return text;
    }
    let split = usize::try_from(decpt).unwrap_or(0);
    text.push_str(&digits[..split]);
    text.push_str(keys::PYTHON_FLOAT_DECIMAL_POINT_TEXT);
    text.push_str(&digits[split..]);
    text
}

/// Formats shortest digits in Python exponential float style.
fn format_float_exponential(digits: &str, exponent: i32) -> String {
    let mut text = String::new();
    let mut digit_chars = digits.chars();
    if let Some(first) = digit_chars.next() {
        text.push(first);
    }
    let rest: String = digit_chars.collect();
    if !rest.is_empty() {
        text.push_str(keys::PYTHON_FLOAT_DECIMAL_POINT_TEXT);
        text.push_str(&rest);
    }
    text.push_str(keys::PYTHON_FLOAT_EXPONENT_TEXT);
    if exponent < 0 {
        text.push_str(keys::NEGATIVE_SIGN);
    } else {
        text.push_str(keys::POSITIVE_SIGN);
    }
    let magnitude = exponent.unsigned_abs().to_string();
    if magnitude.len() == 1 {
        text.push_str(keys::JSON_ZERO_TEXT);
    }
    text.push_str(&magnitude);
    text
}

/// Renders one float the way Python `json.dumps` would.
fn format_python_json_float(value: f64) -> String {
    if value.is_nan() {
        return keys::PYTHON_JSON_NAN_VALUE.to_string();
    }
    if value.is_infinite() {
        let mut text = String::new();
        if value.is_sign_negative() {
            text.push_str(keys::NEGATIVE_SIGN);
        }
        text.push_str(keys::PYTHON_JSON_INFINITY_VALUE);
        return text;
    }
    format_python_float_repr(value)
}

/// Serializes one value like Python `json.dumps` with compact separators
/// and `ensure_ascii=False`.
fn build_python_compact_json(value: &PythonJsonValue) -> String {
    let mut output = String::new();
    write_python_compact_json_value(&mut output, value);
    output
}

/// Writes one value in Python compact JSON form.
fn write_python_compact_json_value(output: &mut String, value: &PythonJsonValue) {
    match value {
        PythonJsonValue::Null => output.push_str(keys::TYPE_NULL),
        PythonJsonValue::Bool(true) => output.push_str(keys::JSON_TRUE_VALUE),
        PythonJsonValue::Bool(false) => output.push_str(keys::JSON_FALSE_VALUE),
        PythonJsonValue::Integer(text) => output.push_str(text),
        PythonJsonValue::Float(number) => {
            output.push_str(&format_python_json_float(*number));
        }
        PythonJsonValue::Text(text) => write_python_compact_json_string(output, text),
        PythonJsonValue::List(items) => {
            output.push_str(keys::OPEN_BRACKET);
            for (position, item) in items.iter().enumerate() {
                if position > 0 {
                    output.push_str(keys::VIA_SEPARATOR);
                }
                write_python_compact_json_value(output, item);
            }
            output.push_str(keys::CLOSE_BRACKET);
        }
        PythonJsonValue::Table(entries) => {
            output.push_str(keys::OPEN_BRACE);
            for (position, (key, item)) in entries.iter().enumerate() {
                if position > 0 {
                    output.push_str(keys::VIA_SEPARATOR);
                }
                write_python_compact_json_string(output, key);
                output.push_str(keys::JSON_COMPACT_COLON_SEPARATOR);
                write_python_compact_json_value(output, item);
            }
            output.push_str(keys::CLOSE_BRACE);
        }
    }
}

/// Writes one string in Python compact JSON form, keeping non-ASCII literal.
fn write_python_compact_json_string(output: &mut String, text: &str) {
    output.push_str(keys::DOUBLE_QUOTE);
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
    output.push_str(keys::DOUBLE_QUOTE);
}

/// Pushes one `\uXXXX` JSON escape for a codepoint below the BMP.
fn push_json_unicode_escape(output: &mut String, codepoint: u32) {
    output.push_str(keys::BYTE_ESCAPE_UNICODE_PREFIX);
    for shift in keys::JSON_UNICODE_ESCAPE_SHIFTS {
        let digit = get_lowercase_hex_digit((codepoint >> shift) & keys::JSON_HEX_NIBBLE_MASK);
        output.push(digit as char);
    }
}

/// Percent-quotes one path segment like Python `quote(value, safe="")`.
pub(crate) fn quote_path_segment(value: &str) -> String {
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

/// Parses one JSON document with Python `json.loads` semantics: NaN and
/// Infinity literals are accepted, integers keep full precision, object
/// keys keep document order with last-value-wins, and nesting is bounded
/// (see `PYTHON_JSON_MAX_DEPTH`) so hostile input cannot exhaust the
/// stack. Error messages mirror CPython's scanner.
///
/// Lone UTF-16 surrogates in \u escapes are rejected although CPython
/// accepts them: Rust strings cannot represent them.
pub(crate) fn parse_python_json_document(text: &str) -> Result<PythonJsonValue, String> {
    let characters: Vec<char> = text.chars().collect();
    let mut parser = PythonJsonParser { characters };
    match parser.parse_document() {
        Ok(document) => Ok(document),
        Err((message, position)) => Err(parser.render_error(message, position)),
    }
}

/// One scanner failure: message constant and character position.
type ScanFailure = (&'static str, usize);

/// A JSON parser mirroring CPython's json scanner, building values.
struct PythonJsonParser {
    characters: Vec<char>,
}

impl PythonJsonParser {
    /// Parses a whole document and rejects trailing data.
    fn parse_document(&mut self) -> Result<PythonJsonValue, ScanFailure> {
        if self.character_at(0) == Some('\u{feff}') {
            return Err((keys::PYTHON_JSON_UNEXPECTED_BOM_MESSAGE, 0));
        }
        let mut position = self.skip_whitespace(0);
        if position >= self.characters.len() {
            return Err((keys::PYTHON_JSON_EXPECTING_VALUE_MESSAGE, position));
        }
        let (document, end) = self.parse_value(position, 0)?;
        position = self.skip_whitespace(end);
        if position < self.characters.len() {
            return Err((keys::PYTHON_JSON_EXTRA_DATA_MESSAGE, position));
        }
        Ok(document)
    }

    /// Renders one failure like CPython's JSONDecodeError text.
    fn render_error(&self, message: &str, position: usize) -> String {
        if message == keys::PYTHON_JSON_INT_LIMIT_MESSAGE {
            return build_templated_text(
                keys::PYTHON_JSON_INT_LIMIT_MESSAGE,
                &[
                    (
                        keys::JSON_ERROR_LIMIT_PLACEHOLDER,
                        &keys::PYTHON_INT_MAX_DIGITS.to_string(),
                    ),
                    (keys::JSON_ERROR_DIGITS_PLACEHOLDER, &position.to_string()),
                ],
            );
        }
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

    /// Parses one value starting at one position.
    fn parse_value(
        &mut self,
        position: usize,
        depth: usize,
    ) -> Result<(PythonJsonValue, usize), ScanFailure> {
        if depth > keys::PYTHON_JSON_MAX_DEPTH {
            return Err((keys::PYTHON_JSON_DEPTH_EXCEEDED_MESSAGE, position));
        }
        match self.character_at(position) {
            Some('{') => self.parse_object(position, depth),
            Some('[') => self.parse_array(position, depth),
            Some('"') => {
                let (text, end) = self.parse_string(position)?;
                Ok((PythonJsonValue::Text(text), end))
            }
            Some('t') => self
                .parse_literal(position, keys::JSON_TRUE_VALUE)
                .map(|end| (PythonJsonValue::Bool(true), end)),
            Some('f') => self
                .parse_literal(position, keys::JSON_FALSE_VALUE)
                .map(|end| (PythonJsonValue::Bool(false), end)),
            Some('n') => self
                .parse_literal(position, keys::TYPE_NULL)
                .map(|end| (PythonJsonValue::Null, end)),
            Some('N') => self
                .parse_literal(position, keys::PYTHON_JSON_NAN_VALUE)
                .map(|end| (PythonJsonValue::Float(f64::NAN), end)),
            Some('I') => self
                .parse_literal(position, keys::PYTHON_JSON_INFINITY_VALUE)
                .map(|end| (PythonJsonValue::Float(f64::INFINITY), end)),
            Some('-') => {
                if self.starts_with(position, keys::PYTHON_JSON_NEGATIVE_INFINITY_VALUE) {
                    Ok((
                        PythonJsonValue::Float(f64::NEG_INFINITY),
                        position + keys::PYTHON_JSON_NEGATIVE_INFINITY_VALUE.len(),
                    ))
                } else {
                    self.parse_number(position)
                }
            }
            Some(character) if character.is_ascii_digit() => self.parse_number(position),
            _ => Err((keys::PYTHON_JSON_EXPECTING_VALUE_MESSAGE, position)),
        }
    }

    /// Returns whether the text at one position starts with a word.
    fn starts_with(&self, position: usize, word: &str) -> bool {
        word.chars()
            .enumerate()
            .all(|(offset, expected)| self.character_at(position + offset) == Some(expected))
    }

    /// Parses one literal word starting at one position.
    fn parse_literal(&mut self, position: usize, word: &str) -> Result<usize, ScanFailure> {
        if self.starts_with(position, word) {
            Ok(position + word.len())
        } else {
            Err((keys::PYTHON_JSON_EXPECTING_VALUE_MESSAGE, position))
        }
    }

    /// Parses one number starting at one position, like the CPython
    /// scanner: a fraction or exponent is consumed only when complete.
    fn parse_number(&mut self, position: usize) -> Result<(PythonJsonValue, usize), ScanFailure> {
        let end = self.scan_number_end(position)?;
        let token: String = self.characters[position..end].iter().collect();
        if token_is_float(&token) {
            let number = token.parse::<f64>().unwrap_or(0.0);
            return Ok((PythonJsonValue::Float(number), end));
        }
        let digit_count = count_integer_digits(&token);
        if digit_count > keys::PYTHON_INT_MAX_DIGITS {
            return Err((keys::PYTHON_JSON_INT_LIMIT_MESSAGE, digit_count));
        }
        Ok((
            PythonJsonValue::Integer(normalize_integer_token(&token)),
            end,
        ))
    }

    /// Returns the end position of the number starting at one position.
    fn scan_number_end(&mut self, position: usize) -> Result<usize, ScanFailure> {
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

    /// Parses one string starting at one position; returns its content
    /// and the position after the closing quote.
    fn parse_string(&mut self, position: usize) -> Result<(String, usize), ScanFailure> {
        let mut cursor = position + 1;
        let mut text = String::new();
        loop {
            let Some(character) = self.character_at(cursor) else {
                return Err((keys::PYTHON_JSON_UNTERMINATED_STRING_MESSAGE, position));
            };
            match character {
                '"' => return Ok((text, cursor + 1)),
                '\\' => {
                    let escape_position = cursor;
                    cursor += 1;
                    let Some(escape) = self.character_at(cursor) else {
                        return Err((keys::PYTHON_JSON_UNTERMINATED_STRING_MESSAGE, position));
                    };
                    match escape {
                        '"' => text.push('"'),
                        '\\' => text.push('\\'),
                        '/' => text.push('/'),
                        'b' => text.push('\u{8}'),
                        'f' => text.push('\u{c}'),
                        'n' => text.push('\n'),
                        'r' => text.push('\r'),
                        't' => text.push('\t'),
                        'u' => {
                            let (decoded, next) = self.parse_unicode_escape(cursor)?;
                            text.push_str(&decoded);
                            cursor = next;
                            continue;
                        }
                        _ => {
                            return Err((
                                keys::PYTHON_JSON_INVALID_ESCAPE_MESSAGE,
                                escape_position,
                            ));
                        }
                    }
                    cursor += 1;
                }
                character if u32::from(character) < 0x20 => {
                    return Err((keys::PYTHON_JSON_INVALID_CONTROL_MESSAGE, cursor));
                }
                character => {
                    text.push(character);
                    cursor += 1;
                }
            }
        }
    }

    /// Parses one \u escape whose 'u' is at one position (the backslash
    /// precedes it); returns the decoded text and the position after the
    /// escape. A surrogate pair is combined into one scalar.
    ///
    /// Like CPython's scanner, an escape ending exactly at the end of the
    /// input is an invalid \uXXXX escape at the 'u'.
    fn parse_unicode_escape(&mut self, u_position: usize) -> Result<(String, usize), ScanFailure> {
        let invalid = keys::PYTHON_JSON_INVALID_UNICODE_ESCAPE_MESSAGE;
        let Some(code) = self.read_hex_quad(u_position + 1) else {
            return Err((invalid, u_position));
        };
        let mut cursor = u_position + 5;
        if cursor >= self.characters.len() {
            return Err((invalid, u_position));
        }
        if is_high_surrogate(code) {
            if self.character_at(cursor) == Some('\\') && self.character_at(cursor + 1) == Some('u')
            {
                let second_u = cursor + 1;
                if let Some(low) = self.read_hex_quad(second_u + 1)
                    && is_low_surrogate(low)
                {
                    cursor = second_u + 5;
                    if cursor >= self.characters.len() {
                        return Err((invalid, second_u));
                    }
                    let combined = combine_surrogate_pair(code, low);
                    return Ok((combined, cursor));
                }
            }
            // Lone high surrogate: CPython accepts it; Rust strings cannot
            // represent it, so it is rejected (documented divergence).
            return Err((invalid, u_position));
        }
        if is_low_surrogate(code) {
            return Err((invalid, u_position));
        }
        match char::from_u32(code) {
            Some(character) => Ok((character.to_string(), cursor)),
            None => Err((invalid, u_position)),
        }
    }

    /// Reads four hex digits starting at one position as a codepoint.
    fn read_hex_quad(&self, position: usize) -> Option<u32> {
        let mut value: u32 = 0;
        for offset in 0..keys::JSON_HEX_QUAD_DIGITS {
            let digit = self
                .character_at(position + offset)?
                .to_digit(keys::JSON_HEX_BASE)?;
            value = value * keys::JSON_HEX_BASE + digit;
        }
        Some(value)
    }

    /// Parses one object starting at one position.
    fn parse_object(
        &mut self,
        position: usize,
        depth: usize,
    ) -> Result<(PythonJsonValue, usize), ScanFailure> {
        let mut entries: Vec<(String, PythonJsonValue)> = Vec::new();
        let mut positions: HashMap<String, usize> = HashMap::new();
        let mut cursor = self.skip_whitespace(position + 1);
        if self.character_at(cursor) == Some('}') {
            return Ok((PythonJsonValue::Table(entries), cursor + 1));
        }
        if self.character_at(cursor) != Some('"') {
            return Err((keys::PYTHON_JSON_EXPECTING_PROPERTY_NAME_MESSAGE, cursor));
        }
        loop {
            let (key, after_key) = self.parse_string(cursor)?;
            cursor = self.skip_whitespace(after_key);
            if self.character_at(cursor) != Some(':') {
                return Err((keys::PYTHON_JSON_EXPECTING_COLON_MESSAGE, cursor));
            }
            cursor = self.skip_whitespace(cursor + 1);
            let (value, after_value) = self.parse_value(cursor, depth + 1)?;
            cursor = self.skip_whitespace(after_value);
            insert_table_member(&mut entries, &mut positions, key, value);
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
                Some('}') => return Ok((PythonJsonValue::Table(entries), cursor + 1)),
                _ => return Err((keys::PYTHON_JSON_EXPECTING_COMMA_MESSAGE, cursor)),
            }
        }
    }

    /// Parses one array starting at one position.
    fn parse_array(
        &mut self,
        position: usize,
        depth: usize,
    ) -> Result<(PythonJsonValue, usize), ScanFailure> {
        let mut items: Vec<PythonJsonValue> = Vec::new();
        let mut cursor = self.skip_whitespace(position + 1);
        if self.character_at(cursor) == Some(']') {
            return Ok((PythonJsonValue::List(items), cursor + 1));
        }
        loop {
            let (value, after_value) = self.parse_value(cursor, depth + 1)?;
            items.push(value);
            cursor = self.skip_whitespace(after_value);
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
                Some(']') => return Ok((PythonJsonValue::List(items), cursor + 1)),
                _ => return Err((keys::PYTHON_JSON_EXPECTING_COMMA_MESSAGE, cursor)),
            }
        }
    }
}

/// Returns whether one codepoint is a UTF-16 high surrogate.
fn is_high_surrogate(codepoint: u32) -> bool {
    (keys::JSON_HIGH_SURROGATE_START..keys::JSON_LOW_SURROGATE_START).contains(&codepoint)
}

/// Returns whether one codepoint is a UTF-16 low surrogate.
fn is_low_surrogate(codepoint: u32) -> bool {
    (keys::JSON_LOW_SURROGATE_START..keys::JSON_LOW_SURROGATE_START + keys::JSON_SURROGATE_RANGE)
        .contains(&codepoint)
}

/// Combines one surrogate pair into its scalar character text.
fn combine_surrogate_pair(high: u32, low: u32) -> String {
    let codepoint = keys::JSON_SUPPLEMENTARY_PLANE_START
        + ((high - keys::JSON_HIGH_SURROGATE_START) << keys::JSON_SURROGATE_SHIFT)
        + (low - keys::JSON_LOW_SURROGATE_START);
    char::from_u32(codepoint).map_or_else(String::new, |character| character.to_string())
}

/// Returns whether one number token is a float (has fraction or exponent).
fn token_is_float(token: &str) -> bool {
    token.contains(keys::PYTHON_FLOAT_DECIMAL_POINT_TEXT)
        || token.contains(keys::PYTHON_FLOAT_EXPONENT_TEXT)
        || token.contains(keys::PYTHON_FLOAT_EXPONENT_UPPERCASE_TEXT)
}

/// Counts the digits of one integer token, excluding any sign.
fn count_integer_digits(token: &str) -> usize {
    token
        .strip_prefix(keys::NEGATIVE_SIGN)
        .unwrap_or(token)
        .len()
}

/// Normalizes one integer token: negative zero becomes zero.
fn normalize_integer_token(token: &str) -> String {
    match token {
        keys::JSON_NEGATIVE_ZERO_TEXT => keys::JSON_ZERO_TEXT.to_string(),
        _ => token.to_string(),
    }
}
