//! HTTP service mode: declared-topology API and async apply dispatch.
//!
//! One binary serves both modes. The HTTP core is a pure request handler
//! over owned state, so tests drive it without sockets; `run_server` is the
//! thin `TcpListener` loop around it. Bearer tokens gate every route:
//! read scope for topology/validate/diff/status, write scope for apply,
//! teardown and drift sweeps.

use crate::apply::{get_strerror_text, get_target_label};
use crate::config::{Config, load_config};
use crate::constant as keys;
use crate::diff::unified_file_diff;
use crate::drift::fetch_graph_nodes;
use crate::error::ServeError;
use crate::git_sync::GitSync;
use crate::op_log::OpLog;
use crate::otti_client::{HttpResponse, UreqHttpRequester};
use crate::render_emitters::{RenderedOutputs, build_templated_text, render_all};
use crate::teardown::DataDisposition;
use crate::topology::{Target, TargetSelection, resolve_targets};
use crate::workflow::WorkflowDispatcher;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

/// Settings of one service process.
#[derive(Clone, Default)]
pub struct ServeArguments {
    /// Bind address of the HTTP listener (host and port).
    pub bind_address: String,
    /// Bearer token required for read-scope routes.
    pub read_token: String,
    /// Bearer token required for write-scope routes.
    pub write_token: String,
    /// Directory holding the op log and content-addressed artifacts.
    pub state_directory: PathBuf,
    /// Local checkout directory of the instance repository.
    pub repository_directory: PathBuf,
    /// Remote url of the instance repository.
    pub remote_url: String,
    /// Reference whose config the declared endpoints serve.
    pub reference: String,
    /// Otti server base url for graph reads and change records.
    pub otti_server: Option<String>,
    /// Otti read token for graph watches and status projections.
    pub otti_read_token: String,
    /// Otti write token the service uses to own change records.
    pub otti_write_token: String,
    /// Deploy workflow name dispatched for applies, when configured.
    pub workflow: Option<String>,
    /// Whether drift sweeps may auto-reconcile; off by default.
    pub auto_reconcile: bool,
}

impl fmt::Debug for ServeArguments {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ServeArguments")
            .field("bind_address", &self.bind_address)
            .field("read_token", &crate::constant::REDACTED_TOKEN_TEXT)
            .field("write_token", &crate::constant::REDACTED_TOKEN_TEXT)
            .field("state_directory", &self.state_directory)
            .field("repository_directory", &self.repository_directory)
            .field("remote_url", &self.remote_url)
            .field("reference", &self.reference)
            .field("otti_server", &self.otti_server)
            .field("otti_read_token", &crate::constant::REDACTED_TOKEN_TEXT)
            .field("otti_write_token", &crate::constant::REDACTED_TOKEN_TEXT)
            .field("workflow", &self.workflow)
            .field("auto_reconcile", &self.auto_reconcile)
            .finish()
    }
}

/// One parsed incoming HTTP request of the service.
#[derive(Clone, PartialEq, Eq)]
pub struct ServeHttpRequest {
    /// HTTP method, such as `GET` or `POST`.
    pub method: String,
    /// Request path without the query string.
    pub path: String,
    /// Query parameters by name.
    pub query: BTreeMap<String, String>,
    /// Headers by lowercase name.
    pub headers: BTreeMap<String, String>,
    /// Raw request body bytes.
    pub body: Vec<u8>,
}

impl fmt::Debug for ServeHttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers = crate::otti_client::get_debug_headers(
            self.headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str())),
        );
        formatter
            .debug_struct("ServeHttpRequest")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("query", &self.query)
            .field("headers", &headers)
            .field("body", &self.body)
            .finish()
    }
}

/// One plan-bound apply: resolved targets, pending removals, plan digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyPlan {
    /// Targets the plan deploys, in topology order.
    pub targets: Vec<Target>,
    /// Labels of applied targets the plan removes and must tear down.
    pub removals: Vec<String>,
    /// Reference whose config the plan was built from.
    pub reference: String,
    /// Explicit data disposition of the removals, when the plan carries any.
    pub data_disposition: Option<DataDisposition>,
    /// Digest binding the apply request to exactly this plan.
    pub plan_id: String,
}

