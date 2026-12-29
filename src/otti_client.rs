//! Minimal Otti HTTP client for deployment change records.
//!
//! Ported from otti-platform `platform/apply/otti_client.py` (Apache-2.0).

use crate::bundle::strip_python_whitespace;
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
                .map_err(|error| error.to_string())?;
            Ok(HttpResponse { status, body })
        }
        Err(error) => Err(error.to_string()),
    }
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
                    (keys::ERROR_PLACEHOLDER, error.as_str()),
                ],
            ))
        })?;
        if response.status == keys::OTTI_CONFLICT_STATUS {
            let detail = redact_token(
                &describe_response_body(&response.body, Some(response.status)),
                &self.token,
            );
            return Err(OttiError::new_conflict(build_templated_text(
                keys::OTTI_CONFLICT_MESSAGE,
                &[
                    (keys::METHOD_PLACEHOLDER, method),
                    (keys::PATH_PLACEHOLDER, path),
                    (keys::DETAIL_PLACEHOLDER, detail.as_str()),
                ],
            )));
        }
        if (keys::OTTI_HTTP_ERROR_STATUS_MIN..=keys::OTTI_HTTP_ERROR_STATUS_MAX)
            .contains(&response.status)
        {
            let detail = redact_token(
                &describe_response_body(&response.body, Some(response.status)),
                &self.token,
            );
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
        match serde_json::from_slice::<Value>(&response.body) {
            Ok(document) => Ok(document),
            Err(error) => Err(OttiError::new(build_templated_text(
                keys::OTTI_INVALID_JSON_MESSAGE,
                &[
                    (keys::METHOD_PLACEHOLDER, method),
                    (keys::PATH_PLACEHOLDER, path),
                    (keys::ERROR_PLACEHOLDER, &error.to_string()),
                ],
            ))),
        }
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
        for key in [
            keys::ERROR_KEY,
            keys::CODE_KEY,
            keys::MESSAGE_KEY,
            keys::DETAIL_KEY,
        ] {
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
            match serde_json::to_string(conflicts) {
                Ok(rendered) => parts.push(format!("{}{}", keys::CONFLICTS_PART_PREFIX, rendered)),
                Err(_) => parts.push(format!(
                    "{}{}",
                    keys::CONFLICTS_PART_PREFIX,
                    convert_value_to_python_str(conflicts)
                )),
            }
        }
        if !parts.is_empty() {
            return truncate_characters(
                &parts.join(keys::COLON_SPACE),
                keys::OTTI_RESPONSE_DETAIL_LIMIT,
            );
        }
    }
    match serde_json::to_string(&document) {
        Ok(rendered) => truncate_characters(&rendered, keys::OTTI_RESPONSE_DETAIL_LIMIT),
        Err(_) => truncate_characters(
            &convert_value_to_python_str(&document),
            keys::OTTI_RESPONSE_DETAIL_LIMIT,
        ),
    }
}

/// Truncates one text to a character limit, like Python string slicing.
fn truncate_characters(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// Renders one JSON value the way Python `str()` would for scalars.
fn convert_value_to_python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => keys::PYTHON_TRUE_VALUE.to_string(),
        Value::Bool(false) => keys::PYTHON_FALSE_VALUE.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Null => keys::PYTHON_NONE_VALUE.to_string(),
        // Python str() of containers uses repr(); JSON here is only a
        // fallback for values Python could never fail to dump either.
        Value::Array(_) | Value::Object(_) => serde_json::to_string(value).unwrap_or_default(),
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
        .nth(usize::from(nibble))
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
    for shift in [12, 8, 4, 0] {
        let digit = ((codepoint >> shift) & 0x0f) as u8;
        writer.write_all(&[get_lowercase_hex_digit(digit)])?;
    }
    Ok(())
}

/// Returns one lowercase hex byte for a nibble value.
fn get_lowercase_hex_digit(nibble: u8) -> u8 {
    keys::JSON_LOWERCASE_HEX_DIGITS
        .as_bytes()
        .get(usize::from(nibble & 0x0f))
        .copied()
        .unwrap_or(b'0')
}
