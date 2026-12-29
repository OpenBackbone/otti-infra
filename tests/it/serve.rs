//! Serve HTTP core through the public API: auth, routing, socket loop.

use crate::common;
use crate::common::constant as test_keys;
use otti_infra::constant as keys;
use otti_infra::error::WorkflowError;
use otti_infra::op_log::{OpLog, OpLogRecord};
use otti_infra::otti_client::HttpResponse;
use otti_infra::serve::{
    ServeArguments, ServeHttpRequest, ServeState, build_serve_state, collect_applied_labels,
    handle_request, run_server, start_serve_server,
};
use otti_infra::teardown::DataDisposition;
use otti_infra::workflow::{WorkflowDispatcher, WorkflowInputs, WorkflowRun, WorkflowRunStatus};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{BufRead as _, Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};

/// Initializes one origin repository with the example config and platform.
fn init_example_origin(origin: &Path) {
    common::copy_directory(
        &common::constant::fixture_directory(test_keys::EXAMPLE_CONFIG_NAME),
        &origin.join(keys::SERVE_CONFIG_DIRECTORY_NAME),
    );
    common::copy_directory(
        &common::constant::fixture_directory(test_keys::REPOSITORY_EXAMPLE_NAME)
            .join(test_keys::SERVE_TEST_PLATFORM_DIRECTORY_NAME),
        &origin.join(test_keys::SERVE_TEST_PLATFORM_DIRECTORY_NAME),
    );
    common::run_git_command(
        origin,
        &[
            test_keys::GIT_INIT_ARG.to_string(),
            test_keys::GIT_INIT_BRANCH_FLAG.to_string(),
            keys::SERVE_DEFAULT_REFERENCE.to_string(),
        ],
    );
    common::commit_all_changes(origin, test_keys::GIT_SYNC_TEST_FIRST_CONTENT);
}

/// Builds one serve state over the given origin repository and reference.
fn build_serve_state_for_origin_reference(
    origin: &Path,
    state_directory: &Path,
    reference: &str,
) -> ServeState {
    let arguments = ServeArguments {
        bind_address: test_keys::SERVE_TEST_BIND_ADDRESS.to_string(),
        read_token: test_keys::SERVE_TEST_READ_TOKEN.to_string(),
        write_token: test_keys::SERVE_TEST_WRITE_TOKEN.to_string(),
        state_directory: state_directory.to_path_buf(),
        repository_directory: state_directory.join(test_keys::SERVE_TEST_REPOSITORY_DIRECTORY_NAME),
        remote_url: origin.display().to_string(),
        reference: reference.to_string(),
        otti_server: None,
        otti_read_token: String::new(),
        workflow: None,
        poll_interval_seconds: 0,
        drift_watch_interval_seconds: 0,
    };
    build_serve_state(arguments, None).expect("serve state builds")
}

/// Builds one serve state over the given origin repository's main branch.
fn build_serve_state_for_origin(origin: &Path, state_directory: &Path) -> ServeState {
    build_serve_state_for_origin_reference(
        origin,
        state_directory,
        test_keys::OP_LOG_TEST_REFERENCE,
    )
}

/// Builds a serve state over a fresh example origin repository.
fn build_example_state() -> (tempfile::TempDir, ServeState) {
    let directory = tempfile::tempdir().expect("tempdir");
    let origin = directory
        .path()
        .join(test_keys::SERVE_TEST_ORIGIN_DIRECTORY_NAME);
    init_example_origin(&origin);
    let state_directory = directory
        .path()
        .join(test_keys::OP_LOG_TEST_STATE_DIRECTORY_NAME);
    let state = build_serve_state_for_origin(&origin, &state_directory);
    (directory, state)
}

/// Builds one request, with a bearer token when one is named.
fn build_request(method: &str, path: &str, token: Option<&str>) -> ServeHttpRequest {
    build_request_with_query(method, path, token, BTreeMap::new())
}

/// Builds one request carrying the given query parameters.
fn build_request_with_query(
    method: &str,
    path: &str,
    token: Option<&str>,
    query: BTreeMap<String, String>,
) -> ServeHttpRequest {
    build_request_with_query_and_body(method, path, token, query, Vec::new())
}

/// Builds one request carrying query parameters and a raw body.
fn build_request_with_query_and_body(
    method: &str,
    path: &str,
    token: Option<&str>,
    query: BTreeMap<String, String>,
    body: Vec<u8>,
) -> ServeHttpRequest {
    let mut headers = BTreeMap::new();
    if let Some(token) = token {
        headers.insert(
            keys::HTTP_AUTHORIZATION_HEADER.to_ascii_lowercase(),
            format!("{}{}", keys::HTTP_BEARER_PREFIX, token),
        );
    }
    ServeHttpRequest {
        method: method.to_string(),
        path: path.to_string(),
        query,
        headers,
        body,
    }
}

/// Builds one query map from name-value pairs.
fn build_query(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// Sends one authenticated read-scope GET with query parameters.
fn serve_get_with_query(
    state: &ServeState,
    path: &str,
    query: &BTreeMap<String, String>,
) -> HttpResponse {
    handle_request(
        state,
        &build_request_with_query(
            keys::HTTP_METHOD_GET,
            path,
            Some(test_keys::SERVE_TEST_READ_TOKEN),
            query.clone(),
        ),
    )
}

/// Reads one string array of a response body by key.
fn read_string_array(body: &Value, key: &str) -> Vec<String> {
    body.get(key)
        .and_then(Value::as_array)
        .expect("array present")
        .iter()
        .map(|value| value.as_str().expect("string item").to_string())
        .collect()
}

/// Sends one GET request to the state and returns its response.
fn serve_get(state: &ServeState, path: &str, token: Option<&str>) -> HttpResponse {
    handle_request(state, &build_request(keys::HTTP_METHOD_GET, path, token))
}

/// Sends one POST request to the state and returns its response.
fn serve_post(state: &ServeState, path: &str, token: Option<&str>) -> HttpResponse {
    handle_request(state, &build_request(keys::HTTP_METHOD_POST, path, token))
}

/// Sends one authenticated read-scope GET and returns its response.
fn serve_get_read(state: &ServeState, path: &str) -> HttpResponse {
    serve_get(state, path, Some(test_keys::SERVE_TEST_READ_TOKEN))
}

/// Asserts the validate endpoint reports the declared config valid.
fn assert_validate_ok(state: &ServeState) {
    let response = serve_get_read(state, keys::SERVE_VALIDATE_PATH);
    assert_eq!(response.status, keys::HTTP_OK_STATUS);
    let body = read_json(&response);
    assert_eq!(body.get(keys::SERVE_VALID_KEY), Some(&Value::Bool(true)));
}

/// Reads the targets array of one successful topology response.
fn read_targets(response: &HttpResponse) -> Vec<Value> {
    assert_eq!(response.status, keys::HTTP_OK_STATUS);
    let body = read_json(response);
    body.get(keys::TARGETS_KEY)
        .and_then(Value::as_array)
        .expect("targets array")
        .clone()
}

/// Reads one response body as JSON.
fn read_json(response: &HttpResponse) -> Value {
    serde_json::from_slice(&response.body).expect("response is JSON")
}

/// Asserts one response is the given error status and message.
fn assert_error_response(response: &HttpResponse, status: u16, message: &str) {
    assert_eq!(response.status, status);
    let body = read_json(response);
    assert_eq!(
        body.get(keys::ERROR_KEY).and_then(Value::as_str),
        Some(message)
    );
}

/// Asserts one GET response is unauthorized.
fn assert_unauthorized(state: &ServeState, path: &str, token: Option<&str>) {
    let response = serve_get(state, path, token);
    assert_error_response(
        &response,
        keys::SERVE_HTTP_UNAUTHORIZED,
        keys::SERVE_UNAUTHORIZED_MESSAGE,
    );
}

#[test]
fn health_requires_a_valid_token() {
    let (_directory, state) = build_example_state();
    assert_unauthorized(&state, keys::SERVE_HEALTH_PATH, None);
    assert_unauthorized(
        &state,
        keys::SERVE_HEALTH_PATH,
        Some(test_keys::OP_LOG_TEST_ACTOR),
    );
    for token in [
        test_keys::SERVE_TEST_READ_TOKEN,
        test_keys::SERVE_TEST_WRITE_TOKEN,
    ] {
        let response = serve_get(&state, keys::SERVE_HEALTH_PATH, Some(token));
        assert_eq!(response.status, keys::HTTP_OK_STATUS);
        let body = read_json(&response);
        assert_eq!(
            body.get(keys::SERVE_STATUS_KEY).and_then(Value::as_str),
            Some(keys::SERVE_OK_VALUE)
        );
    }
}

#[test]
fn topology_lists_declared_targets() {
    let (_directory, state) = build_example_state();
    let targets = read_targets(&serve_get_read(&state, keys::SERVE_TOPOLOGY_PATH));
    assert!(!targets.is_empty(), "declared targets listed");
    let demo = targets
        .iter()
        .find(|target| {
            target.get(keys::NAME_KEY).and_then(Value::as_str) == Some(test_keys::DEMO_PROJECT)
        })
        .expect("demo target declared");
    assert_eq!(
        demo.get(keys::KIND_KEY).and_then(Value::as_str),
        Some(keys::TARGET_KIND_WORKLOAD)
    );
    assert!(
        demo.get(keys::HOST_KEY)
            .and_then(Value::as_str)
            .is_some_and(|host| !host.is_empty()),
        "demo target names a host"
    );
}

#[test]
fn validate_accepts_the_declared_config() {
    let (_directory, state) = build_example_state();
    assert_validate_ok(&state);
}

#[test]
fn scaffold_workloads_stay_out_of_topology_and_validate() {
    let directory = tempfile::tempdir().expect("tempdir");
    let origin = directory
        .path()
        .join(test_keys::SERVE_TEST_ORIGIN_DIRECTORY_NAME);
    init_example_origin(&origin);
    common::copy_directory(
        &common::constant::variant_directory(test_keys::SCAFFOLD_WORKLOAD_VARIANT),
        &origin.join(keys::SERVE_CONFIG_DIRECTORY_NAME),
    );
    common::commit_all_changes(&origin, test_keys::GIT_SYNC_TEST_SECOND_CONTENT);
    let state = build_serve_state_for_origin(
        &origin,
        &directory
            .path()
            .join(test_keys::OP_LOG_TEST_STATE_DIRECTORY_NAME),
    );

    assert_validate_ok(&state);
    let targets = read_targets(&serve_get_read(&state, keys::SERVE_TOPOLOGY_PATH));
    assert!(
        targets.iter().all(|target| {
            target.get(keys::NAME_KEY).and_then(Value::as_str)
                != Some(test_keys::WORKER_AGENT_PROJECT)
        }),
        "scaffold workload excluded"
    );
}

#[test]
fn served_config_refreshes_when_the_reference_advances() {
    let directory = tempfile::tempdir().expect("tempdir");
    let origin = directory
        .path()
        .join(test_keys::SERVE_TEST_ORIGIN_DIRECTORY_NAME);
    init_example_origin(&origin);
    let state_directory = directory
        .path()
        .join(test_keys::OP_LOG_TEST_STATE_DIRECTORY_NAME);
    let state = build_serve_state_for_origin(&origin, &state_directory);
    assert_validate_ok(&state);
    let initial_sha = get_head_sha(&origin);
    let instance_path = origin
        .join(keys::SERVE_CONFIG_DIRECTORY_NAME)
        .join(keys::INSTANCE_FILE);
    let instance_text = std::fs::read_to_string(&instance_path).expect("instance reads");
    std::fs::write(&instance_path, test_keys::SERVE_TEST_BROKEN_INSTANCE_TEXT)
        .expect("instance breaks");
    common::commit_all_changes(&origin, test_keys::GIT_SYNC_TEST_SECOND_CONTENT);
    let broken_sha = get_head_sha(&origin);

    let response = serve_get_read(&state, keys::SERVE_VALIDATE_PATH);
    assert_eq!(response.status, keys::HTTP_ERROR_STATUS_MINIMUM);
    let body = read_json(&response);
    assert_eq!(body.get(keys::SERVE_VALID_KEY), Some(&Value::Bool(false)));
    assert!(
        body.get(keys::ERROR_KEY)
            .and_then(Value::as_str)
            .is_some_and(|message| !message.is_empty()),
        "refresh failure reported"
    );
    let checkouts_root = state_directory.join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME);
    assert!(
        checkouts_root.join(&initial_sha).exists(),
        "pinned served checkout kept after failed refresh"
    );
    assert!(
        checkouts_root.join(&broken_sha).exists(),
        "failed refresh checkout kept until replaced"
    );

    std::fs::write(&instance_path, instance_text).expect("instance restores");
    common::commit_all_changes(&origin, test_keys::GIT_SYNC_TEST_FIRST_CONTENT);
    let restored_sha = get_head_sha(&origin);
    assert_validate_ok(&state);
    assert!(
        !checkouts_root.join(&initial_sha).exists(),
        "previous checkout pruned after refresh"
    );
    assert!(
        !checkouts_root.join(&broken_sha).exists(),
        "failed refresh checkout pruned after refresh"
    );
    assert!(
        checkouts_root.join(&restored_sha).exists(),
        "refreshed checkout kept"
    );
}

