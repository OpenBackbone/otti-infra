//! Serve HTTP core through the public API: auth, routing, socket loop.

use crate::common;
use crate::common::constant as test_keys;
use otti_infra::config::load_config;
use otti_infra::constant as keys;
use otti_infra::git_sync::GitSync;
use otti_infra::op_log::OpLog;
use otti_infra::otti_client::HttpResponse;
use otti_infra::serve::{ServeArguments, ServeHttpRequest, ServeState, handle_request, run_server};
use otti_infra::ssh_transport::SystemProcessRunner;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Builds one serve state over the example config in one directory.
fn build_serve_state(directory: &Path, config_directory: &Path) -> ServeState {
    ServeState {
        arguments: ServeArguments {
            bind_address: test_keys::SERVE_TEST_BIND_ADDRESS.to_string(),
            read_token: test_keys::SERVE_TEST_READ_TOKEN.to_string(),
            write_token: test_keys::SERVE_TEST_WRITE_TOKEN.to_string(),
            state_directory: directory.to_path_buf(),
            repository_directory: directory.to_path_buf(),
            remote_url: String::new(),
            reference: test_keys::OP_LOG_TEST_REFERENCE.to_string(),
            otti_server: None,
            otti_read_token: String::new(),
            otti_write_token: String::new(),
            workflow: None,
            auto_reconcile: false,
        },
        config: load_config(config_directory).expect("example config loads"),
        op_log: OpLog::new(
            directory
                .join(test_keys::OP_LOG_TEST_STATE_DIRECTORY_NAME)
                .join(test_keys::OP_LOG_TEST_LOG_FILENAME),
        ),
        git_sync: GitSync {
            runner: Box::new(SystemProcessRunner),
            repository_directory: directory.to_path_buf(),
            remote_url: String::new(),
        },
        dispatcher: None,
        applied_labels: BTreeSet::new(),
    }
}