/// State shared by every request of one service process.
pub struct ServeState {
    /// Settings of the process.
    pub arguments: ServeArguments,
    /// Declared config of the served reference.
    pub config: Config,
    /// Operation log recording every accepted operation.
    pub op_log: OpLog,
    /// Synchronizer of the instance repository.
    pub git_sync: GitSync,
    /// Workflow dispatcher for apply operations, when configured.
    ///
    /// Shared behind an `Arc` so background polling threads can own a
    /// clone while requests keep borrowing the state.
    pub dispatcher: Option<std::sync::Arc<dyn WorkflowDispatcher + Send + Sync>>,
    /// Labels of targets the op log records as applied.
    pub applied_labels: BTreeSet<String>,
}

/// Handles one request against the service state and returns the response.
///
/// Authentication is checked inside, before routing: the bearer token
/// must match the configured read or write token (a write token also
/// satisfies read routes). An unconfigured (empty) token never matches,
/// so a process without tokens fails closed.
pub fn handle_request(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
    match is_authorized(state, request) {
        true => route_request(state, request),
        false => build_error_response(
            keys::SERVE_HTTP_UNAUTHORIZED,
            keys::SERVE_UNAUTHORIZED_MESSAGE,
        ),
    }
}

/// Runs the HTTP listener loop until the process is stopped.
///
/// Connections are handled one at a time; each request is answered and
/// its connection closed.
pub fn run_server(state: ServeState) -> Result<(), ServeError> {
    let listener = TcpListener::bind(&state.arguments.bind_address).map_err(|error| {
        ServeError::new(build_templated_text(
            keys::SERVE_BIND_MESSAGE,
            &[
                (keys::ADDRESS_PLACEHOLDER, &state.arguments.bind_address),
                (keys::ERROR_PLACEHOLDER, &get_strerror_text(&error)),
            ],
        ))
    })?;
    loop {
        match listener.accept() {
            Ok((stream, _address)) => handle_connection(stream, &state),
            Err(error) => match is_retryable_accept_error(&error) {
                true => {}
                false => {
                    return Err(ServeError::new(build_templated_text(
                        keys::SERVE_ACCEPT_MESSAGE,
                        &[(keys::ERROR_PLACEHOLDER, &get_strerror_text(&error))],
                    )));
                }
            },
        }
    }
}

/// Returns whether one listener accept failure is worth retrying.
fn is_retryable_accept_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::WouldBlock
    )
}

/// Returns whether the request bearer token matches a configured token.
fn is_authorized(state: &ServeState, request: &ServeHttpRequest) -> bool {
    let presented = get_bearer_token(request);
    token_matches(&presented, &state.arguments.read_token)
        || token_matches(&presented, &state.arguments.write_token)
}

/// Returns whether one presented token matches one configured token.
fn token_matches(presented: &str, configured: &str) -> bool {
    if configured.is_empty() {
        return false;
    }
    presented == configured
}

/// Returns the bearer token of one request, empty when none is valid.
fn get_bearer_token(request: &ServeHttpRequest) -> String {
    for (name, value) in &request.headers {
        if name.eq_ignore_ascii_case(keys::HTTP_AUTHORIZATION_HEADER) {
            return match value.strip_prefix(keys::HTTP_BEARER_PREFIX) {
                Some(token) => token.trim().to_string(),
                None => String::new(),
            };
        }
    }
    String::new()
}

/// Routes one authenticated request to its endpoint.
fn route_request(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
    match request.path.as_str() {
        keys::SERVE_HEALTH_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_health_response(),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_TOPOLOGY_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_topology_response(state),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_VALIDATE_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_validate_response(state),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_STATUS_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_status_response(state),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_DIFF_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_diff_response(state, request),
            false => build_method_not_allowed_response(),
        },
        _ => build_error_response(keys::SERVE_HTTP_NOT_FOUND, keys::SERVE_NOT_FOUND_MESSAGE),
    }
}