#[test]
fn unknown_route_is_not_found_only_after_authentication() {
    let (_directory, state) = build_example_state();
    assert_unauthorized(&state, test_keys::SERVE_TEST_UNKNOWN_PATH, None);
    let response = serve_get(
        &state,
        test_keys::SERVE_TEST_UNKNOWN_PATH,
        Some(test_keys::SERVE_TEST_READ_TOKEN),
    );
    assert_error_response(
        &response,
        keys::SERVE_HTTP_NOT_FOUND,
        keys::SERVE_NOT_FOUND_MESSAGE,
    );
}

#[test]
fn known_route_with_wrong_method_is_not_allowed() {
    let (_directory, state) = build_example_state();
    for path in [keys::SERVE_HEALTH_PATH, keys::SERVE_TOPOLOGY_PATH] {
        let response = serve_post(&state, path, Some(test_keys::SERVE_TEST_WRITE_TOKEN));
        assert_error_response(
            &response,
            keys::SERVE_HTTP_METHOD_NOT_ALLOWED,
            keys::SERVE_METHOD_NOT_ALLOWED_MESSAGE,
        );
    }
}

#[test]
fn unconfigured_tokens_fail_closed() {
    let (_directory, mut state) = build_example_state();
    state.arguments.read_token = String::new();
    state.arguments.write_token = String::new();
    assert_unauthorized(
        &state,
        keys::SERVE_HEALTH_PATH,
        Some(test_keys::SERVE_TEST_READ_TOKEN),
    );
    assert_unauthorized(&state, keys::SERVE_HEALTH_PATH, Some(""));
}

#[test]
fn run_server_reports_a_bind_failure() {
    let (_directory, mut state) = build_example_state();
    state.arguments.bind_address = test_keys::SERVE_TEST_INVALID_BIND_ADDRESS.to_string();
    let error = run_server(state).expect_err("invalid bind rejected");
    assert!(
        error.0.contains("cannot bind serve listener"),
        "bind failure reported: {}",
        error.0
    );
    assert!(
        error.0.contains(test_keys::SERVE_TEST_INVALID_BIND_ADDRESS),
        "address named: {}",
        error.0
    );
}

/// Builds one raw HTTP request text from a request line and headers.
fn build_raw_request_with_headers(request_line: &str, headers: &[String]) -> String {
    let mut text = String::new();
    text.push_str(request_line);
    text.push_str(keys::SERVE_CRLF);
    for header in headers {
        text.push_str(header);
        text.push_str(keys::SERVE_CRLF);
    }
    text.push_str(keys::SERVE_CRLF);
    text
}

/// Builds one raw HTTP request text from a request line and extra headers.
fn build_raw_request(request_line: &str, extra_headers: &[String]) -> String {
    let bearer = format!(
        "{}{}",
        keys::HTTP_BEARER_PREFIX,
        test_keys::SERVE_TEST_READ_TOKEN
    );
    let authorization = format!(
        "{}{}{}",
        keys::HTTP_AUTHORIZATION_HEADER,
        keys::COLON_SPACE,
        bearer
    );
    let mut headers = vec![authorization];
    headers.extend(extra_headers.iter().cloned());
    build_raw_request_with_headers(request_line, &headers)
}

/// Builds the GET health request line in one HTTP version.
fn build_health_line(version: &str) -> String {
    format!(
        "{}{}{}{}{}",
        keys::HTTP_METHOD_GET,
        keys::DIFF_LINE_PREFIX_SPACE,
        keys::SERVE_HEALTH_PATH,
        keys::DIFF_LINE_PREFIX_SPACE,
        version
    )
}

/// Builds one health request whose header block totals one byte count.
fn build_padded_health_request(target_bytes: usize) -> String {
    let pad_header = format!(
        "{}{}",
        test_keys::SERVE_TEST_PAD_HEADER_NAME,
        keys::COLON_SPACE
    );
    let empty = build_raw_request(
        &build_health_line(keys::SERVE_HTTP_VERSION),
        std::slice::from_ref(&pad_header),
    );
    let pad_length = target_bytes - empty.len();
    let unit = keys::HTTP_METHOD_GET;
    let mut pad = unit.repeat(pad_length / unit.len());
    pad.push_str(
        &unit
            .chars()
            .take(pad_length % unit.len())
            .collect::<String>(),
    );
    let pad_line = format!("{}{}", pad_header, pad);
    build_raw_request(&build_health_line(keys::SERVE_HTTP_VERSION), &[pad_line])
}

/// Exchanges one raw request with the server and returns the response text.
fn exchange(port: u16, request_text: &str) -> String {
    let mut last_error = None;
    for _attempt in 0..test_keys::SERVE_TEST_CONNECT_ATTEMPTS {
        match std::net::TcpStream::connect((test_keys::SERVE_TEST_LOOPBACK_HOST, port)) {
            Ok(mut stream) => {
                let timeout =
                    std::time::Duration::from_secs(test_keys::SERVE_TEST_IO_TIMEOUT_SECONDS);
                stream
                    .set_read_timeout(Some(timeout))
                    .expect("read timeout sets");
                stream
                    .set_write_timeout(Some(timeout))
                    .expect("write timeout sets");
                stream
                    .write_all(request_text.as_bytes())
                    .expect("request writes");
                let mut text = String::new();
                stream.read_to_string(&mut text).expect("response reads");
                return text;
            }
            Err(error) => last_error = Some(error),
        }
        std::thread::sleep(std::time::Duration::from_millis(
            test_keys::SERVE_TEST_RETRY_DELAY_MILLIS,
        ));
    }
    panic!("socket never answered: {:?}", last_error);
}

/// Asserts one response head and returns its body text.
///
/// The status line must match exactly and a Content-Length header, when
/// present, must equal the body byte count.
fn assert_response_framing(text: &str, status: u16, reason: &str) -> String {
    let terminator = format!("{}{}", keys::SERVE_CRLF, keys::SERVE_CRLF);
    let (head, body) = text
        .split_once(&terminator)
        .expect("response head terminates");
    let mut lines = head.split(keys::SERVE_CRLF);
    let status_line = lines.next().expect("status line present");
    assert_eq!(
        status_line,
        format!(
            "{}{}{}{}{}",
            keys::SERVE_HTTP_VERSION,
            keys::DIFF_LINE_PREFIX_SPACE,
            status,
            keys::DIFF_LINE_PREFIX_SPACE,
            reason
        )
    );
    let mut length_count = 0;
    let mut close_count = 0;
    for line in lines {
        match line.split_once(keys::COLON_SPACE) {
            Some((name, value)) if name == keys::SERVE_CONTENT_LENGTH_HEADER => {
                length_count += 1;
                assert_eq!(
                    value.trim().parse::<usize>().expect("length parses"),
                    body.len()
                );
            }
            Some((name, value)) if name == keys::SERVE_CONNECTION_HEADER => {
                close_count += 1;
                assert_eq!(value.trim(), keys::SERVE_CONNECTION_CLOSE_VALUE);
            }
            _ => {}
        }
    }
    assert_eq!(length_count, test_keys::SERVE_TEST_EXPECTED_HEADER_COUNT);
    assert_eq!(close_count, test_keys::SERVE_TEST_EXPECTED_HEADER_COUNT);
    body.to_string()
}

/// Asserts one raw request is answered with a framed 400 response.
fn assert_bad_request(port: u16, request_text: &str) {
    let text = exchange(port, request_text);
    assert_response_framing(
        &text,
        keys::HTTP_ERROR_STATUS_MINIMUM,
        keys::SERVE_REASON_BAD_REQUEST,
    );
}

#[test]
fn server_answers_valid_and_rejects_malformed_requests() {
    let (_directory, mut state) = build_example_state();
    state.arguments.bind_address = test_keys::SERVE_TEST_EPHEMERAL_BIND_ADDRESS.to_string();
    let server = start_serve_server(state).expect("serve server starts");
    let port = server.get_address().port();

    let valid_line = build_health_line(keys::SERVE_HTTP_VERSION);
    let valid_text = exchange(port, &build_raw_request(&valid_line, &[]));
    let body = assert_response_framing(&valid_text, keys::HTTP_OK_STATUS, keys::SERVE_REASON_OK);
    let parsed: Value = serde_json::from_str(&body).expect("health body parses");
    assert_eq!(
        parsed.get(keys::SERVE_STATUS_KEY).and_then(Value::as_str),
        Some(keys::SERVE_OK_VALUE)
    );

    let missing_version_line = format!(
        "{}{}{}",
        keys::HTTP_METHOD_GET,
        keys::DIFF_LINE_PREFIX_SPACE,
        keys::SERVE_HEALTH_PATH
    );
    let extra_field_line = format!(
        "{}{}{}",
        valid_line,
        keys::DIFF_LINE_PREFIX_SPACE,
        test_keys::SERVE_TEST_EXTRA_REQUEST_FIELD
    );
    let malformed_lines = [
        build_raw_request(&missing_version_line, &[]),
        build_raw_request(
            &build_health_line(test_keys::SERVE_TEST_UNSUPPORTED_VERSION),
            &[],
        ),
        build_raw_request(&extra_field_line, &[]),
    ];
    for request_text in &malformed_lines {
        assert_bad_request(port, request_text);
    }

    let length_line = format!(
        "{}{}{}",
        keys::SERVE_CONTENT_LENGTH_HEADER,
        keys::COLON_SPACE,
        test_keys::SERVE_TEST_ZERO_TEXT
    );
    assert_bad_request(
        port,
        &build_raw_request(&valid_line, &[length_line.clone(), length_line]),
    );
    let transfer_line = format!(
        "{}{}{}",
        keys::SERVE_TRANSFER_ENCODING_HEADER_NAME,
        keys::COLON_SPACE,
        test_keys::SERVE_TEST_CHUNKED_VALUE
    );
    assert_bad_request(port, &build_raw_request(&valid_line, &[transfer_line]));

    let at_cap_text = exchange(
        port,
        &build_padded_health_request(keys::SERVE_MAX_REQUEST_HEADER_BYTES),
    );
    assert_response_framing(&at_cap_text, keys::HTTP_OK_STATUS, keys::SERVE_REASON_OK);
    assert_bad_request(
        port,
        &build_padded_health_request(
            keys::SERVE_MAX_REQUEST_HEADER_BYTES + test_keys::SERVE_TEST_HEADER_OVERFLOW_BYTES,
        ),
    );
    server.stop().expect("serve server stops");
}

