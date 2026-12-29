//! HTTP service mode: declared-topology API and async apply dispatch.
//!
//! One binary serves both modes. The HTTP core is a pure request handler
//! over owned state, so tests drive it without sockets; `run_server` and
//! the stoppable `start_serve_server` run the thin `TcpListener` loop
//! around it. Bearer tokens gate every route: read scope for
//! topology/validate/diff/status, write scope for apply.

mod apply;
mod drift;
mod endpoints;
mod http;

pub use self::apply::{build_apply_plan, build_plan_id, collect_applied_labels};

use self::apply::{build_apply_response, get_applied_snapshot};
use self::drift::{build_drift_response, is_stop_requested, request_stop, start_drift_watch};
use self::endpoints::{
    build_declared_selection, build_diff_response, build_health_response, build_status_response,
    build_topology_response, build_validate_response, get_checkout_config_directory,
};
use self::http::{build_error_response, build_method_not_allowed_response, handle_connection};
use crate::config::{Config, load_config};
use crate::constant as keys;
use crate::error::{GitSyncError, OpLogError, ServeError};
use crate::git_sync::GitSync;
use crate::http::HttpResponse;
use crate::op_log::OpLog;
use crate::process::SystemProcessRunner;
use crate::teardown::DataDisposition;
use crate::text::{build_templated_text, get_strerror_text};
use crate::topology::{Target, resolve_targets};
use crate::workflow::WorkflowDispatcher;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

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
    /// Deploy workflow name dispatched for applies, when configured.
    pub workflow: Option<String>,
    /// Seconds between background run polls; zero polls without waiting.
    pub poll_interval_seconds: u64,
    /// Seconds between background drift watch polls; zero disables the watch.
    pub drift_watch_interval_seconds: u64,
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
            .field("workflow", &self.workflow)
            .field("poll_interval_seconds", &self.poll_interval_seconds)
            .field(
                "drift_watch_interval_seconds",
                &self.drift_watch_interval_seconds,
            )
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
        let headers = crate::http::get_debug_headers(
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

/// Cached commit and declared config of the served reference.
pub(super) struct ServedConfig {
    /// Commit id the config was loaded from.
    sha: String,
    /// Declared config loaded from that commit's checkout.
    config: Arc<Config>,
}

/// State shared by every request of one service process.
pub struct ServeState {
    /// Settings of the process.
    pub arguments: ServeArguments,
    /// Operation log recording every accepted operation.
    ///
    /// Shared behind an `Arc` so background polling threads append
    /// through the same serialized instance as the request handlers.
    pub op_log: Arc<OpLog>,
    /// Synchronizer of the instance repository, serialized across requests.
    git_sync: Mutex<GitSync>,
    /// Last verified served commit and config, shared across requests and
    /// the drift watch.
    served_config: Mutex<Option<ServedConfig>>,
    /// Workflow dispatcher for apply operations, when configured.
    ///
    /// Shared behind an `Arc` so background polling threads can own a
    /// clone while requests keep borrowing the state.
    pub dispatcher: Option<std::sync::Arc<dyn WorkflowDispatcher + Send + Sync>>,
    /// Labels of targets the op log records as applied.
    ///
    /// Shared behind a mutex so background polling threads can record
    /// a succeeded run while requests keep borrowing the state.
    pub applied_labels: Arc<Mutex<BTreeSet<String>>>,
    /// Whether one apply execution owns the apply lifecycle.
    ///
    /// The execute handler takes the slot before reading the applied
    /// snapshot and the poll thread holds it until the terminal record,
    /// so executions serialize instead of completing out of order.
    pub apply_in_progress: Arc<Mutex<bool>>,
}

/// Handles one request against the service state and returns the response.
///
/// Authentication is checked inside, before routing and per route
/// scope: write routes require the write token, every other route
/// accepts the read token or the write token. An unconfigured (empty)
/// token never matches, so a process without tokens fails closed.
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
/// Each accepted connection is handled on its own thread and closed
/// after its request is answered, so a slow client cannot stall other
/// requests. A configured drift watch starts once the listener is bound.
pub fn run_server(state: ServeState) -> Result<(), ServeError> {
    let listener = bind_serve_listener(&state.arguments.bind_address)?;
    run_serve_loop(
        Arc::new(state),
        listener,
        Arc::new((Mutex::new(false), Condvar::new())),
    )
}

/// Binds the serve listener and spawns its loop on a background thread.
///
/// Binding happens before this returns, so the bound address is known
/// (and the port connectable) without reserving and rebinding a port.
/// The returned handle stops the loop and joins its thread.
pub fn start_serve_server(state: ServeState) -> Result<ServeServer, ServeError> {
    let listener = bind_serve_listener(&state.arguments.bind_address)?;
    let address = listener
        .local_addr()
        .map_err(|error| build_bind_error(&state.arguments.bind_address, &error))?;
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let thread_stop = Arc::clone(&stop);
    let handle = std::thread::spawn(move || run_serve_loop(Arc::new(state), listener, thread_stop));
    Ok(ServeServer {
        address,
        stop,
        handle: Some(handle),
    })
}

/// Running serve server whose listener loop runs on a background thread.
pub struct ServeServer {
    /// Address the listener is bound to, with the assigned port.
    address: SocketAddr,
    /// Signal asking the listener loop and the drift watch to stop.
    stop: Arc<(Mutex<bool>, Condvar)>,
    /// Thread running the listener loop, taken when it is joined.
    handle: Option<std::thread::JoinHandle<Result<(), ServeError>>>,
}

impl ServeServer {
    /// Returns the address the serve listener is bound to.
    pub fn get_address(&self) -> SocketAddr {
        self.address
    }

    /// Asks the listener loop to stop and joins its thread, returning
    /// the loop outcome.
    pub fn stop(mut self) -> Result<(), ServeError> {
        self.shutdown_serve_server()
    }

    /// Signals stop and joins the listener thread when it is still
    /// running. The loop polls the signal between accepts, so shutdown
    /// needs no wakeup connection.
    fn shutdown_serve_server(&mut self) -> Result<(), ServeError> {
        request_stop(&self.stop);
        match self.handle.take() {
            Some(handle) => match handle.join() {
                Ok(result) => result,
                Err(_panic) => Err(ServeError::new(keys::SERVE_THREAD_FAILED_MESSAGE)),
            },
            None => Ok(()),
        }
    }
}

impl Drop for ServeServer {
    /// Joins the listener thread so a dropped server never leaks it.
    fn drop(&mut self) {
        if self.handle.is_some() {
            let _joined = self.shutdown_serve_server();
        }
    }
}

/// Binds one serve listener at the given address.
fn bind_serve_listener(bind_address: &str) -> Result<TcpListener, ServeError> {
    TcpListener::bind(bind_address).map_err(|error| build_bind_error(bind_address, &error))
}

/// Builds the error reported when the serve listener cannot accept or
/// be configured for its loop.
fn build_accept_error(error: &std::io::Error) -> ServeError {
    ServeError::new(build_templated_text(
        keys::SERVE_ACCEPT_MESSAGE,
        &[(keys::ERROR_PLACEHOLDER, &get_strerror_text(error))],
    ))
}

/// Builds the error reported when the serve listener cannot bind.
fn build_bind_error(bind_address: &str, error: &std::io::Error) -> ServeError {
    ServeError::new(build_templated_text(
        keys::SERVE_BIND_MESSAGE,
        &[
            (keys::ADDRESS_PLACEHOLDER, bind_address),
            (keys::ERROR_PLACEHOLDER, &get_strerror_text(error)),
        ],
    ))
}

/// Runs the HTTP listener loop over one bound listener until it fails
/// or the stop signal is raised.
///
/// The listener is nonblocking and the stop signal is polled between
/// accepts, so a stop never depends on a wakeup connection succeeding;
/// accepted streams are put back in blocking mode for their handler.
fn run_serve_loop(
    state: Arc<ServeState>,
    listener: TcpListener,
    stop: Arc<(Mutex<bool>, Condvar)>,
) -> Result<(), ServeError> {
    listener
        .set_nonblocking(true)
        .map_err(|error| build_accept_error(&error))?;
    let mut watch_handle = start_drift_watch(&state, Arc::clone(&stop));
    loop {
        if is_stop_requested(&stop) {
            finish_drift_watch(&stop, watch_handle.take());
            return Ok(());
        }
        match listener.accept() {
            Ok((stream, _address)) => match stream.set_nonblocking(false) {
                Ok(_configured) => {
                    let connection_state = Arc::clone(&state);
                    std::thread::spawn(move || {
                        handle_connection(stream, &connection_state);
                    });
                }
                Err(error) => return fail_accept(&error, &stop, watch_handle.take()),
            },
            Err(error) => match is_retryable_accept_error(&error) {
                true => std::thread::sleep(std::time::Duration::from_millis(
                    keys::SERVE_ACCEPT_POLL_MILLIS,
                )),
                false => return fail_accept(&error, &stop, watch_handle.take()),
            },
        }
    }
}

/// Stops the drift watch and converts a fatal accept failure into `ServeError`.
fn fail_accept(
    error: &std::io::Error,
    stop: &Arc<(Mutex<bool>, Condvar)>,
    watch_handle: Option<std::thread::JoinHandle<()>>,
) -> Result<(), ServeError> {
    let failure = build_accept_error(error);
    finish_drift_watch(stop, watch_handle);
    Err(failure)
}

/// Asks the drift watch to stop and joins its thread when it runs.
fn finish_drift_watch(
    stop: &Arc<(Mutex<bool>, Condvar)>,
    watch_handle: Option<std::thread::JoinHandle<()>>,
) {
    request_stop(stop);
    if let Some(handle) = watch_handle {
        let _joined = handle.join();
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

/// Returns whether the request bearer token satisfies its route scope.
///
/// Write routes require the write token; every other route accepts the
/// read token or the write token, which is a superset of read scope.
fn is_authorized(state: &ServeState, request: &ServeHttpRequest) -> bool {
    let presented = get_bearer_token(request);
    match is_write_route(request) {
        true => token_matches(&presented, &state.arguments.write_token),
        false => {
            token_matches(&presented, &state.arguments.read_token)
                || token_matches(&presented, &state.arguments.write_token)
        }
    }
}

/// Returns whether one request targets a write-scope route.
fn is_write_route(request: &ServeHttpRequest) -> bool {
    request.path == keys::SERVE_APPLY_PATH && request.method == keys::HTTP_METHOD_POST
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
        keys::SERVE_DRIFT_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_drift_response(state),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_DIFF_PATH => match request.method == keys::HTTP_METHOD_GET {
            true => build_diff_response(state, request),
            false => build_method_not_allowed_response(),
        },
        keys::SERVE_APPLY_PATH => match request.method == keys::HTTP_METHOD_POST {
            true => build_apply_response(state, request),
            false => build_method_not_allowed_response(),
        },
        _ => build_error_response(keys::SERVE_HTTP_NOT_FOUND, keys::SERVE_NOT_FOUND_MESSAGE),
    }
}

/// Builds the state of one service process from its settings.
///
/// The instance repository is synchronized and the served reference
/// is resolved and checked out under the state directory, so startup
/// fails closed on an unreadable reference or config. Declared endpoints
/// reload the configured reference from the synchronized repository, so
/// the served config follows git while each request stays on one commit.
/// Applied labels are replayed from the op log, so a restart keeps
/// reporting what earlier apply runs completed.
pub fn build_serve_state(
    arguments: ServeArguments,
    dispatcher: Option<Arc<dyn WorkflowDispatcher + Send + Sync>>,
) -> Result<ServeState, ServeError> {
    let git_sync = GitSync::new(
        Box::new(SystemProcessRunner),
        arguments.repository_directory.clone(),
        arguments.remote_url.clone(),
    );
    let checkouts = arguments
        .state_directory
        .join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME);
    let sha = sync_served_reference(&git_sync, &arguments)?;
    let config = load_served_commit_config(&git_sync, &checkouts, &sha)?;
    let op_log = Arc::new(OpLog::new(
        arguments.state_directory.join(keys::OP_LOG_FILENAME),
    ));
    let applied_labels =
        collect_applied_labels(&op_log).map_err(|error| ServeError::new(error.0))?;
    Ok(ServeState {
        arguments,
        op_log,
        git_sync: Mutex::new(git_sync),
        served_config: Mutex::new(Some(ServedConfig { sha, config })),
        dispatcher,
        applied_labels: Arc::new(Mutex::new(applied_labels)),
        apply_in_progress: Arc::new(Mutex::new(false)),
    })
}

/// Synchronizes the instance repository and resolves the served reference.
pub(super) fn sync_served_reference(
    git_sync: &GitSync,
    arguments: &ServeArguments,
) -> Result<String, ServeError> {
    git_sync
        .ensure_repository()
        .map_err(|error| ServeError::new(error.0))?;
    git_sync
        .resolve_reference(&arguments.reference)
        .map_err(|error| ServeError::new(error.0))
}

/// Prepares one commit checkout and loads its declared config.
pub(super) fn prepare_checkout_config(
    git_sync: &GitSync,
    checkouts_directory: &Path,
    sha: &str,
) -> Result<(PathBuf, Arc<Config>), ServeError> {
    let checkout = checkouts_directory.join(sha);
    ensure_checkout_at(git_sync, &checkout, sha).map_err(|error| ServeError::new(error.0))?;
    let config_directory = get_checkout_config_directory(&checkout).map_err(ServeError::new)?;
    let config = load_config(&config_directory).map_err(|error| ServeError::new(error.0))?;
    Ok((checkout, Arc::new(config)))
}

/// Loads one commit config and prunes stale scratch checkouts.
pub(super) fn load_served_commit_config(
    git_sync: &GitSync,
    checkouts_directory: &Path,
    sha: &str,
) -> Result<Arc<Config>, ServeError> {
    let (_checkout, config) = prepare_checkout_config(git_sync, checkouts_directory, sha)?;
    let keep_names = [sha.to_string()];
    git_sync
        .prune_checkouts(checkouts_directory, &keep_names)
        .map_err(|error| ServeError::new(error.0))?;
    Ok(config)
}

/// Ensures one checkout directory sits cleanly at the given commit.
pub(super) fn ensure_checkout_at(
    git_sync: &GitSync,
    checkout: &Path,
    sha: &str,
) -> Result<(), GitSyncError> {
    match git_sync.is_checkout_at(checkout, sha) {
        true => Ok(()),
        false => git_sync
            .checkout_reference(sha, checkout)
            .map(|_checked_out_sha| ()),
    }
}

/// Loads the served reference config from the synchronized repository.
///
/// The repository is fetched and the reference resolved on every call so
/// declared endpoints follow git; the loaded config is cached by commit
/// id. Git operations are serialized by the state lock, and stale
/// scratch checkouts are pruned to the current commit.
pub(super) fn load_served_config(state: &ServeState) -> Result<Arc<Config>, ServeError> {
    let git_sync = state
        .git_sync
        .lock()
        .expect(keys::SERVE_GIT_SYNC_LOCK_MESSAGE);
    let sha = sync_served_reference(&git_sync, &state.arguments)?;
    let mut cached = state
        .served_config
        .lock()
        .expect(keys::SERVE_SERVED_CONFIG_LOCK_MESSAGE);
    if let Some(served) = cached.as_ref()
        && served.sha == sha
    {
        return Ok(Arc::clone(&served.config));
    }
    let checkouts = get_checkouts_directory(state);
    let config = load_served_commit_config(&git_sync, &checkouts, &sha)?;
    *cached = Some(ServedConfig {
        sha,
        config: Arc::clone(&config),
    });
    Ok(config)
}

/// Returns the checkout root of one service state.
pub(super) fn get_checkouts_directory(state: &ServeState) -> PathBuf {
    state
        .arguments
        .state_directory
        .join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME)
}

/// Returns the checkout names to keep during a prune.
///
/// The currently cached served commit is always kept alongside any
/// commit the caller is actively processing.
pub(super) fn get_checkout_keep_list(state: &ServeState, extra: &[String]) -> Vec<String> {
    let mut keep = extra.to_vec();
    if let Some(sha) = get_served_sha(state) {
        keep.push(sha);
    }
    keep
}

/// Returns the commit id of the cached served config, when loaded.
pub(super) fn get_served_sha(state: &ServeState) -> Option<String> {
    state
        .served_config
        .lock()
        .expect(keys::SERVE_SERVED_CONFIG_LOCK_MESSAGE)
        .as_ref()
        .map(|served| served.sha.clone())
}

/// Builds the declared targets of the current served reference config.
pub(super) fn build_declared_targets(state: &ServeState) -> Result<Vec<Target>, String> {
    let config = load_served_config(state).map_err(|error| error.0)?;
    resolve_targets(&config, &build_declared_selection()).map_err(|error| error.0)
}
