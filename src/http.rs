//! Shared HTTP request/response types, ureq requester, and URL/redaction helpers.

use crate::constant as keys;
use crate::text::build_templated_text;
use std::fmt;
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
                let response = apply_request_headers(
                    agent.post(&request.url),
                    &authorization,
                    &request.headers,
                )
                .send(request.body.clone());
                convert_ureq_response(response)
            }
            keys::HTTP_METHOD_GET => {
                let response = apply_request_headers(
                    agent.get(&request.url),
                    &authorization,
                    &request.headers,
                )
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

/// Applies authorization, JSON content headers, and caller headers to a request builder.
fn apply_request_headers<B>(
    builder: ureq::RequestBuilder<B>,
    authorization: &str,
    headers: &[(String, String)],
) -> ureq::RequestBuilder<B> {
    let mut builder = builder
        .header(keys::HTTP_AUTHORIZATION_HEADER, authorization)
        .header(keys::HTTP_CONTENT_TYPE_HEADER, keys::OTTI_JSON_CONTENT_TYPE)
        .header(keys::HTTP_ACCEPT_HEADER, keys::OTTI_JSON_CONTENT_TYPE);
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    builder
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
pub(crate) fn is_http_error_status(status: u16) -> bool {
    (keys::HTTP_ERROR_STATUS_MINIMUM..=keys::HTTP_ERROR_STATUS_MAXIMUM).contains(&status)
}

/// Removes the bearer token from one error detail, like the Python engine.
pub(crate) fn redact_token(detail: &str, token: &str) -> String {
    if token.is_empty() {
        detail.to_string()
    } else {
        detail.replace(token, keys::REDACTED_TEXT)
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