#[test]
fn duplicate_authorization_headers_are_rejected() {
    let (_directory, mut state) = build_example_state();
    state.arguments.bind_address = test_keys::SERVE_TEST_EPHEMERAL_BIND_ADDRESS.to_string();
    let server = start_serve_server(state).expect("serve server starts");
    let port = server.get_address().port();
    let valid_line = build_health_line(keys::SERVE_HTTP_VERSION);
    let valid_authorization = format!(
        "{}{}{}{}",
        keys::HTTP_AUTHORIZATION_HEADER,
        keys::COLON_SPACE,
        keys::HTTP_BEARER_PREFIX,
        test_keys::SERVE_TEST_READ_TOKEN
    );
    let other_authorization = format!(
        "{}{}{}{}",
        keys::HTTP_AUTHORIZATION_HEADER.to_ascii_uppercase(),
        keys::COLON_SPACE,
        keys::HTTP_BEARER_PREFIX,
        test_keys::OP_LOG_TEST_ACTOR
    );
    let header_orders = [
        [valid_authorization.clone(), other_authorization.clone()],
        [other_authorization, valid_authorization],
    ];
    for headers in header_orders {
        let request_text = build_raw_request_with_headers(&valid_line, &headers);
        assert_bad_request(port, &request_text);
    }
    server.stop().expect("serve server stops");
}

#[test]
fn slow_connection_does_not_block_other_requests() {
    let (_directory, mut state) = build_example_state();
    state.arguments.bind_address = test_keys::SERVE_TEST_EPHEMERAL_BIND_ADDRESS.to_string();
    let server = start_serve_server(state).expect("serve server starts");
    let port = server.get_address().port();
    let mut stalled = std::net::TcpStream::connect((test_keys::SERVE_TEST_LOOPBACK_HOST, port))
        .expect("stalled connection opens");
    let partial_head = format!(
        "{}{}",
        build_health_line(keys::SERVE_HTTP_VERSION),
        keys::SERVE_CRLF
    );
    stalled
        .write_all(partial_head.as_bytes())
        .expect("partial head writes");
    std::thread::sleep(std::time::Duration::from_millis(
        test_keys::SERVE_TEST_SLOW_CONNECTION_DELAY_MILLIS,
    ));

    let valid_text = exchange(
        port,
        &build_raw_request(&build_health_line(keys::SERVE_HTTP_VERSION), &[]),
    );
    assert_response_framing(&valid_text, keys::HTTP_OK_STATUS, keys::SERVE_REASON_OK);

    drop(stalled);
    server.stop().expect("serve server stops");
}

/// Sends one status GET and returns its decoded body.
fn serve_status_body(state: &ServeState) -> Value {
    let response = serve_get_read(state, keys::SERVE_STATUS_PATH);
    assert_eq!(response.status, keys::HTTP_OK_STATUS);
    read_json(&response)
}

/// Asserts the otti availability flag of one status body.
fn assert_otti_available(body: &Value, expected: bool) {
    assert_eq!(
        body.get(keys::SERVE_OTTI_AVAILABLE_KEY),
        Some(&Value::Bool(expected))
    );
}

/// Asserts the from and to references of one diff body.
fn assert_diff_references(body: &Value, from_sha: &str, to_sha: &str) {
    assert_eq!(
        body.get(keys::SERVE_FROM_KEY).and_then(Value::as_str),
        Some(from_sha)
    );
    assert_eq!(
        body.get(keys::SERVE_TO_KEY).and_then(Value::as_str),
        Some(to_sha)
    );
}

/// Returns the HEAD commit id of one repository.
fn get_head_sha(origin: &Path) -> String {
    common::run_git_command(
        origin,
        &[
            keys::GIT_REV_PARSE_ARG.to_string(),
            keys::GIT_HEAD_ARG.to_string(),
        ],
    )
}

/// Builds one graph node document for one public id and liveness state.
fn build_graph_node_document(public_id: String, state: &str) -> Value {
    let mut node = serde_json::Map::new();
    node.insert(
        test_keys::GRAPH_NODE_PUBLIC_ID_KEY.to_string(),
        Value::String(public_id),
    );
    node.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::GRAPH_NODE_KIND_CONTAINER.to_string()),
    );
    node.insert(
        test_keys::GRAPH_NODE_STATE_KEY.to_string(),
        Value::String(state.to_string()),
    );
    Value::Object(node)
}

/// Builds one graph node document for one declared target in one
/// liveness state, under the public id its containers run with:
/// workloads under their project name, ingress components under their
/// compose node name.
fn build_target_graph_node(target: &Value, state: &str) -> Value {
    let host_id = read_target_field(target, keys::HOST_KEY);
    match get_target_compose_node(target) {
        Some(node_name) => build_graph_node_document(
            format!("{}{}{}", host_id, keys::PATH_SEPARATOR, node_name),
            state,
        ),
        None => build_graph_node(&host_id, &read_target_field(target, keys::NAME_KEY), state),
    }
}

/// Returns the compose `project/service` node name of one declared
/// target, when the target is an ingress component with a known
/// compose node.
fn get_target_compose_node(target: &Value) -> Option<&'static str> {
    let kind = read_target_field(target, keys::KIND_KEY);
    let name = read_target_field(target, keys::NAME_KEY);
    match (kind.as_str(), name.as_str()) {
        (keys::TARGET_KIND_INGRESS, keys::VIA_TRAEFIK) => Some(keys::TRAEFIK_NODE),
        (keys::TARGET_KIND_INGRESS, keys::INGRESS_CADDY_COMPONENT) => Some(keys::CADDY_NODE),
        (keys::TARGET_KIND_INGRESS, keys::INGRESS_AUTHELIA_COMPONENT) => Some(keys::AUTHELIA_NODE),
        _ => None,
    }
}

/// Returns the declared ingress target of one component name.
fn find_ingress_target<'a>(targets: &'a [Value], name: &str) -> &'a Value {
    targets
        .iter()
        .find(|target| {
            read_target_field(target, keys::KIND_KEY) == keys::TARGET_KIND_INGRESS
                && read_target_field(target, keys::NAME_KEY) == name
        })
        .expect("ingress component is declared")
}

/// Builds the graph document of the ingress drift regression: the
/// traefik and authelia containers under their compose node names, plus
/// authelia's redis sibling in the same project. Returns the document
/// and the redis public id.
fn build_ingress_drift_document(traefik: &Value, authelia: &Value) -> (Value, String) {
    let authelia_project = keys::AUTHELIA_NODE
        .split(keys::PATH_SEPARATOR)
        .next()
        .expect("authelia node names a project");
    let redis_public_id = format!(
        "{}{}{}{}{}",
        read_target_field(authelia, keys::HOST_KEY),
        keys::PATH_SEPARATOR,
        authelia_project,
        keys::PATH_SEPARATOR,
        test_keys::SERVE_TEST_GRAPH_REDIS_SERVICE_NAME
    );
    let document = build_drift_graph_document(vec![
        build_target_graph_node(traefik, keys::GRAPH_NODE_STATE_ALIVE),
        build_target_graph_node(authelia, keys::GRAPH_NODE_STATE_ALIVE),
        build_graph_node_document(redis_public_id.clone(), keys::GRAPH_NODE_STATE_ALIVE),
    ]);
    (document, redis_public_id)
}

/// Builds one graph node document for one host, project and liveness state.
fn build_graph_node(host_id: &str, name: &str, state: &str) -> Value {
    build_graph_node_document(
        format!(
            "{}{}{}{}{}",
            host_id,
            keys::PATH_SEPARATOR,
            name,
            keys::PATH_SEPARATOR,
            test_keys::SERVE_TEST_GRAPH_SERVICE_NAME
        ),
        state,
    )
}

/// Serves one graph document on an ephemeral port; returns its base url
/// and the captured first request text.
fn spawn_graph_server(document: Value) -> (String, Arc<Mutex<String>>) {
    spawn_graph_server_text(document.to_string())
}

/// Reads one graph request text from a client stream.
fn read_graph_request_text(stream: &mut std::net::TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(
        test_keys::SERVE_TEST_IO_TIMEOUT_SECONDS,
    )));
    let mut received: Vec<u8> = Vec::new();
    let mut chunk = [0u8; test_keys::SERVE_TEST_GRAPH_BUFFER_BYTES];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read_count) => {
                received.extend_from_slice(&chunk[..read_count]);
                let text = String::from_utf8_lossy(&received).into_owned();
                let header_end = format!("{}{}", keys::SERVE_CRLF, keys::SERVE_CRLF);
                if text.contains(&header_end) {
                    break;
                }
            }
            Err(_error) => break,
        }
    }
    String::from_utf8_lossy(&received).into_owned()
}

/// Builds one complete graph HTTP response text for one body.
fn build_graph_response_text(body: &str) -> String {
    let mut head = String::new();
    head.push_str(keys::SERVE_HTTP_VERSION);
    head.push(' ');
    head.push_str(&keys::HTTP_OK_STATUS.to_string());
    head.push(' ');
    head.push_str(keys::SERVE_REASON_OK);
    head.push_str(keys::SERVE_CRLF);
    head.push_str(keys::HTTP_CONTENT_TYPE_HEADER);
    head.push_str(keys::COLON_SPACE);
    head.push_str(keys::OTTI_JSON_CONTENT_TYPE);
    head.push_str(keys::SERVE_CRLF);
    head.push_str(keys::SERVE_CONTENT_LENGTH_HEADER);
    head.push_str(keys::COLON_SPACE);
    head.push_str(&body.len().to_string());
    head.push_str(keys::SERVE_CRLF);
    head.push_str(keys::SERVE_CONNECTION_HEADER);
    head.push_str(keys::COLON_SPACE);
    head.push_str(keys::SERVE_CONNECTION_CLOSE_VALUE);
    head.push_str(keys::SERVE_CRLF);
    head.push_str(keys::SERVE_CRLF);
    head.push_str(body);
    head
}

/// Serves one raw graph body on an ephemeral port.
fn spawn_graph_server_text(body_text: String) -> (String, Arc<Mutex<String>>) {
    let listener = TcpListener::bind(test_keys::SERVE_TEST_EPHEMERAL_BIND_ADDRESS)
        .expect("graph listener binds");
    let address = listener.local_addr().expect("graph address reads");
    let captured = Arc::new(Mutex::new(String::new()));
    let captured_in_thread = Arc::clone(&captured);
    std::thread::spawn(move || {
        if let Ok((mut stream, _peer)) = listener.accept() {
            let received = read_graph_request_text(&mut stream);
            *captured_in_thread.lock().expect("capture locks") = received;
            let _ = stream.write_all(build_graph_response_text(&body_text).as_bytes());
        }
    });
    (
        format!("{}{}", test_keys::SERVE_TEST_HTTP_URL_PREFIX, address),
        captured,
    )
}

/// Repeating graph server whose thread is joined when it stops.
struct RepeatingGraphServer {
    /// Address the graph listener is bound to, with the assigned port.
    address: std::net::SocketAddr,
    /// Flag asking the graph loop to stop after its current connection.
    stop: Arc<AtomicBool>,
    /// Thread running the graph loop, taken when it is joined.
    handle: Option<std::thread::JoinHandle<()>>,
}

impl RepeatingGraphServer {
    /// Returns the base url of the graph server.
    fn get_url(&self) -> String {
        format!("{}{}", test_keys::SERVE_TEST_HTTP_URL_PREFIX, self.address)
    }

    /// Asks the graph loop to stop and joins its thread.
    fn stop(mut self) {
        self.shutdown_graph_server();
    }

    /// Signals stop and joins the graph thread when it is still
    /// running. The loop polls the flag between accepts, so shutdown
    /// needs no wakeup connection.
    fn shutdown_graph_server(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _joined = handle.join();
        }
    }
}

impl Drop for RepeatingGraphServer {
    /// Joins the graph thread so a dropped server never leaks it.
    fn drop(&mut self) {
        if self.handle.is_some() {
            self.shutdown_graph_server();
        }
    }
}

