//! Minimal Otti HTTP client for deployment change records.
//!
//! Ported from otti-platform `platform/apply/otti_client.py` (Apache-2.0).

use crate::constant as keys;
use crate::error::OttiError;
use serde_json::Value;
use std::fmt;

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

/// Calls the Otti change open and close endpoints with a bearer token.
#[allow(dead_code)]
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
        let _ = (server_url, token);
        todo!()
    }

    /// Creates a client sending requests through a given requester.
    pub fn with_requester(
        server_url: &str,
        token: &str,
        timeout_seconds: u64,
        requester: Box<dyn HttpRequester>,
    ) -> Result<Self, OttiError> {
        let _ = (server_url, token, timeout_seconds, requester);
        todo!()
    }

    /// Opens one Otti change and returns its id.
    pub fn open_change(
        &self,
        intent: &str,
        actor: &str,
        touches: &[String],
    ) -> Result<String, OttiError> {
        let _ = (intent, actor, touches);
        todo!()
    }

    /// Closes one open Otti change.
    pub fn close_change(&self, change_id: &str) -> Result<Value, OttiError> {
        let _ = change_id;
        todo!()
    }
}
