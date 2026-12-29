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
use std::path::Path;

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
        query: BTreeMap::new(),
        headers,
        body: Vec::new(),
    }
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
    assert_eq!(response.status, keys::SERVE_HTTP_OK);
    let body = read_json(&response);
    assert_eq!(body.get(keys::SERVE_VALID_KEY), Some(&Value::Bool(true)));
}

/// Reads the targets array of one successful topology response.
fn read_targets(response: &HttpResponse) -> Vec<Value> {
    assert_eq!(response.status, keys::SERVE_HTTP_OK);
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
        assert_eq!(response.status, keys::SERVE_HTTP_OK);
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

#[test]
fn health_answers_over_a_real_socket() {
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

    let request_text = format!(
        "{}{}{}{}{}{}{}{}{}{}{}{}",
        keys::HTTP_METHOD_GET,
        keys::DIFF_LINE_PREFIX_SPACE,
        keys::SERVE_HEALTH_PATH,
        keys::DIFF_LINE_PREFIX_SPACE,
        keys::SERVE_HTTP_VERSION,
        keys::SERVE_CRLF,
        keys::HTTP_AUTHORIZATION_HEADER,
        keys::COLON_SPACE,
        keys::HTTP_BEARER_PREFIX,
        test_keys::SERVE_TEST_READ_TOKEN,
        keys::SERVE_CRLF,
        keys::SERVE_CRLF
    );
    let mut last_error = None;
    for _attempt in 0..50 {
        match std::net::TcpStream::connect((test_keys::SERVE_TEST_LOOPBACK_HOST, port)) {
            Ok(mut stream) => {
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .expect("read timeout sets");
                stream
                    .write_all(request_text.as_bytes())
                    .expect("request writes");
                let mut text = String::new();
                stream.read_to_string(&mut text).expect("response reads");
                assert!(
                    text.contains(&keys::SERVE_HTTP_OK.to_string()),
                    "ok status answers: {}",
                    text
                );
                assert!(
                    text.contains(keys::SERVE_OK_VALUE),
                    "ok body answers: {}",
                    text
                );
                return;
            }
            Err(error) => last_error = Some(error),
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("socket never answered: {:?}", last_error);
}