/// Serves one graph document on every connection of an ephemeral port.
fn spawn_repeating_graph_server(document: Value) -> RepeatingGraphServer {
    let listener = TcpListener::bind(test_keys::SERVE_TEST_EPHEMERAL_BIND_ADDRESS)
        .expect("graph listener binds");
    let address = listener.local_addr().expect("graph address reads");
    let body_text = document.to_string();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    listener
        .set_nonblocking(true)
        .expect("graph listener nonblocking");
    let handle = std::thread::spawn(move || {
        loop {
            if thread_stop.load(Ordering::SeqCst) {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _peer)) => {
                    stream
                        .set_nonblocking(false)
                        .expect("graph stream blocking");
                    let _received = read_graph_request_text(&mut stream);
                    let _ = stream.write_all(build_graph_response_text(&body_text).as_bytes());
                }
                Err(_error) => std::thread::sleep(std::time::Duration::from_millis(
                    test_keys::SERVE_TEST_RETRY_DELAY_MILLIS,
                )),
            }
        }
    });
    RepeatingGraphServer {
        address,
        stop,
        handle: Some(handle),
    }
}

/// Reads one string field of one topology target document.
fn read_target_field(target: &Value, key: &str) -> String {
    target
        .get(key)
        .and_then(Value::as_str)
        .expect("target field present")
        .to_string()
}

/// Returns the `kind:name` label of one topology target document.
fn build_target_label(target: &Value) -> String {
    format!(
        "{}:{}",
        read_target_field(target, keys::KIND_KEY),
        read_target_field(target, keys::NAME_KEY)
    )
}

#[test]
fn status_without_otti_reports_declared_applied_pending_orphaned() {
    let (_directory, state) = build_example_state();
    let declared = read_string_array(&serve_status_body(&state), keys::SERVE_DECLARED_KEY);
    assert!(!declared.is_empty(), "declared targets listed");
    let applied_label = declared[0].clone();
    state
        .applied_labels
        .lock()
        .expect("applied labels lock")
        .insert(applied_label.clone());
    state
        .applied_labels
        .lock()
        .expect("applied labels lock")
        .insert(test_keys::SERVE_TEST_ORPHAN_LABEL.to_string());

    let body = serve_status_body(&state);
    assert_eq!(read_string_array(&body, keys::SERVE_DECLARED_KEY), declared);
    let mut expected_applied = vec![
        applied_label.clone(),
        test_keys::SERVE_TEST_ORPHAN_LABEL.to_string(),
    ];
    expected_applied.sort();
    assert_eq!(
        read_string_array(&body, keys::SERVE_APPLIED_KEY),
        expected_applied
    );
    let expected_pending: Vec<String> = declared
        .iter()
        .filter(|label| *label != &applied_label)
        .cloned()
        .collect();
    assert_eq!(
        read_string_array(&body, keys::SERVE_PENDING_KEY),
        expected_pending
    );
    assert_eq!(
        read_string_array(&body, keys::SERVE_ORPHANED_KEY),
        [test_keys::SERVE_TEST_ORPHAN_LABEL]
    );
    assert_eq!(
        read_string_array(&body, keys::SERVE_ALIVE_KEY),
        Vec::<String>::new()
    );
    assert_eq!(
        read_string_array(&body, keys::SERVE_STOPPED_KEY),
        Vec::<String>::new()
    );
    assert_otti_available(&body, false);
}

#[test]
fn status_with_graph_marks_alive_and_stopped_targets() {
    let (_directory, mut state) = build_example_state();
    let targets = read_targets(&serve_get_read(&state, keys::SERVE_TOPOLOGY_PATH));
    assert!(targets.len() >= 2, "at least two declared targets");
    let alive_target = &targets[0];
    let stopped_target = &targets[1];
    let two_segment = build_graph_node_document(
        format!(
            "{}{}{}",
            read_target_field(stopped_target, keys::HOST_KEY),
            keys::PATH_SEPARATOR,
            read_target_field(stopped_target, keys::NAME_KEY)
        ),
        keys::GRAPH_NODE_STATE_ALIVE,
    );
    let mut document = serde_json::Map::new();
    document.insert(
        test_keys::GRAPH_REVISION_KEY.to_string(),
        Value::String(test_keys::SERVE_TEST_GRAPH_REVISION.to_string()),
    );
    document.insert(
        test_keys::GRAPH_NODES_KEY.to_string(),
        Value::Array(vec![
            build_target_graph_node(alive_target, keys::GRAPH_NODE_STATE_ALIVE),
            build_target_graph_node(stopped_target, keys::GRAPH_NODE_STATE_STOPPED),
            build_graph_node(
                &read_target_field(alive_target, keys::HOST_KEY),
                test_keys::SERVE_TEST_GRAPH_OTHER_PROJECT,
                keys::GRAPH_NODE_STATE_ALIVE,
            ),
            two_segment,
        ]),
    );
    let (server_url, captured) = spawn_graph_server(Value::Object(document));
    state.arguments.otti_server = Some(server_url);
    state.arguments.otti_read_token = test_keys::SERVE_TEST_OTTI_READ_TOKEN.to_string();

    let body = serve_status_body(&state);
    assert_eq!(
        read_string_array(&body, keys::SERVE_ALIVE_KEY),
        [build_target_label(alive_target)]
    );
    assert_eq!(
        read_string_array(&body, keys::SERVE_STOPPED_KEY),
        [build_target_label(stopped_target)]
    );
    assert_otti_available(&body, true);
    let request_text = captured.lock().expect("capture locks").clone();
    let expected_target = format!(
        "{}{}{}",
        keys::HTTP_METHOD_GET,
        keys::DIFF_LINE_PREFIX_SPACE,
        keys::OTTI_GRAPH_PATH
    );
    assert!(
        request_text.contains(&expected_target),
        "graph requested: {request_text}"
    );
    let expected_authorization = format!(
        "{}{}{}{}",
        keys::HTTP_AUTHORIZATION_HEADER.to_ascii_lowercase(),
        keys::COLON_SPACE,
        keys::HTTP_BEARER_PREFIX,
        test_keys::SERVE_TEST_OTTI_READ_TOKEN
    );
    assert!(
        request_text.contains(&expected_authorization),
        "read token presented: {request_text}"
    );
}

#[test]
fn status_with_unreachable_otti_reports_unavailable() {
    let (_directory, mut state) = build_example_state();
    state.arguments.otti_server = Some(test_keys::SERVE_TEST_UNREACHABLE_OTTI_URL.to_string());
    state.arguments.otti_read_token = test_keys::SERVE_TEST_OTTI_READ_TOKEN.to_string();

    let body = serve_status_body(&state);
    assert!(!read_string_array(&body, keys::SERVE_DECLARED_KEY).is_empty());
    assert_otti_available(&body, false);
}

#[test]
fn status_with_malformed_graph_reports_unavailable() {
    let (_directory, mut state) = build_example_state();
    let (server_url, _captured) =
        spawn_graph_server_text(test_keys::SERVE_TEST_MALFORMED_GRAPH_BODY.to_string());
    state.arguments.otti_server = Some(server_url);
    state.arguments.otti_read_token = test_keys::SERVE_TEST_OTTI_READ_TOKEN.to_string();

    let body = serve_status_body(&state);
    assert!(!read_string_array(&body, keys::SERVE_DECLARED_KEY).is_empty());
    assert_otti_available(&body, false);
    assert_eq!(
        read_string_array(&body, keys::SERVE_ALIVE_KEY),
        Vec::<String>::new()
    );
}

/// Edits the second commit of one diff origin by replacing one host address.
fn edit_host_address(origin: &Path) {
    let hosts_path = origin
        .join(keys::SERVE_CONFIG_DIRECTORY_NAME)
        .join(keys::HOSTS_FILE);
    let hosts_text = std::fs::read_to_string(&hosts_path).expect("hosts file reads");
    assert!(
        hosts_text.contains(test_keys::SERVE_TEST_HOST_ADDRESS_BEFORE),
        "host address present before edit"
    );
    std::fs::write(
        &hosts_path,
        hosts_text.replace(
            test_keys::SERVE_TEST_HOST_ADDRESS_BEFORE,
            test_keys::SERVE_TEST_HOST_ADDRESS_AFTER,
        ),
    )
    .expect("hosts file writes");
}

/// Edits the second commit of one diff origin by breaking its instance document.
fn break_instance_config(origin: &Path) {
    let instance_path = origin
        .join(keys::SERVE_CONFIG_DIRECTORY_NAME)
        .join(keys::INSTANCE_FILE);
    std::fs::write(&instance_path, test_keys::SERVE_TEST_BROKEN_INSTANCE_TEXT)
        .expect("instance file writes");
}

/// Builds one origin repository with two commits; the second commit is
/// produced by the given edit applied to the repository root.
fn build_diff_origin(edit_second_commit: fn(&Path)) -> (tempfile::TempDir, String, String) {
    let origin_root = tempfile::tempdir().expect("tempdir");
    let origin = origin_root.path();
    common::copy_directory(
        &common::constant::fixture_directory(test_keys::EXAMPLE_CONFIG_NAME),
        &origin.join(keys::SERVE_CONFIG_DIRECTORY_NAME),
    );
    common::copy_directory(
        &common::constant::fixture_directory(test_keys::REPOSITORY_EXAMPLE_NAME)
            .join(test_keys::SERVE_TEST_PLATFORM_DIRECTORY_NAME),
        &origin.join(test_keys::SERVE_TEST_PLATFORM_DIRECTORY_NAME),
    );
    common::run_git_command(
        origin,
        &[
            test_keys::GIT_INIT_ARG.to_string(),
            test_keys::GIT_INIT_BRANCH_FLAG.to_string(),
            keys::SERVE_DEFAULT_REFERENCE.to_string(),
        ],
    );
    common::commit_all_changes(origin, test_keys::GIT_SYNC_TEST_FIRST_CONTENT);
    let first_sha = get_head_sha(origin);
    edit_second_commit(origin);
    common::commit_all_changes(origin, test_keys::GIT_SYNC_TEST_SECOND_CONTENT);
    let second_sha = get_head_sha(origin);
    assert_ne!(first_sha, second_sha);
    (origin_root, first_sha, second_sha)
}

/// Builds one serve state cloning the given origin repository.
fn build_diff_state(origin: &Path, state_root: &Path) -> ServeState {
    build_serve_state_for_origin(origin, state_root)
}

