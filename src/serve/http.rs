//! Minimal HTTP/1.1 connection loop, request parsing and response serialization.

use super::{BTreeMap, Map, ServeHttpRequest, ServeState, Value, handle_request, keys};
use crate::http::HttpResponse;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;

/// Builds the response of a known route called with another method.
pub(super) fn build_method_not_allowed_response() -> HttpResponse {
    build_error_response(
        keys::SERVE_HTTP_METHOD_NOT_ALLOWED,
        keys::SERVE_METHOD_NOT_ALLOWED_MESSAGE,
    )
}

/// Builds one JSON error response of the given status.
pub(super) fn build_error_response(status: u16, message: &str) -> HttpResponse {
    let mut body = Map::new();
    body.insert(
        keys::ERROR_KEY.to_string(),
        Value::String(message.to_string()),
    );
    build_json_response(status, Value::Object(body))
}

/// Builds one JSON response with a JSON content type.
pub(super) fn build_json_response(status: u16, value: Value) -> HttpResponse {
    let (status, body) = match serde_json::to_vec(&value) {
        Ok(bytes) => (status, bytes),
        Err(_error) => (keys::SERVE_HTTP_INTERNAL_ERROR, build_internal_error_body()),
    };
    HttpResponse {
        status,
        body,
        headers: vec![(
            keys::HTTP_CONTENT_TYPE_HEADER.to_string(),
            keys::OTTI_JSON_CONTENT_TYPE.to_string(),
        )],
    }
}

/// Builds the fixed body of a serve internal-error response.
fn build_internal_error_body() -> Vec<u8> {
    let mut body = Map::new();
    body.insert(
        keys::ERROR_KEY.to_string(),
        Value::String(keys::SERVE_INTERNAL_ERROR_MESSAGE.to_string()),
    );
    serde_json::to_vec(&Value::Object(body)).unwrap_or_default()
}

/// Handles one accepted connection: read one request, answer, close.
pub(super) fn handle_connection(mut stream: TcpStream, state: &ServeState) {
    match read_serve_request(&mut stream) {
        Ok(Some(request)) => {
            let response = handle_request(state, &request);
            write_serve_response(&mut stream, &response);
            finish_connection(&mut stream);
        }
        Ok(None) => {}
        Err(()) => {
            let response = build_error_response(
                keys::HTTP_ERROR_STATUS_MINIMUM,
                keys::SERVE_BAD_REQUEST_MESSAGE,
            );
            write_serve_response(&mut stream, &response);
            finish_connection(&mut stream);
        }
    }
}

/// Closes one answered connection without resetting the response.
///
/// Half-closes the write side, then briefly drains any input the client
/// already sent (an oversized request head, for instance) so the close
/// does not discard the response with a reset.
fn finish_connection(stream: &mut TcpStream) {
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_millis(keys::SERVE_DRAIN_TIMEOUT_MILLIS);
    let mut chunk = [0u8; keys::SERVE_SOCKET_READ_CHUNK_BYTES];
    let mut drained = 0usize;
    while let Ok(()) = set_remaining_read_timeout(stream, deadline) {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                drained += read;
                if drained > keys::SERVE_MAX_REQUEST_HEADER_BYTES {
                    break;
                }
            }
            Err(_error) => break,
        }
    }
}

/// Reads and parses one HTTP request from a socket.
///
/// Returns none only when the peer closed without sending anything;
/// malformed or oversized requests are errors.
fn read_serve_request(stream: &mut TcpStream) -> Result<Option<ServeHttpRequest>, ()> {
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(keys::DEFAULT_TIMEOUT_SECONDS);
    set_remaining_read_timeout(stream, deadline)?;
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; keys::SERVE_SOCKET_READ_CHUNK_BYTES];
    let header_end = loop {
        match find_subslice(&buffer, keys::SERVE_HEADER_TERMINATOR) {
            Some(end) => {
                match end + keys::SERVE_HEADER_TERMINATOR.len()
                    > keys::SERVE_MAX_REQUEST_HEADER_BYTES
                {
                    true => return Err(()),
                    false => break end,
                }
            }
            None => match buffer.len() >= keys::SERVE_MAX_REQUEST_HEADER_BYTES {
                true => return Err(()),
                false => {
                    set_remaining_read_timeout(stream, deadline)?;
                    match stream.read(&mut chunk) {
                        Ok(0) => match buffer.is_empty() {
                            true => return Ok(None),
                            false => return Err(()),
                        },
                        Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                        Err(_error) => return Err(()),
                    }
                }
            },
        }
    };
    let head = match std::str::from_utf8(&buffer[..header_end]) {
        Ok(head) => head,
        Err(_error) => return Err(()),
    };
    let head = parse_request_head(head)?;
    let content_length = parse_content_length(&head.headers)?;
    if content_length > keys::SERVE_MAX_REQUEST_BODY_BYTES {
        return Err(());
    }
    let body_start = header_end + keys::SERVE_HEADER_TERMINATOR.len();
    let mut body = buffer[body_start..].to_vec();
    while body.len() < content_length {
        set_remaining_read_timeout(stream, deadline)?;
        match stream.read(&mut chunk) {
            Ok(0) => return Err(()),
            Ok(read) => body.extend_from_slice(&chunk[..read]),
            Err(_error) => return Err(()),
        }
    }
    body.truncate(content_length);
    Ok(Some(ServeHttpRequest {
        method: head.method,
        path: head.path,
        query: head.query,
        headers: head.headers,
        body,
    }))
}