/// Builds the health response: a fixed ok status.
fn build_health_response() -> HttpResponse {
    let mut body = Map::new();
    body.insert(
        keys::SERVE_STATUS_KEY.to_string(),
        Value::String(keys::SERVE_OK_VALUE.to_string()),
    );
    build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
}

/// Resolves every declared target, or the error response naming the failure.
fn get_declared_targets(state: &ServeState) -> Result<Vec<Target>, HttpResponse> {
    match resolve_targets(&state.config, &build_declared_selection()) {
        Ok(targets) => Ok(targets),
        Err(error) => Err(build_error_response(
            keys::HTTP_ERROR_STATUS_MINIMUM,
            &error.0,
        )),
    }
}

/// Builds the declared topology response from the served config.
fn build_topology_response(state: &ServeState) -> HttpResponse {
    match get_declared_targets(state) {
        Ok(targets) => {
            let listed: Vec<Value> = targets.iter().map(Target::convert_to_json).collect();
            let mut body = Map::new();
            body.insert(keys::TARGETS_KEY.to_string(), Value::Array(listed));
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
        }
        Err(response) => response,
    }
}

/// Builds the declared config validation response.
fn build_validate_response(state: &ServeState) -> HttpResponse {
    match resolve_targets(&state.config, &build_declared_selection()) {
        Ok(_targets) => {
            let mut body = Map::new();
            body.insert(keys::SERVE_VALID_KEY.to_string(), Value::Bool(true));
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
        }
        Err(error) => {
            let mut body = Map::new();
            body.insert(keys::SERVE_VALID_KEY.to_string(), Value::Bool(false));
            body.insert(keys::ERROR_KEY.to_string(), Value::String(error.0.clone()));
            build_json_response(keys::HTTP_ERROR_STATUS_MINIMUM, Value::Object(body))
        }
    }
}

/// Builds one JSON array of strings.
fn build_string_array(values: &[String]) -> Value {
    Value::Array(
        values
            .iter()
            .map(|value| Value::String(value.clone()))
            .collect(),
    )
}

/// Builds the declared-versus-live status response.
///
/// Declared-only operation keeps working with Otti down: an unset or
/// unreachable Otti server reports `otti_available` false with empty
/// alive and stopped lists instead of failing the request.
fn build_status_response(state: &ServeState) -> HttpResponse {
    match get_declared_targets(state) {
        Ok(targets) => {
            let declared: Vec<String> = targets.iter().map(get_target_label).collect();
            let applied: Vec<String> = state.applied_labels.iter().cloned().collect();
            let pending: Vec<String> = declared
                .iter()
                .filter(|label| !state.applied_labels.contains(*label))
                .cloned()
                .collect();
            let declared_set: BTreeSet<&String> = declared.iter().collect();
            let orphaned: Vec<String> = applied
                .iter()
                .filter(|label| !declared_set.contains(label))
                .cloned()
                .collect();
            let (alive, stopped, otti_available) = get_live_labels(state, &targets);
            let mut body = Map::new();
            body.insert(
                keys::SERVE_DECLARED_KEY.to_string(),
                build_string_array(&declared),
            );
            body.insert(
                keys::SERVE_APPLIED_KEY.to_string(),
                build_string_array(&applied),
            );
            body.insert(
                keys::SERVE_PENDING_KEY.to_string(),
                build_string_array(&pending),
            );
            body.insert(
                keys::SERVE_ORPHANED_KEY.to_string(),
                build_string_array(&orphaned),
            );
            body.insert(
                keys::SERVE_ALIVE_KEY.to_string(),
                build_string_array(&alive),
            );
            body.insert(
                keys::SERVE_STOPPED_KEY.to_string(),
                build_string_array(&stopped),
            );
            body.insert(
                keys::SERVE_OTTI_AVAILABLE_KEY.to_string(),
                Value::Bool(otti_available),
            );
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
        }
        Err(response) => response,
    }
}