#[test]
fn diff_between_references_reports_changed_files_and_unified_diff() {
    let (origin_root, first_sha, second_sha) = build_diff_origin(edit_host_address);
    let origin = origin_root.path();
    let state_root = tempfile::tempdir().expect("tempdir");
    let state = build_diff_state(origin, state_root.path());

    let query = build_query(&[
        (keys::SERVE_FROM_KEY, first_sha.as_str()),
        (keys::SERVE_TO_KEY, second_sha.as_str()),
    ]);
    let response = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &query);
    assert_eq!(response.status, keys::HTTP_OK_STATUS);
    let body = read_json(&response);
    assert_diff_references(&body, &first_sha, &second_sha);
    let changed_files = read_string_array(&body, keys::SERVE_CHANGED_FILES_KEY);
    assert!(
        changed_files.contains(&keys::OUTPUT_SSH_CONFIG.to_string()),
        "ssh config changed: {changed_files:?}"
    );
    let mut sorted_changed = changed_files.clone();
    sorted_changed.sort();
    assert_eq!(changed_files, sorted_changed, "changed files sorted");
    let diff_text = body
        .get(keys::SERVE_DIFF_KEY)
        .and_then(Value::as_str)
        .expect("diff text present");
    assert!(
        diff_text.lines().any(|line| line.starts_with('-')
            && line.contains(test_keys::SERVE_TEST_HOST_ADDRESS_BEFORE)),
        "removed address in diff: {diff_text}"
    );
    assert!(
        diff_text
            .lines()
            .any(|line| line.starts_with('+')
                && line.contains(test_keys::SERVE_TEST_HOST_ADDRESS_AFTER)),
        "added address in diff: {diff_text}"
    );

    let encoded_query = build_query(&[
        (
            keys::SERVE_FROM_KEY,
            test_keys::SERVE_TEST_ENCODED_PARENT_REFERENCE,
        ),
        (keys::SERVE_TO_KEY, keys::GIT_HEAD_ARG),
    ]);
    let encoded_response = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &encoded_query);
    assert_eq!(encoded_response.status, keys::HTTP_OK_STATUS);
    let encoded_body = read_json(&encoded_response);
    assert_diff_references(&encoded_body, &first_sha, &second_sha);

    let missing = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &BTreeMap::new());
    assert_error_response(
        &missing,
        keys::HTTP_ERROR_STATUS_MINIMUM,
        keys::SERVE_DIFF_PARAMETERS_MESSAGE,
    );
    let unknown_query = build_query(&[
        (
            keys::SERVE_FROM_KEY,
            test_keys::GIT_SYNC_TEST_UNKNOWN_REFERENCE,
        ),
        (keys::SERVE_TO_KEY, keys::GIT_HEAD_ARG),
    ]);
    let unknown = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &unknown_query);
    assert_eq!(unknown.status, keys::HTTP_ERROR_STATUS_MINIMUM);
    let unknown_body = read_json(&unknown);
    let unknown_error = unknown_body
        .get(keys::ERROR_KEY)
        .and_then(Value::as_str)
        .expect("error message present");
    assert!(
        unknown_error.contains("cannot resolve reference"),
        "unknown reference reported: {unknown_error}"
    );

    let double_encoded_query = build_query(&[
        (
            keys::SERVE_FROM_KEY,
            test_keys::SERVE_TEST_DOUBLE_ENCODED_PARENT_REFERENCE,
        ),
        (keys::SERVE_TO_KEY, keys::GIT_HEAD_ARG),
    ]);
    let double_encoded = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &double_encoded_query);
    assert_eq!(double_encoded.status, keys::HTTP_ERROR_STATUS_MINIMUM);

    let checkout = state
        .arguments
        .state_directory
        .join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME)
        .join(&first_sha);
    let stale_path = checkout.join(test_keys::GIT_SYNC_TEST_STALE_NAME);
    std::fs::write(&stale_path, test_keys::SERVE_TEST_STALE_CHECKOUT_CONTENT)
        .expect("stale file writes");
    let tracked_path = checkout
        .join(keys::SERVE_CONFIG_DIRECTORY_NAME)
        .join(keys::HOSTS_FILE);
    let tracked_text = std::fs::read_to_string(&tracked_path).expect("tracked file reads");
    std::fs::write(
        &tracked_path,
        format!(
            "{}{}",
            tracked_text,
            test_keys::SERVE_TEST_STALE_CHECKOUT_CONTENT
        ),
    )
    .expect("tracked file writes");
    let repeated = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &query);
    assert_eq!(repeated.status, keys::HTTP_OK_STATUS);
    assert_diff_references(&read_json(&repeated), &first_sha, &second_sha);
    assert!(!stale_path.exists(), "dirty checkout replaced before reuse");
}

#[test]
fn diff_prunes_stale_checkouts_and_keeps_the_served_commit() {
    let (origin_root, first_sha, second_sha) = build_diff_origin(edit_host_address);
    let origin = origin_root.path();
    let state_root = tempfile::tempdir().expect("tempdir");
    let state = build_diff_state(origin, state_root.path());
    let checkouts_root = state_root.path().join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME);
    let first_checkout = checkouts_root.join(&first_sha);
    let second_checkout = checkouts_root.join(&second_sha);
    let first_query = build_query(&[
        (keys::SERVE_FROM_KEY, first_sha.as_str()),
        (keys::SERVE_TO_KEY, second_sha.as_str()),
    ]);
    let first_response = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &first_query);
    assert_eq!(first_response.status, keys::HTTP_OK_STATUS);
    assert!(first_checkout.exists(), "first diff checkout created");
    assert!(second_checkout.exists(), "served checkout kept");

    let repeated_query = build_query(&[
        (keys::SERVE_FROM_KEY, second_sha.as_str()),
        (keys::SERVE_TO_KEY, second_sha.as_str()),
    ]);
    let repeated_response = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &repeated_query);
    assert_eq!(repeated_response.status, keys::HTTP_OK_STATUS);
    assert!(!first_checkout.exists(), "stale diff checkout pruned");
    assert!(
        second_checkout.exists(),
        "served commit checkout kept after prune"
    );
}

#[test]
fn diff_with_broken_instance_reports_bad_request() {
    let (origin_root, first_sha, second_sha) = build_diff_origin(break_instance_config);
    let origin = origin_root.path();
    let state_root = tempfile::tempdir().expect("tempdir");
    let state = build_serve_state_for_origin_reference(origin, state_root.path(), &first_sha);
    let query = build_query(&[
        (keys::SERVE_FROM_KEY, first_sha.as_str()),
        (keys::SERVE_TO_KEY, second_sha.as_str()),
    ]);

    let response = serve_get_with_query(&state, keys::SERVE_DIFF_PATH, &query);
    assert_eq!(response.status, keys::HTTP_ERROR_STATUS_MINIMUM);
    let body = read_json(&response);
    let message = body
        .get(keys::ERROR_KEY)
        .and_then(Value::as_str)
        .expect("error message present");
    assert!(!message.is_empty(), "render failure reported");
}

/// Dispatches recorded by one fake apply dispatcher.
type FakeApplyRecorded = Arc<Mutex<Vec<(String, String, WorkflowInputs)>>>;

/// A workflow dispatcher scripting run statuses without a git host.
struct FakeApplyDispatcher {
    /// Dispatches received, as workflow, reference and inputs.
    recorded: FakeApplyRecorded,
    /// Run statuses replayed by polling; running when exhausted.
    statuses: Arc<Mutex<VecDeque<WorkflowRunStatus>>>,
    /// Dispatch failure text, when the dispatcher always fails.
    dispatch_error: Option<String>,
}

impl WorkflowDispatcher for FakeApplyDispatcher {
    fn dispatch(
        &self,
        workflow: &str,
        reference: &str,
        inputs: &WorkflowInputs,
    ) -> Result<WorkflowRun, WorkflowError> {
        self.recorded.lock().expect("recorded lock").push((
            workflow.to_string(),
            reference.to_string(),
            inputs.clone(),
        ));
        match &self.dispatch_error {
            Some(message) => Err(WorkflowError::new(message.clone())),
            None => Ok(WorkflowRun {
                id: test_keys::SERVE_TEST_APPLY_RUN_ID.to_string(),
            }),
        }
    }

    fn get_run_status(&self, _run: &WorkflowRun) -> Result<WorkflowRunStatus, WorkflowError> {
        Ok(self
            .statuses
            .lock()
            .expect("statuses lock")
            .pop_front()
            .unwrap_or(WorkflowRunStatus::Running))
    }
}

/// Builds an apply state with a fake dispatcher and a deploy workflow.
fn build_apply_state(
    statuses: Vec<WorkflowRunStatus>,
    dispatch_error: Option<String>,
) -> (tempfile::TempDir, ServeState, FakeApplyRecorded) {
    let (directory, mut state) = build_example_state();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let dispatcher: Arc<dyn WorkflowDispatcher + Send + Sync> = Arc::new(FakeApplyDispatcher {
        recorded: Arc::clone(&recorded),
        statuses: Arc::new(Mutex::new(VecDeque::from(statuses))),
        dispatch_error,
    });
    state.dispatcher = Some(dispatcher);
    state.arguments.workflow = Some(test_keys::WORKFLOW_TEST_WORKFLOW_NAME.to_string());
    (directory, state, recorded)
}

/// Gate state shared between one gated dispatcher and its test.
struct GatedApplyGate {
    /// Whether the poll reached the dispatcher.
    entered: bool,
    /// Whether the test released the poll.
    released: bool,
}

/// A dispatcher whose poll waits at a gate the test releases.
struct GatedApplyDispatcher {
    /// Gate shared with the test.
    gate: Arc<(Mutex<GatedApplyGate>, Condvar)>,
    /// Status replayed once the gate is released.
    status: WorkflowRunStatus,
}

impl WorkflowDispatcher for GatedApplyDispatcher {
    fn dispatch(
        &self,
        _workflow: &str,
        _reference: &str,
        _inputs: &WorkflowInputs,
    ) -> Result<WorkflowRun, WorkflowError> {
        Ok(WorkflowRun {
            id: test_keys::SERVE_TEST_APPLY_RUN_ID.to_string(),
        })
    }

    fn get_run_status(&self, _run: &WorkflowRun) -> Result<WorkflowRunStatus, WorkflowError> {
        let (lock, released_signal) = &*self.gate;
        let mut gate = lock.lock().expect("gate lock");
        gate.entered = true;
        released_signal.notify_all();
        while !gate.released {
            gate = released_signal.wait(gate).expect("gate lock");
        }
        Ok(self.status)
    }
}

/// Builds an apply state whose poll blocks at a releasable gate.
fn build_gated_apply_state(
    status: WorkflowRunStatus,
) -> (
    tempfile::TempDir,
    ServeState,
    Arc<(Mutex<GatedApplyGate>, Condvar)>,
) {
    let (directory, mut state) = build_example_state();
    let gate = Arc::new((
        Mutex::new(GatedApplyGate {
            entered: false,
            released: false,
        }),
        Condvar::new(),
    ));
    let dispatcher: Arc<dyn WorkflowDispatcher + Send + Sync> = Arc::new(GatedApplyDispatcher {
        gate: Arc::clone(&gate),
        status,
    });
    state.dispatcher = Some(dispatcher);
    state.arguments.workflow = Some(test_keys::WORKFLOW_TEST_WORKFLOW_NAME.to_string());
    (directory, state, gate)
}

/// Releases one gated poll to its scripted status.
fn release_gated_apply(gate: &Arc<(Mutex<GatedApplyGate>, Condvar)>) {
    let (lock, released_signal) = &**gate;
    let mut state = lock.lock().expect("gate lock");
    state.released = true;
    released_signal.notify_all();
}

/// Waits until the gated poll reached the gate.
fn wait_for_gated_apply_entered(gate: &Arc<(Mutex<GatedApplyGate>, Condvar)>) {
    for _attempt in 0..test_keys::SERVE_TEST_APPLY_WAIT_ATTEMPTS {
        if gate.0.lock().expect("gate lock").entered {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(
            test_keys::SERVE_TEST_APPLY_WAIT_DELAY_MILLIS,
        ));
    }
    panic!("gated poll entered");
}

/// Waits until no apply execution owns the apply slot.
fn wait_for_apply_slot_free(state: &ServeState) {
    for _attempt in 0..test_keys::SERVE_TEST_APPLY_WAIT_ATTEMPTS {
        if !*state.apply_in_progress.lock().expect("apply lock") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(
            test_keys::SERVE_TEST_APPLY_WAIT_DELAY_MILLIS,
        ));
    }
    panic!("apply slot freed");
}

/// Sends one apply POST with a JSON body and returns status and body.
fn serve_apply(state: &ServeState, body: &Value, token: &str) -> (u16, Value) {
    let response = handle_request(
        state,
        &build_request_with_query_and_body(
            keys::HTTP_METHOD_POST,
            keys::SERVE_APPLY_PATH,
            Some(token),
            BTreeMap::new(),
            serde_json::to_vec(body).expect("apply body serializes"),
        ),
    );
    (
        response.status,
        serde_json::from_slice(&response.body).expect("apply response parses"),
    )
}

/// Previews a plan and returns its digest and target labels.
fn preview_apply_plan(state: &ServeState, body: &Value) -> (String, Vec<String>) {
    let (status, response) = serve_apply(state, body, test_keys::SERVE_TEST_WRITE_TOKEN);
    assert_eq!(status, keys::HTTP_OK_STATUS);
    let plan_id = response
        .get(keys::OP_LOG_PLAN_ID_KEY)
        .and_then(Value::as_str)
        .expect("preview plan id")
        .to_string();
    let targets = read_string_array(&response, keys::TARGETS_KEY);
    (plan_id, targets)
}

/// Executes one previewed plan with an optional data disposition.
fn execute_apply_plan(
    state: &ServeState,
    plan_id: &str,
    disposition: Option<&str>,
) -> (u16, Value) {
    let mut body = Map::new();
    body.insert(
        keys::OP_LOG_PLAN_ID_KEY.to_string(),
        Value::String(plan_id.to_string()),
    );
    if let Some(disposition) = disposition {
        body.insert(
            keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY.to_string(),
            Value::String(disposition.to_string()),
        );
    }
    serve_apply(
        state,
        &Value::Object(body),
        test_keys::SERVE_TEST_WRITE_TOKEN,
    )
}