/// Bounds the next socket read by the request deadline.
///
/// Fails when the deadline has passed or the timeout cannot be set, so a
/// client trickling bytes cannot hold the sequential server indefinitely.
fn set_remaining_read_timeout(
    stream: &mut TcpStream,
    deadline: std::time::Instant,
) -> Result<(), ()> {
    match deadline.checked_duration_since(std::time::Instant::now()) {
        Some(remaining) => match stream.set_read_timeout(Some(remaining)) {
            Ok(()) => Ok(()),
            Err(_error) => Err(()),
        },
        None => Err(()),
    }
}

/// The parsed request line and headers of one serve request.
struct RequestHead {
    /// HTTP method of the request.
    method: String,
    /// Request path without the query string.
    path: String,
    /// Query parameters by name.
    query: BTreeMap<String, String>,
    /// Headers by lowercase name.
    headers: BTreeMap<String, String>,
}

/// Parses the request line and headers of one request head.
fn parse_request_head(head: &str) -> Result<RequestHead, ()> {
    let mut lines = head.split(keys::SERVE_CRLF);
    let request_line = match lines.next() {
        Some(line) => line,
        None => return Err(()),
    };
    let mut parts = request_line.split_whitespace();
    let method = match parts.next() {
        Some(method) => method.to_string(),
        None => return Err(()),
    };
    let target = match parts.next() {
        Some(target) => target.to_string(),
        None => return Err(()),
    };
    let version = match parts.next() {
        Some(version) => version,
        None => return Err(()),
    };
    if version != keys::SERVE_HTTP_VERSION && version != keys::SERVE_HTTP_VERSION_10 {
        return Err(());
    }
    if parts.next().is_some() {
        return Err(());
    }
    let (path, query) = parse_request_target(&target);
    let mut headers = BTreeMap::new();
    for line in lines {
        match line.split_once(keys::JSON_COMPACT_COLON_SEPARATOR) {
            Some((name, value)) => {
                let name = name.trim().to_ascii_lowercase();
                if name == keys::SERVE_TRANSFER_ENCODING_HEADER_NAME {
                    return Err(());
                }
                let duplicate_rejected = name == keys::SERVE_CONTENT_LENGTH_HEADER_NAME
                    || name == keys::SERVE_AUTHORIZATION_HEADER_NAME;
                if duplicate_rejected && headers.contains_key(&name) {
                    return Err(());
                }
                headers.insert(name, value.trim().to_string());
            }
            None => return Err(()),
        }
    }
    Ok(RequestHead {
        method,
        path,
        query,
        headers,
    })
}