/// Builds a serve state over a copied example config in a fresh tempdir.
fn build_example_state() -> (tempfile::TempDir, ServeState) {
    let (directory, config_directory) = common::build_example_config(None);
    let state = build_serve_state(directory.path(), &config_directory);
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
        body: Vec::new(),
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
    let (_directory, mut state) = build_example_state();
    let demo = state
        .config
        .workloads
        .get_mut(test_keys::DEMO_PROJECT)
        .expect("demo workload");
    demo.as_object_mut().expect("demo object").insert(
        keys::MODE_KEY.to_string(),
        Value::String(keys::WORKLOAD_MODE_SCAFFOLD.to_string()),
    );

    assert_validate_ok(&state);
    let targets = read_targets(&serve_get_read(&state, keys::SERVE_TOPOLOGY_PATH));
    assert!(
        targets.iter().all(|target| {
            target.get(keys::NAME_KEY).and_then(Value::as_str) != Some(test_keys::DEMO_PROJECT)
        }),
        "scaffold demo excluded"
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

/// Builds one raw HTTP request text from a request line and extra headers.
fn build_raw_request(request_line: &str, extra_headers: &[String]) -> String {
    let bearer = format!(
        "{}{}",
        keys::HTTP_BEARER_PREFIX,
        test_keys::SERVE_TEST_READ_TOKEN
    );
    let mut text = String::new();
    text.push_str(request_line);
    text.push_str(keys::SERVE_CRLF);
    text.push_str(&format!(
        "{}{}{}{}",
        keys::HTTP_AUTHORIZATION_HEADER,
        keys::COLON_SPACE,
        bearer,
        keys::SERVE_CRLF
    ));
    for header in extra_headers {
        text.push_str(header);
        text.push_str(keys::SERVE_CRLF);
    }
    text.push_str(keys::SERVE_CRLF);
    text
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
    let listener = std::net::TcpListener::bind((test_keys::SERVE_TEST_LOOPBACK_HOST, 0))
        .expect("ephemeral listener binds");
    let port = listener.local_addr().expect("listener address").port();
    drop(listener);

    let (_directory, mut state) = build_example_state();
    state.arguments.bind_address = format!(
        "{}{}{}",
        test_keys::SERVE_TEST_LOOPBACK_HOST,
        keys::JSON_COMPACT_COLON_SEPARATOR,
        port
    );
    std::thread::spawn(move || {
        let _ = run_server(state);
    });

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

/// Builds one graph node document for one host, project and liveness state.
fn build_graph_node(host_id: &str, name: &str, state: &str) -> Value {
    let mut node = serde_json::Map::new();
    node.insert(
        "public_id".to_string(),
        Value::String(format!(
            "{}{}{}{}{}",
            host_id,
            keys::PATH_SEPARATOR,
            name,
            keys::PATH_SEPARATOR,
            test_keys::SERVE_TEST_GRAPH_SERVICE_NAME
        )),
    );
    node.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::GRAPH_NODE_KIND_CONTAINER.to_string()),
    );
    node.insert("state".to_string(), Value::String(state.to_string()));
    Value::Object(node)
}

/// Serves one graph document on an ephemeral port; returns its base url
/// and the captured first request text.
fn spawn_graph_server(document: Value) -> (String, Arc<Mutex<String>>) {
    spawn_graph_server_text(document.to_string())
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
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(
                test_keys::SERVE_TEST_IO_TIMEOUT_SECONDS,
            )));
            let mut received: Vec<u8> = Vec::new();
            let mut chunk = [0u8; test_keys::SERVE_TEST_GRAPH_BUFFER_BYTES];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => {
                        received.extend_from_slice(&chunk[..read]);
                        let text = String::from_utf8_lossy(&received).into_owned();
                        let header_end = format!("{}{}", keys::SERVE_CRLF, keys::SERVE_CRLF);
                        if text.contains(&header_end) {
                            break;
                        }
                    }
                    Err(_error) => break,
                }
            }
            *captured_in_thread.lock().expect("capture locks") =
                String::from_utf8_lossy(&received).into_owned();
            let body = body_text;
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
            head.push_str(&body);
            let _ = stream.write_all(head.as_bytes());
        }
    });
    (format!("http://{}", address), captured)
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
    let (_directory, mut state) = build_example_state();
    let declared = read_string_array(&serve_status_body(&state), keys::SERVE_DECLARED_KEY);
    assert!(!declared.is_empty(), "declared targets listed");
    let applied_label = declared[0].clone();
    state.applied_labels.insert(applied_label.clone());
    state
        .applied_labels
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
    let mut two_segment = serde_json::Map::new();
    two_segment.insert(
        "public_id".to_string(),
        Value::String(format!(
            "{}{}{}",
            read_target_field(stopped_target, keys::HOST_KEY),
            keys::PATH_SEPARATOR,
            read_target_field(stopped_target, keys::NAME_KEY)
        )),
    );
    two_segment.insert(
        keys::KIND_KEY.to_string(),
        Value::String(keys::GRAPH_NODE_KIND_CONTAINER.to_string()),
    );
    two_segment.insert(
        "state".to_string(),
        Value::String(keys::GRAPH_NODE_STATE_ALIVE.to_string()),
    );
    let mut document = serde_json::Map::new();
    document.insert(
        "revision".to_string(),
        Value::String(test_keys::SERVE_TEST_GRAPH_REVISION.to_string()),
    );
    document.insert(
        "nodes".to_string(),
        Value::Array(vec![
            build_graph_node(
                &read_target_field(alive_target, keys::HOST_KEY),
                &read_target_field(alive_target, keys::NAME_KEY),
                keys::GRAPH_NODE_STATE_ALIVE,
            ),
            build_graph_node(
                &read_target_field(stopped_target, keys::HOST_KEY),
                &read_target_field(stopped_target, keys::NAME_KEY),
                keys::GRAPH_NODE_STATE_STOPPED,
            ),
            build_graph_node(
                &read_target_field(alive_target, keys::HOST_KEY),
                test_keys::SERVE_TEST_GRAPH_OTHER_PROJECT,
                keys::GRAPH_NODE_STATE_ALIVE,
            ),
            Value::Object(two_segment),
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
    common::run_git_command(origin, &[keys::GIT_INIT_ARG.to_string()]);
    common::commit_all_changes(origin, test_keys::GIT_SYNC_TEST_FIRST_CONTENT);
    let first_sha = get_head_sha(origin);
    edit_second_commit(origin);
    common::commit_all_changes(origin, test_keys::GIT_SYNC_TEST_SECOND_CONTENT);
    let second_sha = get_head_sha(origin);
    assert_ne!(first_sha, second_sha);
    (origin_root, first_sha, second_sha)
}

/// Builds one serve state whose git sync clones the given origin repository.
fn build_diff_state(origin: &Path, state_root: &Path) -> (ServeState, tempfile::TempDir) {
    let config_directory = common::constant::fixture_directory(test_keys::EXAMPLE_CONFIG_NAME);
    let mut state = build_serve_state(state_root, &config_directory);
    let clone_root = tempfile::tempdir().expect("tempdir");
    state.git_sync = GitSync::new(
        Box::new(SystemProcessRunner),
        clone_root.path().to_path_buf(),
        origin.display().to_string(),
    );
    (state, clone_root)
}

#[test]
fn diff_between_references_reports_changed_files_and_unified_diff() {
    let (origin_root, first_sha, second_sha) = build_diff_origin(edit_host_address);
    let origin = origin_root.path();
    let state_root = tempfile::tempdir().expect("tempdir");
    let (state, _clone_root) = build_diff_state(origin, state_root.path());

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
    let stale_path = checkout.join(test_keys::SERVE_TEST_STALE_CHECKOUT_FILENAME);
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
fn diff_with_broken_instance_reports_bad_request() {
    let (origin_root, first_sha, second_sha) = build_diff_origin(break_instance_config);
    let origin = origin_root.path();
    let state_root = tempfile::tempdir().expect("tempdir");
    let (state, _clone_root) = build_diff_state(origin, state_root.path());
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