/// Returns the alive and stopped labels of the declared targets, plus
/// whether the Otti graph could be read at all.
fn get_live_labels(state: &ServeState, targets: &[Target]) -> (Vec<String>, Vec<String>, bool) {
    let empty = (Vec::new(), Vec::new(), false);
    let server = match &state.arguments.otti_server {
        Some(server) if !state.arguments.otti_read_token.is_empty() => server,
        _ => return empty,
    };
    let nodes =
        match fetch_graph_nodes(&UreqHttpRequester, server, &state.arguments.otti_read_token) {
            Ok(nodes) => nodes,
            Err(_error) => return empty,
        };
    let mut alive = Vec::new();
    let mut stopped = Vec::new();
    for target in targets {
        let label = get_target_label(target);
        let mut target_alive = false;
        let mut target_stopped = false;
        for node in &nodes {
            match (node_matches_target(node, target), node.state.as_str()) {
                (true, keys::GRAPH_NODE_STATE_ALIVE) => target_alive = true,
                (true, keys::GRAPH_NODE_STATE_STOPPED) => target_stopped = true,
                _ => {}
            }
        }
        match (target_alive, target_stopped) {
            (true, _) => alive.push(label),
            (false, true) => stopped.push(label),
            (false, false) => {}
        }
    }
    (alive, stopped, true)
}

/// Returns whether one graph node belongs to one declared target.
///
/// Container nodes are identified by `host/project/service` public ids;
/// the service segment is not part of the declared identity.
fn node_matches_target(node: &crate::drift::GraphNode, target: &Target) -> bool {
    match node.kind == keys::GRAPH_NODE_KIND_CONTAINER {
        false => false,
        true => {
            let segments: Vec<&str> = node.public_id.split(keys::PATH_SEPARATOR).collect();
            match segments.as_slice() {
                [host_id, project, service] => {
                    !service.is_empty() && *host_id == target.host_id && *project == target.name
                }
                _ => false,
            }
        }
    }
}