/// Percent-decodes one diff query parameter value.
///
/// Only `%XX` escapes decode; a `+` stays literal because git
/// references may contain plus signs, and an invalid escape stays
/// literal instead of failing the whole request.
pub(super) fn percent_decode_query_value(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => match get_percent_escaped_byte(bytes, index) {
                Some((byte, consumed)) => {
                    decoded.push(byte);
                    index += consumed;
                }
                None => {
                    decoded.push(bytes[index]);
                    index += 1;
                }
            },
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Returns the byte and width of the percent escape starting at an index.
fn get_percent_escaped_byte(bytes: &[u8], index: usize) -> Option<(u8, usize)> {
    let high = get_hex_digit_value(*bytes.get(index + 1)?)?;
    let low = get_hex_digit_value(*bytes.get(index + 2)?)?;
    let byte = high * keys::JSON_HEX_BASE + low;
    Some((byte as u8, 3))
}

/// Returns the value of one hexadecimal digit byte.
fn get_hex_digit_value(byte: u8) -> Option<u32> {
    match byte {
        b'0'..=b'9' => Some(u32::from(byte - b'0')),
        b'a'..=b'f' => Some(u32::from(byte - b'a') + keys::JSON_HEX_LETTER_OFFSET),
        b'A'..=b'F' => Some(u32::from(byte - b'A') + keys::JSON_HEX_LETTER_OFFSET),
        _ => None,
    }
}

/// Splits one request target into its path and query parameters.
fn parse_request_target(target: &str) -> (String, BTreeMap<String, String>) {
    let (path, query_text) = match target.split_once(keys::SERVE_QUERY_SEPARATOR) {
        Some((path, query)) => (path.to_string(), query),
        None => (target.to_string(), ""),
    };
    let mut query = BTreeMap::new();
    for pair in query_text.split(keys::SERVE_QUERY_PARAMETER_SEPARATOR) {
        match pair.is_empty() {
            true => {}
            false => {
                let (name, value) = match pair.split_once(keys::SERVE_QUERY_ASSIGNMENT) {
                    Some((name, value)) => (name, value),
                    None => (pair, ""),
                };
                query.insert(name.to_string(), value.to_string());
            }
        }
    }
    (path, query)
}

/// Returns the content-length of parsed headers, zero when absent.
fn parse_content_length(headers: &BTreeMap<String, String>) -> Result<usize, ()> {
    match headers.get(keys::SERVE_CONTENT_LENGTH_HEADER_NAME) {
        Some(text) => match text.trim().parse::<usize>() {
            Ok(length) => Ok(length),
            Err(_error) => Err(()),
        },
        None => Ok(0),
    }
}

/// Returns the index one byte sequence first occurs inside another.
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    match needle.is_empty() || haystack.len() < needle.len() {
        true => None,
        false => haystack
            .windows(needle.len())
            .position(|window| window == needle),
    }
}

/// Writes one response to a socket and closes the write side.
fn write_serve_response(stream: &mut TcpStream, response: &HttpResponse) {
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(
        keys::DEFAULT_TIMEOUT_SECONDS,
    )));
    let mut text = String::new();
    text.push_str(&format!(
        "{}{}{}{}{}",
        keys::SERVE_HTTP_VERSION,
        keys::DIFF_LINE_PREFIX_SPACE,
        response.status,
        keys::DIFF_LINE_PREFIX_SPACE,
        get_reason_phrase(response.status)
    ));
    text.push_str(keys::SERVE_CRLF);
    for (name, value) in &response.headers {
        text.push_str(&format!("{}{}{}", name, keys::COLON_SPACE, value));
        text.push_str(keys::SERVE_CRLF);
    }
    text.push_str(&format!(
        "{}{}{}{}",
        keys::SERVE_CONTENT_LENGTH_HEADER,
        keys::COLON_SPACE,
        response.body.len(),
        keys::SERVE_CRLF
    ));
    text.push_str(&format!(
        "{}{}{}{}",
        keys::SERVE_CONNECTION_HEADER,
        keys::COLON_SPACE,
        keys::SERVE_CONNECTION_CLOSE_VALUE,
        keys::SERVE_CRLF
    ));
    text.push_str(keys::SERVE_CRLF);
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}

/// Returns the reason phrase of one HTTP status.
fn get_reason_phrase(status: u16) -> &'static str {
    match status {
        keys::HTTP_OK_STATUS => keys::SERVE_REASON_OK,
        keys::HTTP_ERROR_STATUS_MINIMUM => keys::SERVE_REASON_BAD_REQUEST,
        keys::SERVE_HTTP_UNAUTHORIZED => keys::SERVE_REASON_UNAUTHORIZED,
        keys::SERVE_HTTP_NOT_FOUND => keys::SERVE_REASON_NOT_FOUND,
        keys::SERVE_HTTP_METHOD_NOT_ALLOWED => keys::SERVE_REASON_METHOD_NOT_ALLOWED,
        keys::SERVE_HTTP_INTERNAL_ERROR => keys::SERVE_REASON_INTERNAL_ERROR,
        keys::HTTP_ACCEPTED_STATUS => keys::SERVE_REASON_ACCEPTED,
        keys::HTTP_CONFLICT_STATUS => keys::SERVE_REASON_CONFLICT,
        keys::HTTP_BAD_GATEWAY_STATUS => keys::SERVE_REASON_BAD_GATEWAY,
        keys::HTTP_SERVICE_UNAVAILABLE_STATUS => keys::SERVE_REASON_SERVICE_UNAVAILABLE,
        keys::HTTP_UNPROCESSABLE_ENTITY_STATUS => keys::SERVE_REASON_UNPROCESSABLE_ENTITY,
        _ => keys::SERVE_REASON_UNKNOWN,
    }
}