/// Executes one previewed plan carrying the same selection object.
fn execute_apply_plan_with_selection(
    state: &ServeState,
    plan_id: &str,
    selection: &Value,
) -> (u16, Value) {
    let mut body = Map::new();
    body.insert(keys::SERVE_SELECTION_KEY.to_string(), selection.clone());
    body.insert(
        keys::OP_LOG_PLAN_ID_KEY.to_string(),
        Value::String(plan_id.to_string()),
    );
    serve_apply(
        state,
        &Value::Object(body),
        test_keys::SERVE_TEST_WRITE_TOKEN,
    )
}

/// Reads the result words recorded in the state op log, in order.
fn read_apply_results(state: &ServeState) -> Vec<String> {
    state
        .op_log
        .read_entries()
        .expect("op log reads")
        .iter()
        .map(|entry| entry.record.result.clone())
        .collect()
}

/// Polls the op log until the apply outcome is recorded.
fn wait_for_apply_results(state: &ServeState) -> Vec<String> {
    for _attempt in 0..test_keys::SERVE_TEST_APPLY_WAIT_ATTEMPTS {
        let results = read_apply_results(state);
        if let Some(last) = results.last() {
            match last.as_str() {
                keys::SERVE_RESULT_SUCCEEDED | keys::SERVE_RESULT_FAILED => {
                    wait_for_apply_slot_free(state);
                    return results;
                }
                _other => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(
            test_keys::SERVE_TEST_APPLY_WAIT_DELAY_MILLIS,
        ));
    }
    read_apply_results(state)
}

/// Reads the applied labels recorded in the state, sorted.
fn read_applied_labels(state: &ServeState) -> Vec<String> {
    state
        .applied_labels
        .lock()
        .expect("applied labels lock")
        .iter()
        .cloned()
        .collect()
}

#[test]
fn apply_preview_returns_plan_without_dispatching() {
    let (_directory, state, recorded) = build_apply_state(Vec::new(), None);

    let (status, body) = serve_apply(&state, &json!({}), test_keys::SERVE_TEST_WRITE_TOKEN);
    assert_eq!(status, keys::HTTP_OK_STATUS);
    let plan_id = body
        .get(keys::OP_LOG_PLAN_ID_KEY)
        .and_then(Value::as_str)
        .expect("preview plan id");
    assert_eq!(plan_id.len(), 64);
    assert!(
        !read_string_array(&body, keys::TARGETS_KEY).is_empty(),
        "preview targets listed"
    );
    assert!(read_string_array(&body, keys::SERVE_REMOVALS_KEY).is_empty());
    assert_eq!(
        body.get(keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY),
        Some(&Value::Null)
    );
    assert_eq!(
        body.get(keys::OP_LOG_REFERENCE_KEY).and_then(Value::as_str),
        Some(test_keys::OP_LOG_TEST_REFERENCE)
    );
    assert!(recorded.lock().expect("recorded lock").is_empty());
    assert!(read_apply_results(&state).is_empty());
}

#[test]
fn apply_execute_dispatches_and_records_the_outcome() {
    let (_directory, state, recorded) = build_apply_state(
        vec![WorkflowRunStatus::Running, WorkflowRunStatus::Succeeded],
        None,
    );
    let selection = json!({
        keys::SERVE_APPLY_ALL_WORKLOADS_KEY: true,
        keys::SERVE_APPLY_EXCLUDE_PROJECTS_KEY: [
            test_keys::WORKFLOW_TEST_EXCLUDED_PROJECT,
        ],
        keys::SCOPE_FLAG: keys::SCOPE_WORKLOADS,
        keys::SERVE_APPLY_INCLUDE_MANUAL_KEY: true,
    });
    let (plan_id, targets) =
        preview_apply_plan(&state, &json!({ keys::SERVE_SELECTION_KEY: selection }));

    let (status, body) = execute_apply_plan_with_selection(&state, &plan_id, &selection);
    assert_eq!(status, keys::HTTP_ACCEPTED_STATUS);
    assert_eq!(
        body.get(keys::SERVE_RUN_ID_KEY).and_then(Value::as_str),
        Some(test_keys::SERVE_TEST_APPLY_RUN_ID)
    );

    let recorded = recorded.lock().expect("recorded lock");
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].0, test_keys::WORKFLOW_TEST_WORKFLOW_NAME);
    assert_eq!(recorded[0].1, test_keys::OP_LOG_TEST_REFERENCE);
    assert_eq!(recorded[0].2.plan_id, plan_id);
    assert_eq!(
        recorded[0].2.base_reference,
        test_keys::OP_LOG_TEST_REFERENCE
    );
    assert_eq!(recorded[0].2.actor, keys::OTTI_DEFAULT_ACTOR);
    assert!(!recorded[0].2.dry_run);
    assert!(recorded[0].2.selection.all_workloads);
    assert_eq!(
        recorded[0].2.selection.exclude_projects,
        vec![test_keys::WORKFLOW_TEST_EXCLUDED_PROJECT.to_string()]
    );
    assert_eq!(
        recorded[0].2.selection.scope,
        Some(keys::SCOPE_WORKLOADS.to_string())
    );
    assert!(recorded[0].2.selection.include_manual);
    assert_eq!(recorded[0].2.data_disposition, None);
    drop(recorded);

    assert_eq!(
        wait_for_apply_results(&state),
        vec![
            keys::SERVE_RESULT_ACCEPTED,
            keys::SERVE_RESULT_DISPATCHED,
            keys::SERVE_RESULT_SUCCEEDED
        ]
    );
    let mut expected_applied = targets.clone();
    expected_applied.sort();
    assert_eq!(read_applied_labels(&state), expected_applied);

    let entries = state.op_log.read_entries().expect("op log reads");
    for entry in &entries {
        assert_eq!(entry.record.operation, keys::APPLY_COMMAND);
        assert_eq!(entry.record.plan_id.as_deref(), Some(plan_id.as_str()));
        assert_eq!(entry.record.timestamp.len(), 20);
        assert!(
            entry
                .record
                .timestamp
                .ends_with(keys::SERVE_TIMESTAMP_UTC_SUFFIX)
        );
        assert!(
            entry
                .record
                .timestamp
                .contains(keys::SERVE_TIMESTAMP_DATE_TIME_SEPARATOR)
        );
    }
}

#[test]
fn apply_execute_with_a_stale_plan_id_conflicts() {
    let (_directory, state, recorded) = build_apply_state(Vec::new(), None);
    let (plan_id, _targets) = preview_apply_plan(&state, &json!({}));

    let (status, body) =
        execute_apply_plan(&state, test_keys::SERVE_TEST_APPLY_STALE_PLAN_ID, None);
    assert_eq!(status, keys::HTTP_CONFLICT_STATUS);
    let error = body
        .get(keys::ERROR_KEY)
        .and_then(Value::as_str)
        .expect("conflict error");
    assert!(error.contains(&plan_id), "expected plan reported: {error}");
    assert!(
        error.contains(test_keys::SERVE_TEST_APPLY_STALE_PLAN_ID),
        "presented plan reported: {error}"
    );
    assert!(recorded.lock().expect("recorded lock").is_empty());
    assert!(read_apply_results(&state).is_empty());
}

#[test]
fn apply_requires_the_write_scope() {
    let (_directory, state, recorded) = build_apply_state(Vec::new(), None);
    let (plan_id, _targets) = preview_apply_plan(&state, &json!({}));

    let (preview_status, preview_body) =
        serve_apply(&state, &json!({}), test_keys::SERVE_TEST_READ_TOKEN);
    assert_eq!(preview_status, keys::SERVE_HTTP_UNAUTHORIZED);
    assert_eq!(
        preview_body.get(keys::ERROR_KEY).and_then(Value::as_str),
        Some(keys::SERVE_UNAUTHORIZED_MESSAGE)
    );

    let mut body = Map::new();
    body.insert(
        keys::OP_LOG_PLAN_ID_KEY.to_string(),
        Value::String(plan_id.clone()),
    );
    let (execute_status, _execute_body) = serve_apply(
        &state,
        &Value::Object(body),
        test_keys::SERVE_TEST_READ_TOKEN,
    );
    assert_eq!(execute_status, keys::SERVE_HTTP_UNAUTHORIZED);
    assert!(recorded.lock().expect("recorded lock").is_empty());
}

#[test]
fn apply_with_removals_requires_a_data_disposition_decision() {
    let (_directory, state, recorded) = build_apply_state(vec![WorkflowRunStatus::Succeeded], None);
    state
        .applied_labels
        .lock()
        .expect("applied labels lock")
        .insert(test_keys::SERVE_TEST_ORPHAN_LABEL.to_string());
    state
        .applied_labels
        .lock()
        .expect("applied labels lock")
        .insert(test_keys::SERVE_TEST_ORPHAN_INGRESS_LABEL.to_string());

    let (status, body) = serve_apply(&state, &json!({}), test_keys::SERVE_TEST_WRITE_TOKEN);
    assert_eq!(status, keys::HTTP_UNPROCESSABLE_ENTITY_STATUS);
    assert_eq!(
        body.get(keys::ERROR_KEY).and_then(Value::as_str),
        Some(keys::SERVE_DECISION_REQUIRED_CODE)
    );
    assert_eq!(
        body.get(keys::SERVE_DECISION_KEY).and_then(Value::as_str),
        Some(keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY)
    );
    assert!(
        read_string_array(&body, keys::SERVE_REMOVALS_KEY)
            .contains(&test_keys::SERVE_TEST_ORPHAN_LABEL.to_string())
    );

    let purge_body = json!({
        keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY: keys::PURGE_VALUE,
    });
    let (plan_id, targets) = preview_apply_plan(&state, &purge_body);
    let (execute_status, _execute_body) =
        execute_apply_plan(&state, &plan_id, Some(keys::PURGE_VALUE));
    assert_eq!(execute_status, keys::HTTP_ACCEPTED_STATUS);
    assert_eq!(
        wait_for_apply_results(&state),
        vec![
            keys::SERVE_RESULT_ACCEPTED,
            keys::SERVE_RESULT_DISPATCHED,
            keys::SERVE_RESULT_SUCCEEDED
        ]
    );
    let recorded = recorded.lock().expect("recorded lock");
    assert_eq!(recorded[0].2.data_disposition, Some(DataDisposition::Purge));
    assert_eq!(
        recorded[0].2.removals,
        vec![test_keys::SERVE_TEST_ORPHAN_PROJECT.to_string()]
    );
    drop(recorded);

    let mut expected_applied = targets.clone();
    expected_applied.sort();
    assert_eq!(read_applied_labels(&state), expected_applied);
}

#[test]
fn apply_without_dispatcher_or_workflow_is_unavailable() {
    let (_directory, mut state, _recorded) = build_apply_state(Vec::new(), None);
    state.dispatcher = None;
    let (plan_id, _targets) = preview_apply_plan(&state, &json!({}));
    let (status, body) = execute_apply_plan(&state, &plan_id, None);
    assert_eq!(status, keys::HTTP_SERVICE_UNAVAILABLE_STATUS);
    assert_eq!(
        body.get(keys::ERROR_KEY).and_then(Value::as_str),
        Some(keys::SERVE_APPLY_DISPATCHER_MISSING_MESSAGE)
    );

    let (_directory, mut state, _recorded) = build_apply_state(Vec::new(), None);
    state.arguments.workflow = None;
    let (plan_id, _targets) = preview_apply_plan(&state, &json!({}));
    let (status, body) = execute_apply_plan(&state, &plan_id, None);
    assert_eq!(status, keys::HTTP_SERVICE_UNAVAILABLE_STATUS);
    assert_eq!(
        body.get(keys::ERROR_KEY).and_then(Value::as_str),
        Some(keys::SERVE_APPLY_WORKFLOW_MISSING_MESSAGE)
    );
}