/// Builds the reference-versus-reference diff response.
fn build_diff_response(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
    let from_reference = match get_required_diff_reference(request, keys::SERVE_FROM_KEY) {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    let to_reference = match get_required_diff_reference(request, keys::SERVE_TO_KEY) {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    match build_diff_body(state, &from_reference, &to_reference) {
        Ok(body) => build_json_response(keys::HTTP_OK_STATUS, body),
        Err(message) => build_error_response(keys::HTTP_ERROR_STATUS_MINIMUM, &message),
    }
}

/// Returns one required diff reference parameter, percent-decoded.
fn get_required_diff_reference(
    request: &ServeHttpRequest,
    key: &str,
) -> Result<String, HttpResponse> {
    match request.query.get(key) {
        Some(value) if !value.is_empty() => Ok(percent_decode_query_value(value)),
        _ => Err(build_error_response(
            keys::HTTP_ERROR_STATUS_MINIMUM,
            keys::SERVE_DIFF_PARAMETERS_MESSAGE,
        )),
    }
}

/// Builds the diff document comparing the renders of two references.
fn build_diff_body(
    state: &ServeState,
    from_reference: &str,
    to_reference: &str,
) -> Result<Value, String> {
    state
        .git_sync
        .ensure_repository()
        .map_err(|error| error.0)?;
    let from_sha = state
        .git_sync
        .resolve_reference(from_reference)
        .map_err(|error| error.0)?;
    let to_sha = state
        .git_sync
        .resolve_reference(to_reference)
        .map_err(|error| error.0)?;
    let from_outputs = render_reference(state, &from_sha)?;
    let to_outputs = render_reference(state, &to_sha)?;
    let mut paths = BTreeSet::new();
    paths.extend(from_outputs.keys().cloned());
    paths.extend(to_outputs.keys().cloned());
    let mut changed_files = Vec::new();
    let mut diff_text = String::new();
    for path in &paths {
        let old_output = from_outputs.get(path);
        let new_output = to_outputs.get(path);
        match old_output == new_output {
            true => {}
            false => {
                changed_files.push(path.clone());
                diff_text.push_str(&unified_file_diff(
                    path,
                    old_output.map(|text| text.as_bytes()),
                    new_output.map(|text| text.as_bytes()),
                ));
            }
        }
    }
    let mut body = Map::new();
    body.insert(keys::SERVE_FROM_KEY.to_string(), Value::String(from_sha));
    body.insert(keys::SERVE_TO_KEY.to_string(), Value::String(to_sha));
    body.insert(
        keys::SERVE_CHANGED_FILES_KEY.to_string(),
        build_string_array(&changed_files),
    );
    body.insert(keys::SERVE_DIFF_KEY.to_string(), Value::String(diff_text));
    Ok(Value::Object(body))
}

/// Renders the outputs of one resolved commit from its checkout.
fn render_reference(state: &ServeState, sha: &str) -> Result<RenderedOutputs, String> {
    let checkout = get_checkout_directory(state, sha);
    match state.git_sync.is_checkout_at(&checkout, sha) {
        true => {}
        false => {
            state
                .git_sync
                .checkout_reference(sha, &checkout)
                .map_err(|error| error.0)?;
        }
    }
    let config_directory = get_checkout_config_directory(&checkout)?;
    let config = load_config(&config_directory).map_err(|error| error.0)?;
    render_all(&config, &checkout).map_err(|error| error.to_string())
}

/// Returns the scratch checkout directory of one commit.
fn get_checkout_directory(state: &ServeState, sha: &str) -> PathBuf {
    state
        .arguments
        .state_directory
        .join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME)
        .join(sha)
}

/// Returns the config directory inside one checkout.
fn get_checkout_config_directory(checkout: &Path) -> Result<PathBuf, String> {
    let nested = checkout.join(keys::SERVE_CONFIG_DIRECTORY_NAME);
    match nested.join(keys::INSTANCE_FILE).is_file() {
        true => Ok(nested),
        false => match checkout.join(keys::INSTANCE_FILE).is_file() {
            true => Ok(checkout.to_path_buf()),
            false => Err(build_templated_text(
                keys::SERVE_DIFF_NO_INSTANCE_MESSAGE,
                &[(keys::PATH_PLACEHOLDER, &checkout.display().to_string())],
            )),
        },
    }
}

/// Returns the selection covering every declared target.
fn build_declared_selection() -> TargetSelection {
    TargetSelection {
        all_workloads: true,
        include_manual: true,
        ingress: Some(keys::INGRESS_GROUP_ALL.to_string()),
        ..TargetSelection::default()
    }
}

/// Builds the response of a known route called with another method.
fn build_method_not_allowed_response() -> HttpResponse {
    build_error_response(
        keys::SERVE_HTTP_METHOD_NOT_ALLOWED,
        keys::SERVE_METHOD_NOT_ALLOWED_MESSAGE,
    )
}

/// Builds one JSON error response of the given status.
fn build_error_response(status: u16, message: &str) -> HttpResponse {
    let mut body = Map::new();
    body.insert(
        keys::ERROR_KEY.to_string(),
        Value::String(message.to_string()),
    );
    build_json_response(status, Value::Object(body))
}

/// Builds one JSON response with a JSON content type.
fn build_json_response(status: u16, value: Value) -> HttpResponse {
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
fn handle_connection(mut stream: TcpStream, state: &ServeState) {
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
                if name == keys::SERVE_CONTENT_LENGTH_HEADER_NAME && headers.contains_key(&name) {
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

/// Splits one request target into its path and query parameters.
/// Percent-decodes one diff query parameter value.
///
/// Only `%XX` escapes decode; a `+` stays literal because git
/// references may contain plus signs, and an invalid escape stays
/// literal instead of failing the whole request.
fn percent_decode_query_value(value: &str) -> String {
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
        _ => keys::SERVE_REASON_UNKNOWN,
    }
}

/// Builds the plan of one apply request against the applied labels.
///
/// Removed targets become teardown removals; the caller decides their
/// explicit data disposition before accepting the plan.
pub fn build_apply_plan(
    _config: &Config,
    _selection: &TargetSelection,
    _applied_labels: &BTreeSet<String>,
    _reference: &str,
    _data_disposition: Option<DataDisposition>,
) -> Result<ApplyPlan, ServeError> {
    todo!("apply plan")
}

/// Returns the digest binding one apply request to its exact plan.
pub fn build_plan_id(
    _targets: &[Target],
    _removals: &[String],
    _reference: &str,
    _data_disposition: Option<DataDisposition>,
) -> String {
    todo!("plan id")
}
