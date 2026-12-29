//! Minimal Otti HTTP client for deployment change records.
//!
//! Ported from otti-platform `platform/apply/otti_client.py` (Apache-2.0)
//! using `serde_json` for request encoding and response decoding.

use crate::constant as keys;
use crate::error::OttiError;
pub use crate::http::{HttpRequest, HttpRequester, HttpResponse, UreqHttpRequester};
use crate::http::{is_http_error_status, quote_path_segment, redact_token};
use crate::text::{build_templated_text, strip_python_whitespace};
use serde_json::{Map, Value};
use std::fmt;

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
        let Some(object) = response.as_object() else {
            return Err(OttiError::new(keys::OTTI_OPEN_NOT_OBJECT_MESSAGE));
        };
        let mut change_id = object.get(keys::ID_KEY).filter(|value| !value.is_null());
        if change_id.is_none()
            && let Some(change) = object.get(keys::CHANGE_KEY).and_then(Value::as_object)
        {
            change_id = change.get(keys::ID_KEY).filter(|value| !value.is_null());
        }
        let Some(id_value) = change_id else {
            return Err(OttiError::new(keys::OTTI_OPEN_MISSING_ID_MESSAGE));
        };
        if let Value::Number(number) = id_value
            && number.as_i64().is_none()
            && number.as_u64().is_none()
        {
            return Err(OttiError::new(keys::OTTI_OPEN_UNSUPPORTED_ID_MESSAGE));
        }
        let id_text = convert_json_value_to_text(id_value);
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

    /// Sends one JSON request and returns the decoded JSON document.
    fn request_json(&self, method: &str, path: &str, payload: &Value) -> Result<Value, OttiError> {
        let url = format!("{}{}", self.server_url, path);
        let body = serde_json::to_vec(payload)
            .map_err(|error| self.build_invalid_json_error(method, path, &error.to_string()))?;
        let request = HttpRequest {
            method: method.to_string(),
            url,
            token: self.token.clone(),
            body,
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
        if response.status == keys::HTTP_CONFLICT_STATUS {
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
        serde_json::from_slice(&response.body)
            .map_err(|error| self.build_invalid_json_error(method, path, &error.to_string()))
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

/// Returns a concise non-secret description of an HTTP response body.
///
/// The caller redacts the token and truncates to the detail limit.
fn describe_response_body(body: &[u8], status: Option<u16>) -> String {
    let text_lossy = String::from_utf8_lossy(body);
    let text = strip_python_whitespace(&text_lossy);
    if text.is_empty() {
        return keys::EMPTY_RESPONSE_BODY_MESSAGE.to_string();
    }
    let document: Value = match serde_json::from_str(text) {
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
    if let Some(object) = document.as_object() {
        let mut parts: Vec<String> = Vec::new();
        for key in keys::OTTI_RESPONSE_DETAIL_KEYS {
            if let Some(value) = object.get(key).and_then(Value::as_str) {
                let stripped = strip_python_whitespace(value);
                if !stripped.is_empty() {
                    parts.push(stripped.to_string());
                }
            }
        }
        if let Some(conflicts) = object
            .get(keys::CONFLICTS_KEY)
            .filter(|value| !value.is_null())
            && let Ok(serialized) = serde_json::to_string(conflicts)
        {
            parts.push(format!("{}{}", keys::CONFLICTS_PART_PREFIX, serialized));
        }
        if !parts.is_empty() {
            return parts.join(keys::COLON_SPACE);
        }
    }
    serde_json::to_string(&document).unwrap_or_else(|_| text.to_string())
}

/// Converts a JSON value to its display text without surrounding quotes on strings.
pub(crate) fn convert_json_value_to_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Returns whether a JSON value is truthy (non-null, non-false, non-zero, non-empty).
pub(crate) fn is_json_value_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(entries) => !entries.is_empty(),
    }
}

/// Returns the text truncated to at most `limit` Unicode scalar values.
fn truncate_characters(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}