#[test]
fn apply_dispatch_failure_reports_bad_gateway_and_a_failed_record() {
    let (_directory, state, _recorded) = build_apply_state(
        Vec::new(),
        Some(test_keys::SERVE_TEST_APPLY_DISPATCH_ERROR.to_string()),
    );
    let (plan_id, _targets) = preview_apply_plan(&state, &json!({}));

    let (status, body) = execute_apply_plan(&state, &plan_id, None);
    assert_eq!(status, keys::HTTP_BAD_GATEWAY_STATUS);
    let error = body
        .get(keys::ERROR_KEY)
        .and_then(Value::as_str)
        .expect("dispatch error");
    assert!(
        error.contains(test_keys::SERVE_TEST_APPLY_DISPATCH_ERROR),
        "dispatch failure reported: {error}"
    );
    assert_eq!(
        wait_for_apply_results(&state),
        vec![keys::SERVE_RESULT_ACCEPTED, keys::SERVE_RESULT_FAILED]
    );
    assert!(read_applied_labels(&state).is_empty());
}

#[test]
fn apply_poll_exhaustion_records_a_failed_outcome() {
    let (_directory, state, _recorded) = build_apply_state(Vec::new(), None);
    let (plan_id, _targets) = preview_apply_plan(&state, &json!({}));

    let (status, _body) = execute_apply_plan(&state, &plan_id, None);
    assert_eq!(status, keys::HTTP_ACCEPTED_STATUS);
    assert_eq!(
        wait_for_apply_results(&state),
        vec![
            keys::SERVE_RESULT_ACCEPTED,
            keys::SERVE_RESULT_DISPATCHED,
            keys::SERVE_RESULT_FAILED
        ]
    );
    assert!(read_applied_labels(&state).is_empty());
}

#[test]
fn apply_rejects_malformed_request_bodies() {
    let (_directory, state, recorded) = build_apply_state(Vec::new(), None);
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (b"not-json".to_vec(), "invalid apply request body"),
        (
            serde_json::to_vec(&json!({
                keys::SERVE_SELECTION_KEY: {
                    keys::WORKFLOW_INPUT_PROJECTS_KEY: "demo",
                },
            }))
            .expect("case body serializes"),
            keys::SERVE_APPLY_INVALID_SELECTION_DETAIL,
        ),
        (
            serde_json::to_vec(&json!({
                keys::SERVE_SELECTION_KEY: {
                    test_keys::OP_LOG_TEST_UNKNOWN_FIELD: true,
                },
            }))
            .expect("case body serializes"),
            keys::SERVE_APPLY_INVALID_SELECTION_DETAIL,
        ),
        (
            serde_json::to_vec(&json!({
                keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY: "shred",
            }))
            .expect("case body serializes"),
            keys::SERVE_APPLY_INVALID_DISPOSITION_DETAIL,
        ),
        (
            serde_json::to_vec(&json!({
                keys::OP_LOG_PLAN_ID_KEY: 42,
            }))
            .expect("case body serializes"),
            keys::SERVE_APPLY_INVALID_PLAN_ID_DETAIL,
        ),
    ];
    for (body, expected) in cases {
        let response = handle_request(
            &state,
            &build_request_with_query_and_body(
                keys::HTTP_METHOD_POST,
                keys::SERVE_APPLY_PATH,
                Some(test_keys::SERVE_TEST_WRITE_TOKEN),
                BTreeMap::new(),
                body,
            ),
        );
        assert_eq!(response.status, keys::HTTP_ERROR_STATUS_MINIMUM);
        let parsed: Value = serde_json::from_slice(&response.body).expect("error response parses");
        let error = parsed
            .get(keys::ERROR_KEY)
            .and_then(Value::as_str)
            .expect("error text");
        assert!(error.contains(expected), "detail reported: {error}");
    }
    assert!(recorded.lock().expect("recorded lock").is_empty());
}

#[test]
fn apply_subset_selection_never_classifies_declared_targets_as_removals() {
    let (_directory, state, _recorded) = build_apply_state(Vec::new(), None);
    let targets = read_targets(&serve_get_read(&state, keys::SERVE_TOPOLOGY_PATH));
    let workloads: Vec<&Value> = targets
        .iter()
        .filter(|target| read_target_field(target, keys::KIND_KEY) == keys::TARGET_KIND_WORKLOAD)
        .collect();
    let ingress_targets: Vec<&Value> = targets
        .iter()
        .filter(|target| read_target_field(target, keys::KIND_KEY) == keys::TARGET_KIND_INGRESS)
        .collect();
    assert!(!workloads.is_empty(), "a declared workload exists");
    assert!(
        !ingress_targets.is_empty(),
        "a declared ingress target exists"
    );
    let first = workloads[0];
    {
        let mut applied = state.applied_labels.lock().expect("applied labels lock");
        applied.insert(build_target_label(first));
        applied.insert(build_target_label(ingress_targets[0]));
    }

    let body = json!({
        keys::SERVE_SELECTION_KEY: {
            keys::WORKFLOW_INPUT_PROJECTS_KEY: [read_target_field(first, keys::NAME_KEY)],
        },
    });
    let (status, response) = serve_apply(&state, &body, test_keys::SERVE_TEST_WRITE_TOKEN);
    assert_eq!(status, keys::HTTP_OK_STATUS);
    assert!(read_string_array(&response, keys::SERVE_REMOVALS_KEY).is_empty());
    assert_eq!(
        read_string_array(&response, keys::TARGETS_KEY),
        vec![build_target_label(first)]
    );
}

#[test]
fn apply_execution_serializes_overlapping_runs() {
    let (_directory, state, gate) = build_gated_apply_state(WorkflowRunStatus::Succeeded);
    let (plan_id, targets) = preview_apply_plan(&state, &json!({}));

    let (status, _body) = execute_apply_plan(&state, &plan_id, None);
    assert_eq!(status, keys::HTTP_ACCEPTED_STATUS);
    wait_for_gated_apply_entered(&gate);

    let (overlap_status, overlap_body) = execute_apply_plan(&state, &plan_id, None);
    assert_eq!(overlap_status, keys::HTTP_CONFLICT_STATUS);
    assert_eq!(
        overlap_body.get(keys::ERROR_KEY).and_then(Value::as_str),
        Some(keys::SERVE_APPLY_IN_PROGRESS_MESSAGE)
    );

    let (preview_status, _preview_body) =
        serve_apply(&state, &json!({}), test_keys::SERVE_TEST_WRITE_TOKEN);
    assert_eq!(preview_status, keys::HTTP_OK_STATUS);

    release_gated_apply(&gate);
    let results = wait_for_apply_results(&state);
    assert_eq!(results.len(), 3);
    assert_eq!(results[2], keys::SERVE_RESULT_SUCCEEDED);
    let mut expected_applied = targets.clone();
    expected_applied.sort();
    assert_eq!(read_applied_labels(&state), expected_applied);

    let (again_status, _again_body) = execute_apply_plan(&state, &plan_id, None);
    assert_eq!(again_status, keys::HTTP_ACCEPTED_STATUS);
    assert_eq!(
        wait_for_apply_results(&state),
        vec![
            keys::SERVE_RESULT_ACCEPTED,
            keys::SERVE_RESULT_DISPATCHED,
            keys::SERVE_RESULT_SUCCEEDED,
            keys::SERVE_RESULT_ACCEPTED,
            keys::SERVE_RESULT_DISPATCHED,
            keys::SERVE_RESULT_SUCCEEDED,
        ]
    );
}

#[test]
fn apply_poll_success_without_a_durable_record_keeps_applied_labels() {
    let (directory, state, gate) = build_gated_apply_state(WorkflowRunStatus::Succeeded);
    let (plan_id, _targets) = preview_apply_plan(&state, &json!({}));

    let (status, _body) = execute_apply_plan(&state, &plan_id, None);
    assert_eq!(status, keys::HTTP_ACCEPTED_STATUS);
    wait_for_gated_apply_entered(&gate);

    let log_path = directory
        .path()
        .join(test_keys::OP_LOG_TEST_STATE_DIRECTORY_NAME)
        .join(test_keys::OP_LOG_TEST_LOG_FILENAME);
    let mut log_file = std::fs::OpenOptions::new()
        .append(true)
        .open(&log_path)
        .expect("op log opens");
    writeln!(log_file, "{}", test_keys::WORKFLOW_TEST_MALFORMED_BODY).expect("corruption writes");
    drop(log_file);

    release_gated_apply(&gate);
    wait_for_apply_slot_free(&state);
    assert!(
        read_applied_labels(&state).is_empty(),
        "applied labels require a durable success record"
    );
}

#[test]
fn applied_manual_workload_is_never_a_removal() {
    let (_directory, state, _recorded) = build_apply_state(Vec::new(), None);
    let manual_label = format!(
        "{}:{}",
        keys::TARGET_KIND_WORKLOAD,
        test_keys::WORKER_AGENT_PROJECT
    );
    state
        .applied_labels
        .lock()
        .expect("applied labels lock")
        .insert(manual_label.clone());

    let (status, body) = serve_apply(&state, &json!({}), test_keys::SERVE_TEST_WRITE_TOKEN);
    assert_eq!(
        status,
        keys::HTTP_OK_STATUS,
        "manual workload spared: {body}"
    );
    assert!(read_string_array(&body, keys::SERVE_REMOVALS_KEY).is_empty());

    let selection_body = json!({
        keys::SERVE_SELECTION_KEY: {
            keys::WORKFLOW_INPUT_PROJECTS_KEY: [test_keys::WORKER_AGENT_PROJECT],
            keys::SERVE_APPLY_INCLUDE_MANUAL_KEY: true,
        },
    });
    let (status, body) = serve_apply(&state, &selection_body, test_keys::SERVE_TEST_WRITE_TOKEN);
    assert_eq!(status, keys::HTTP_OK_STATUS);
    assert_eq!(
        read_string_array(&body, keys::TARGETS_KEY),
        vec![manual_label]
    );
    assert!(read_string_array(&body, keys::SERVE_REMOVALS_KEY).is_empty());
}

/// Builds one graph document carrying the given nodes.
fn build_drift_graph_document(nodes: Vec<Value>) -> Value {
    let mut document = serde_json::Map::new();
    document.insert(
        test_keys::GRAPH_REVISION_KEY.to_string(),
        Value::String(test_keys::SERVE_TEST_GRAPH_REVISION.to_string()),
    );
    document.insert(test_keys::GRAPH_NODES_KEY.to_string(), Value::Array(nodes));
    Value::Object(document)
}

#[test]
fn drift_without_otti_reports_an_empty_unavailable_report() {
    let (_directory, state) = build_example_state();

    let response = serve_get_read(&state, keys::SERVE_DRIFT_PATH);
    assert_eq!(response.status, keys::HTTP_OK_STATUS);
    let body = read_json(&response);
    assert_eq!(
        body.get(keys::SERVE_OTTI_AVAILABLE_KEY),
        Some(&Value::Bool(false))
    );
    assert!(read_string_array(&body, keys::SERVE_MISSING_KEY).is_empty());
    assert!(read_string_array(&body, keys::SERVE_STOPPED_KEY).is_empty());
    assert!(read_string_array(&body, keys::SERVE_ORPHANED_KEY).is_empty());
}

#[test]
fn drift_with_graph_reports_missing_stopped_and_orphaned() {
    let (_directory, mut state) = build_example_state();
    let targets = read_targets(&serve_get_read(&state, keys::SERVE_TOPOLOGY_PATH));
    assert!(targets.len() >= 2, "at least two declared targets");
    let labels: Vec<String> = targets.iter().map(build_target_label).collect();
    let document = build_drift_graph_document(vec![
        build_target_graph_node(&targets[0], keys::GRAPH_NODE_STATE_ALIVE),
        build_target_graph_node(&targets[1], keys::GRAPH_NODE_STATE_STOPPED),
        build_graph_node_document(
            test_keys::SERVE_TEST_DRIFT_ORPHAN_PUBLIC_ID.to_string(),
            keys::GRAPH_NODE_STATE_ALIVE,
        ),
    ]);
    let (graph_url, _captured) = spawn_graph_server(document);
    state.arguments.otti_server = Some(graph_url);
    state.arguments.otti_read_token = test_keys::SERVE_TEST_READ_TOKEN.to_string();

    let response = serve_get_read(&state, keys::SERVE_DRIFT_PATH);
    assert_eq!(response.status, keys::HTTP_OK_STATUS);
    let body = read_json(&response);
    assert_eq!(
        body.get(keys::SERVE_OTTI_AVAILABLE_KEY),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        read_string_array(&body, keys::SERVE_MISSING_KEY),
        labels[2..].to_vec()
    );
    assert_eq!(
        read_string_array(&body, keys::SERVE_STOPPED_KEY),
        vec![labels[1].clone()]
    );
    assert_eq!(
        read_string_array(&body, keys::SERVE_ORPHANED_KEY),
        vec![test_keys::SERVE_TEST_DRIFT_ORPHAN_PUBLIC_ID.to_string()]
    );
}

#[test]
fn drift_ingress_components_match_their_compose_projects() {
    let (_directory, mut state) = build_example_state();
    let targets = read_targets(&serve_get_read(&state, keys::SERVE_TOPOLOGY_PATH));
    let traefik = find_ingress_target(&targets, keys::VIA_TRAEFIK);
    let authelia = find_ingress_target(&targets, keys::INGRESS_AUTHELIA_COMPONENT);
    let (document, redis_public_id) = build_ingress_drift_document(traefik, authelia);
    let graph_server = spawn_repeating_graph_server(document);
    state.arguments.otti_server = Some(graph_server.get_url());
    state.arguments.otti_read_token = test_keys::SERVE_TEST_READ_TOKEN.to_string();

    let status = serve_status_body(&state);
    assert_eq!(
        read_string_array(&status, keys::SERVE_ALIVE_KEY),
        [build_target_label(traefik), build_target_label(authelia)]
    );

    let response = serve_get_read(&state, keys::SERVE_DRIFT_PATH);
    assert_eq!(response.status, keys::HTTP_OK_STATUS);
    let body = read_json(&response);
    let missing = read_string_array(&body, keys::SERVE_MISSING_KEY);
    assert!(
        !missing.contains(&build_target_label(traefik)),
        "traefik is not missing: {:?}",
        missing
    );
    assert!(
        !missing.contains(&build_target_label(authelia)),
        "authelia is not missing: {:?}",
        missing
    );
    assert_eq!(
        read_string_array(&body, keys::SERVE_ORPHANED_KEY),
        [redis_public_id]
    );
    graph_server.stop();
}

#[test]
fn drift_watch_surfaces_poll_errors_on_stderr() {
    let directory = tempfile::tempdir().expect("tempdir");
    let origin = directory
        .path()
        .join(test_keys::SERVE_TEST_ORIGIN_DIRECTORY_NAME);
    init_example_origin(&origin);
    let state_directory = directory
        .path()
        .join(test_keys::OP_LOG_TEST_STATE_DIRECTORY_NAME);
    let repository_directory =
        state_directory.join(test_keys::SERVE_TEST_REPOSITORY_DIRECTORY_NAME);
    let flag = |name: &str| format!("{}{}", test_keys::CLI_FLAG_PREFIX, name);
    let mut command = Command::new(env!("CARGO_BIN_EXE_otti-infra"));
    command.args([
        keys::SERVE_COMMAND.to_string(),
        flag(keys::SERVE_STATE_DIRECTORY_FLAG),
        state_directory.display().to_string(),
        flag(keys::SERVE_REPOSITORY_DIRECTORY_FLAG),
        repository_directory.display().to_string(),
        flag(keys::SERVE_REMOTE_URL_FLAG),
        origin.display().to_string(),
        flag(keys::SERVE_BIND_ADDRESS_FLAG),
        test_keys::SERVE_TEST_EPHEMERAL_BIND_ADDRESS.to_string(),
        flag(keys::SERVE_WRITE_TOKEN_FLAG),
        test_keys::SERVE_TEST_WRITE_TOKEN.to_string(),
        flag(keys::OTTI_SERVER_PROJECT),
        test_keys::SERVE_TEST_UNREACHABLE_OTTI_URL.to_string(),
        flag(keys::SERVE_OTTI_READ_TOKEN_FLAG),
        test_keys::SERVE_TEST_OTTI_READ_TOKEN.to_string(),
        flag(keys::SERVE_DRIFT_WATCH_INTERVAL_FLAG),
        test_keys::SERVE_TEST_DRIFT_WATCH_INTERVAL_SECONDS.to_string(),
    ]);
    command.stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = command.spawn().expect("serve child spawns");
    let stderr = child.stderr.take().expect("child stderr piped");
    let (sender, receiver) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in std::io::BufReader::new(stderr).lines() {
            let Ok(text) = line else { break };
            if sender.send(text).is_err() {
                break;
            }
        }
    });
    let mut captured = String::new();
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_millis(test_keys::SERVE_TEST_PROCESS_OUTPUT_TIMEOUT_MILLIS);
    while let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) {
        match receiver.recv_timeout(remaining) {
            Ok(line) => {
                captured.push_str(&line);
                captured.push_str(keys::LINE_ENDING);
                if line.contains(test_keys::SERVE_TEST_DRIFT_WATCH_ERROR_PREFIX) {
                    break;
                }
            }
            Err(_error) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = reader.join();
    assert!(
        captured.contains(test_keys::SERVE_TEST_DRIFT_WATCH_ERROR_PREFIX),
        "drift watch error reported: {captured}"
    );
    assert!(
        captured.contains(test_keys::SERVE_TEST_UNREACHABLE_OTTI_URL),
        "failing Otti url reported: {captured}"
    );
}

#[test]
fn drift_watch_records_detected_drift_in_the_op_log() {
    let document = build_drift_graph_document(vec![build_graph_node_document(
        test_keys::SERVE_TEST_DRIFT_ORPHAN_PUBLIC_ID.to_string(),
        keys::GRAPH_NODE_STATE_ALIVE,
    )]);
    let graph_server = spawn_repeating_graph_server(document);

    let (_directory, mut state) = build_example_state();
    state.arguments.bind_address = test_keys::SERVE_TEST_EPHEMERAL_BIND_ADDRESS.to_string();
    state.arguments.otti_server = Some(graph_server.get_url());
    state.arguments.otti_read_token = test_keys::SERVE_TEST_READ_TOKEN.to_string();
    state.arguments.drift_watch_interval_seconds =
        test_keys::SERVE_TEST_DRIFT_WATCH_INTERVAL_SECONDS;
    let op_log = Arc::clone(&state.op_log);
    let server = start_serve_server(state).expect("serve server starts");

    let mut detected = false;
    for _attempt in 0..test_keys::SERVE_TEST_APPLY_WAIT_ATTEMPTS {
        let entries = op_log.read_entries().expect("op log reads");
        if entries.iter().any(|entry| {
            entry.record.operation == keys::SERVE_DRIFT_OPERATION
                && entry.record.result == keys::SERVE_DRIFT_RESULT_DETECTED
        }) {
            detected = true;
        }
        match detected {
            true => break,
            false => std::thread::sleep(std::time::Duration::from_millis(
                test_keys::SERVE_TEST_APPLY_WAIT_DELAY_MILLIS,
            )),
        }
    }
    assert!(detected, "drift watch recorded detected drift");

    let entries = op_log.read_entries().expect("op log reads");
    let record = entries
        .iter()
        .find(|entry| entry.record.operation == keys::SERVE_DRIFT_OPERATION)
        .expect("drift record present");
    assert_eq!(
        read_string_array(&record.record.detail, keys::SERVE_ORPHANED_KEY),
        vec![test_keys::SERVE_TEST_DRIFT_ORPHAN_PUBLIC_ID.to_string()]
    );
    server.stop().expect("serve server stops");
    graph_server.stop();
}

#[test]
fn drift_unmatched_public_id_cannot_satisfy_a_declared_label() {
    let (_directory, mut state) = build_example_state();
    let targets = read_targets(&serve_get_read(&state, keys::SERVE_TOPOLOGY_PATH));
    let labels: Vec<String> = targets.iter().map(build_target_label).collect();
    let document = build_drift_graph_document(vec![build_graph_node_document(
        labels[0].clone(),
        keys::GRAPH_NODE_STATE_ALIVE,
    )]);
    let (graph_url, _captured) = spawn_graph_server(document);
    state.arguments.otti_server = Some(graph_url);
    state.arguments.otti_read_token = test_keys::SERVE_TEST_READ_TOKEN.to_string();

    let response = serve_get_read(&state, keys::SERVE_DRIFT_PATH);
    assert_eq!(response.status, keys::HTTP_OK_STATUS);
    let body = read_json(&response);
    assert_eq!(
        body.get(keys::SERVE_OTTI_AVAILABLE_KEY),
        Some(&Value::Bool(true))
    );
    assert_eq!(read_string_array(&body, keys::SERVE_MISSING_KEY), labels);
    assert_eq!(
        read_string_array(&body, keys::SERVE_ORPHANED_KEY),
        vec![labels[0].clone()]
    );
}

/// Builds one op-log record carrying target and removal labels.
fn build_labeled_record(
    operation: &str,
    result: &str,
    target_labels: &[&str],
    removals: &[&str],
) -> OpLogRecord {
    let mut detail = Map::new();
    detail.insert(
        keys::TARGETS_KEY.to_string(),
        Value::Array(
            target_labels
                .iter()
                .map(|label| Value::String(label.to_string()))
                .collect(),
        ),
    );
    detail.insert(
        keys::SERVE_REMOVALS_KEY.to_string(),
        Value::Array(
            removals
                .iter()
                .map(|label| Value::String(label.to_string()))
                .collect(),
        ),
    );
    OpLogRecord {
        timestamp: test_keys::OP_LOG_TEST_TIMESTAMP.to_string(),
        actor: keys::OTTI_DEFAULT_ACTOR.to_string(),
        operation: operation.to_string(),
        plan_id: None,
        reference: Some(test_keys::OP_LOG_TEST_REFERENCE.to_string()),
        result: result.to_string(),
        detail: Value::Object(detail),
    }
}

#[test]
fn collect_applied_labels_replays_only_succeeded_apply_records() {
    let directory = tempfile::tempdir().expect("tempdir");
    let log = OpLog::new(directory.path().join(keys::OP_LOG_FILENAME));
    let alpha = test_keys::DRIFT_TEST_LABEL_ALPHA;
    let beta = test_keys::DRIFT_TEST_LABEL_BETA;
    assert!(
        collect_applied_labels(&log)
            .expect("empty log collects")
            .is_empty()
    );

    log.append(&build_labeled_record(
        keys::APPLY_COMMAND,
        keys::SERVE_RESULT_ACCEPTED,
        &[alpha, beta],
        &[],
    ))
    .expect("accepted appends");
    assert!(
        collect_applied_labels(&log)
            .expect("accepted collects")
            .is_empty()
    );

    log.append(&build_labeled_record(
        keys::APPLY_COMMAND,
        keys::SERVE_RESULT_SUCCEEDED,
        &[alpha, beta],
        &[],
    ))
    .expect("succeeded appends");
    log.append(&build_labeled_record(
        keys::APPLY_COMMAND,
        keys::SERVE_RESULT_FAILED,
        &[],
        &[beta],
    ))
    .expect("failed appends");
    log.append(&build_labeled_record(
        keys::SERVE_DRIFT_OPERATION,
        keys::SERVE_DRIFT_RESULT_DETECTED,
        &[],
        &[alpha],
    ))
    .expect("drift appends");
    assert_eq!(
        collect_applied_labels(&log).expect("labels collect"),
        BTreeSet::from([alpha.to_string(), beta.to_string()])
    );

    log.append(&build_labeled_record(
        keys::APPLY_COMMAND,
        keys::SERVE_RESULT_SUCCEEDED,
        &[],
        &[alpha],
    ))
    .expect("removal appends");
    assert_eq!(
        collect_applied_labels(&log).expect("labels collect after removal"),
        BTreeSet::from([beta.to_string()])
    );
}
