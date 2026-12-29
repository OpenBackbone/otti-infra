//! Shared helpers: constants and fixture config assembly.

pub mod constant;

use otti_infra::apply::OttiClientFactory;
use otti_infra::bundle::Bundle;
use otti_infra::config::{Config, load_config};
use otti_infra::constant as keys;
use otti_infra::error::{OttiError, TransportError};
use otti_infra::http::{HttpRequest, HttpRequester, HttpResponse};
use otti_infra::otti_client::OttiClient;
use otti_infra::process::{ProcessCommand, ProcessOutput, ProcessRunner};
use otti_infra::render_emitters::RenderedOutputs;
use otti_infra::ssh_transport::{RemoteResult, RemoteTransport};
use otti_infra::topology::Target;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Runs one git command in one directory, asserts success, returns trimmed stdout.
pub fn run_git_command(directory: &Path, arguments: &[String]) -> String {
    let output = std::process::Command::new(keys::GIT_PROGRAM)
        .arg(keys::GIT_CWD_ARG)
        .arg(directory)
        .args(arguments)
        .output()
        .expect("git runs");
    assert!(output.status.success(), "git command succeeds");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Runs one identity-carrying git command in one directory.
pub fn run_git_commit_command(directory: &Path, arguments: &[String]) {
    let name = format!(
        "{}{}{}",
        constant::GIT_USER_NAME_KEY,
        keys::ENV_EQUALS_SIGN,
        constant::GIT_SYNC_TEST_USER_NAME
    );
    let email = format!(
        "{}{}{}",
        constant::GIT_USER_EMAIL_KEY,
        keys::ENV_EQUALS_SIGN,
        constant::GIT_SYNC_TEST_USER_EMAIL
    );
    let mut full_arguments = vec![
        constant::GIT_CONFIG_FLAG.to_string(),
        name,
        constant::GIT_CONFIG_FLAG.to_string(),
        email,
    ];
    full_arguments.extend(arguments.iter().cloned());
    run_git_command(directory, &full_arguments);
}

/// Commits every change in one directory with one message.
pub fn commit_all_changes(directory: &Path, message: &str) {
    run_git_command(
        directory,
        &[
            keys::GIT_ADD_ARG.to_string(),
            constant::GIT_ALL_FLAG.to_string(),
        ],
    );
    run_git_commit_command(
        directory,
        &[
            constant::GIT_COMMIT_ARG.to_string(),
            constant::GIT_MESSAGE_ARG.to_string(),
            message.to_string(),
        ],
    );
}

/// Copies the example config into a fresh temp directory, then overlays the
/// variant's files (paths relative to the config root) when one is named.
pub fn build_example_config(variant: Option<&str>) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().expect("tempdir");
    copy_directory(
        &constant::fixture_directory(constant::EXAMPLE_CONFIG_NAME),
        directory.path(),
    );
    if let Some(variant_name) = variant {
        copy_directory(&constant::variant_directory(variant_name), directory.path());
    }
    let config_directory = directory.path().to_path_buf();
    (directory, config_directory)
}

/// Loads the synthetic example config, optionally overlaying one variant.
pub fn load_example_config(variant: Option<&str>) -> (tempfile::TempDir, Config) {
    let (directory, config_directory) = build_example_config(variant);
    let config = load_config(&config_directory).expect("example config loads");
    (directory, config)
}

/// Parses one YAML document into a JSON value.
pub fn parse_yaml_document(text: &str) -> serde_json::Value {
    serde_yaml::from_str(text).expect("YAML document parses")
}

/// Rewrites one document in a copied config directory after an in-memory edit.
pub fn edit_config_document(
    config_directory: &Path,
    relative_path: &str,
    edit: impl FnOnce(&mut serde_json::Value),
) {
    let path = config_directory.join(relative_path);
    let text = std::fs::read_to_string(&path).expect("config document reads");
    let mut document = parse_yaml_document(&text);
    edit(&mut document);
    let rendered = serde_yaml::to_string(&document).expect("edited document renders");
    std::fs::write(&path, rendered).expect("edited document writes");
}

/// Builds the example config after editing one document.
pub fn build_example_config_with_edit(
    relative_path: &str,
    edit: impl FnOnce(&mut serde_json::Value),
) -> (tempfile::TempDir, PathBuf) {
    let (directory, config_directory) = build_example_config(None);
    edit_config_document(&config_directory, relative_path, edit);
    (directory, config_directory)
}

/// Loads the example config after editing one document.
pub fn load_example_config_with_edit(
    relative_path: &str,
    edit: impl FnOnce(&mut serde_json::Value),
) -> (tempfile::TempDir, Config) {
    let (directory, config_directory) = build_example_config_with_edit(relative_path, edit);
    let config = load_config(&config_directory).expect("example config loads");
    (directory, config)
}

/// Reads one route entry fragment fixture as a JSON value.
pub fn read_route_entry(route_entry_name: &str) -> serde_json::Value {
    let path = constant::fixture_directory(constant::ROUTE_ENTRIES_DIRECTORY_NAME)
        .join(format!("{route_entry_name}{}", keys::YAML_SUFFIX));
    let text = std::fs::read_to_string(&path).expect("route entry reads");
    parse_yaml_document(&text)
}

/// Builds the example config with one route entry fixture appended.
pub fn build_example_config_with_route_entry(
    route_entry_name: &str,
) -> (tempfile::TempDir, PathBuf) {
    let entry = read_route_entry(route_entry_name);
    build_example_config_with_edit(keys::ROUTES_FILE, |document| {
        document
            .get_mut(keys::ROUTES_KEY)
            .and_then(serde_json::Value::as_array_mut)
            .expect("example routes list")
            .push(entry);
    })
}

/// Loads the example config with one route entry fixture appended.
pub fn load_example_config_with_route_entry(route_entry_name: &str) -> (tempfile::TempDir, Config) {
    let (directory, config_directory) = build_example_config_with_route_entry(route_entry_name);
    let config = load_config(&config_directory).expect("example config loads");
    (directory, config)
}

/// Reads one expected rendered artifact from a fixture directory.
pub fn read_expected_output(fixture_name: &str, relative_path: &str) -> String {
    let path = constant::fixture_directory(fixture_name).join(relative_path);
    std::fs::read_to_string(&path).expect("expected rendered output exists")
}

/// Asserts a rendered artifact equals its fixture byte-for-byte.
pub fn assert_rendered_output_matches(fixture_name: &str, relative_path: &str, rendered: &str) {
    let expected = read_expected_output(fixture_name, relative_path);
    assert_eq!(rendered, expected, "output {relative_path}");
}

/// Asserts a rendered YAML artifact equals its fixture document.
pub fn assert_rendered_yaml_matches(fixture_name: &str, relative_path: &str, rendered: &str) {
    let expected = parse_yaml_document(&read_expected_output(fixture_name, relative_path));
    assert_eq!(
        parse_yaml_document(rendered),
        expected,
        "output {relative_path}"
    );
}

/// Asserts a rendered artifact matches its fixture semantically for YAML paths.
pub fn assert_rendered_artifact_matches(fixture_name: &str, relative_path: &str, rendered: &str) {
    if relative_path.ends_with(keys::YAML_SUFFIX) || relative_path.ends_with(constant::YML_SUFFIX) {
        assert_rendered_yaml_matches(fixture_name, relative_path, rendered);
    } else {
        assert_rendered_output_matches(fixture_name, relative_path, rendered);
    }
}

/// Asserts every rendered artifact in an output set matches its fixture.
pub fn assert_rendered_outputs_match(fixture_name: &str, outputs: &RenderedOutputs) {
    for (relative_path, rendered) in outputs {
        assert_rendered_artifact_matches(fixture_name, relative_path, rendered);
    }
}

/// Recursively copies one fixture directory over a destination directory.
pub fn copy_directory(source: &Path, destination: &Path) {
    for entry in walk_files(source) {
        let relative = entry
            .strip_prefix(source)
            .expect("fixture entry under its root");
        let target = destination.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("create fixture parent");
        }
        std::fs::copy(&entry, &target).expect("copy fixture file");
    }
}

/// Lists every file under one directory, recursively.
fn walk_files(directory: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in std::fs::read_dir(&current).expect("read fixture dir") {
            let entry = entry.expect("fixture dir entry");
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

/// Builds the `load_config` error text for one hosts-document schema message.
pub fn get_hosts_document_error(config_directory: &Path, message: &str) -> String {
    let hosts_path = config_directory.join(otti_infra::constant::HOSTS_FILE);
    format!(
        "{}{}{}",
        hosts_path.display(),
        constant::ERROR_MESSAGE_SEPARATOR,
        message
    )
}

/// Loads the example config pointed at the bundle fixture blueprints.
pub fn load_bundle_config() -> Config {
    let mut config = load_config(&constant::fixture_directory(constant::EXAMPLE_CONFIG_NAME))
        .expect("example config loads");
    config.blueprint_directories = vec![get_bundle_blueprints()];
    config
}

/// Returns the bundle fixture repository root.
pub fn get_bundle_root() -> PathBuf {
    constant::fixture_directory(constant::BUNDLE_EXAMPLE_NAME)
}

/// Returns the bundle fixture blueprint overlay directory.
pub fn get_bundle_blueprints() -> PathBuf {
    get_bundle_root().join("platform").join("blueprints")
}

/// Reads every rendered example output into a rendered-outputs map.
pub fn read_rendered_outputs() -> RenderedOutputs {
    let root = constant::fixture_directory("rendered.example");
    let mut outputs = RenderedOutputs::new();
    collect_rendered_outputs(&root, &root, &mut outputs);
    outputs
}

/// Recursively collects rendered outputs under one directory.
fn collect_rendered_outputs(root: &Path, directory: &Path, outputs: &mut RenderedOutputs) {
    for entry in std::fs::read_dir(directory).expect("rendered dir reads") {
        let entry = entry.expect("rendered dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_rendered_outputs(root, &path, outputs);
        } else {
            let relative = path
                .strip_prefix(root)
                .expect("rendered file under its root")
                .display()
                .to_string();
            let text = std::fs::read_to_string(&path).expect("rendered file reads");
            outputs.insert(relative, text);
        }
    }
}

/// Builds the demo workload target of the example instance.
pub fn build_demo_target() -> Target {
    Target {
        kind: otti_infra::constant::TARGET_KIND_WORKLOAD.to_string(),
        name: constant::DEMO_PROJECT.to_string(),
        host_id: "worker-01".to_string(),
        host_alias: None,
        group: None,
        mode: otti_infra::constant::WORKLOAD_MODE_PIPELINE.to_string(),
    }
}

/// A scripted HTTP requester recording requests and replaying responses.
///
/// Shared behind `Arc<Mutex<...>>` so one fake serves both plain clients
/// and dispatchers holding `Box<dyn HttpRequester + Send + Sync>`.
pub struct FakeHttpRequester {
    /// Recorded requests, shared with the owning test.
    pub requests: Arc<Mutex<Vec<HttpRequest>>>,
    /// Scripted outcomes to replay in order.
    pub outcomes: Arc<Mutex<VecDeque<Result<HttpResponse, String>>>>,
}

impl HttpRequester for FakeHttpRequester {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.requests
            .lock()
            .expect("fake requests lock")
            .push(request.clone());
        self.outcomes
            .lock()
            .expect("fake outcomes lock")
            .pop_front()
            .unwrap_or_else(|| Err(constant::FAKE_HTTP_REQUESTER_EMPTY_MESSAGE.to_string()))
    }
}

/// Builds one fake requester with scripted outcomes and its recording.
pub fn build_fake_http_requester(
    outcomes: Vec<Result<HttpResponse, String>>,
) -> (FakeHttpRequester, Arc<Mutex<Vec<HttpRequest>>>) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let requester = FakeHttpRequester {
        requests: Arc::clone(&requests),
        outcomes: Arc::new(Mutex::new(VecDeque::from(outcomes))),
    };
    (requester, requests)
}

/// Reads the requests recorded by one fake requester.
pub fn read_recorded_http_requests(requests: &Arc<Mutex<Vec<HttpRequest>>>) -> Vec<HttpRequest> {
    requests.lock().expect("fake requests lock").clone()
}

/// Builds one scripted HTTP response with a raw body.
pub fn build_http_response(status: u16, body: Vec<u8>) -> Result<HttpResponse, String> {
    Ok(HttpResponse {
        status,
        body,
        headers: Vec::new(),
    })
}

/// Reads one Otti client case fixture by file name as bytes.
pub fn read_otti_client_case_bytes(file_name: &str) -> Vec<u8> {
    let path = constant::fixture_directory(constant::OTTI_CLIENT_CASES_NAME).join(file_name);
    std::fs::read(&path).expect("client case reads")
}

/// Builds successful scripted outcomes from Otti client fixture files.
pub fn build_otti_outcomes(fixture_files: &[&str]) -> Vec<Result<HttpResponse, String>> {
    let outcomes: Vec<Result<HttpResponse, String>> = fixture_files
        .iter()
        .map(|file_name| {
            build_http_response(
                otti_infra::constant::HTTP_OK_STATUS,
                read_otti_client_case_bytes(file_name),
            )
        })
        .collect();
    outcomes
}

/// One call recorded on the fake transport.
#[derive(Debug)]
pub enum RecordedCall {
    /// A remote script was run.
    Script(String),
    /// A bundle was staged.
    Stage {
        /// Remote bundle root argument.
        remote_dir: String,
        /// Target kind argument.
        kind: String,
        /// Target name argument.
        name: String,
    },
    /// A remote file was read.
    Read(String),
    /// A remote file was written.
    Write {
        /// Remote path argument.
        path: String,
        /// Content argument as text.
        content: String,
        /// Mode argument.
        mode: String,
    },
    /// Redaction values were registered.
    Redactions(Vec<String>),
    /// Current remote files were fetched.
    Current {
        /// Remote bundle root argument.
        remote_dir: String,
        /// Target kind argument.
        kind: String,
        /// Target name argument.
        name: String,
    },
}

/// A fake `RemoteTransport` replaying the Python oracle's recorded calls.
pub struct FakeTransport {
    force_sudo: Cell<bool>,
    /// Recorded transport calls.
    pub calls: RefCell<Vec<RecordedCall>>,
    host_env: Option<String>,
    current_files: BTreeMap<String, Vec<u8>>,
    ps_output: String,
    script_error: Option<String>,
    current_error: Option<String>,
}

impl FakeTransport {
    /// Builds a fake transport with one host env text and no current files.
    pub fn new(host_env: Option<&str>) -> Self {
        Self {
            force_sudo: Cell::new(false),
            calls: RefCell::new(Vec::new()),
            host_env: host_env.map(str::to_string),
            current_files: BTreeMap::new(),
            ps_output: read_apply_ps_fixture(constant::APPLY_PS_HEALTHY_FILE),
            script_error: None,
            current_error: None,
        }
    }

    /// Builds a fake transport reporting one compose ps fixture file.
    pub fn new_with_ps_fixture(host_env: Option<&str>, ps_fixture: &str) -> Self {
        Self {
            ps_output: read_apply_ps_fixture(ps_fixture),
            ..Self::new(host_env)
        }
    }

    /// Builds a fake transport whose remote scripts fail with one message.
    pub fn new_failing(host_env: Option<&str>, message: &str) -> Self {
        Self {
            script_error: Some(message.to_string()),
            ..Self::new(host_env)
        }
    }

    /// Builds a fake transport whose current-files fetch fails with one message.
    pub fn new_with_current_error(message: &str) -> Self {
        Self {
            current_error: Some(message.to_string()),
            ..Self::new(None)
        }
    }

    /// Builds a fake transport serving one set of current remote files.
    pub fn with_current_files(current_files: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            current_files,
            ..Self::new(None)
        }
    }
}

/// Reads one compose ps fixture of the apply cases.
fn read_apply_ps_fixture(file_name: &str) -> String {
    let path = constant::fixture_directory(constant::APPLY_CASES_NAME).join(file_name);
    std::fs::read_to_string(&path).expect("compose ps fixture reads")
}

impl RemoteTransport for FakeTransport {
    fn get_force_sudo(&self) -> bool {
        self.force_sudo.get()
    }

    fn set_force_sudo(&self, force_sudo: bool) {
        self.force_sudo.set(force_sudo);
    }

    fn add_redactions(&self, values: &[&str]) {
        let recorded: Vec<String> = values.iter().map(|value| value.to_string()).collect();
        self.calls
            .borrow_mut()
            .push(RecordedCall::Redactions(recorded));
    }

    fn run_script(
        &self,
        script: &str,
        _stdin_bytes: Option<&[u8]>,
        _check: bool,
        _redact_values: &[&str],
    ) -> Result<RemoteResult, TransportError> {
        self.calls
            .borrow_mut()
            .push(RecordedCall::Script(script.to_string()));
        if let Some(message) = &self.script_error {
            return Err(TransportError::new(message.clone()));
        }
        Ok(RemoteResult {
            returncode: 0,
            stdout: self.ps_output.clone(),
            stderr: String::new(),
        })
    }

    fn stage_bundle(
        &self,
        remote_dir: &str,
        target: &Target,
        _bundle: &Bundle,
    ) -> Result<(), TransportError> {
        self.calls.borrow_mut().push(RecordedCall::Stage {
            remote_dir: remote_dir.to_string(),
            kind: target.kind.clone(),
            name: target.name.clone(),
        });
        Ok(())
    }

    fn get_current_files(
        &self,
        remote_dir: &str,
        target: &Target,
    ) -> Result<BTreeMap<String, Vec<u8>>, TransportError> {
        self.calls.borrow_mut().push(RecordedCall::Current {
            remote_dir: remote_dir.to_string(),
            kind: target.kind.clone(),
            name: target.name.clone(),
        });
        if let Some(message) = &self.current_error {
            return Err(TransportError::new(message.clone()));
        }
        Ok(self.current_files.clone())
    }

    fn read_remote_file(&self, path: &str) -> Result<Option<String>, TransportError> {
        self.calls
            .borrow_mut()
            .push(RecordedCall::Read(path.to_string()));
        Ok(self.host_env.clone())
    }

    fn write_remote_file(
        &self,
        path: &str,
        content: &[u8],
        mode: &str,
        _redact_values: &[&str],
    ) -> Result<(), TransportError> {
        self.calls.borrow_mut().push(RecordedCall::Write {
            path: path.to_string(),
            content: String::from_utf8_lossy(content).into_owned(),
            mode: mode.to_string(),
        });
        Ok(())
    }
}

/// Builds an Otti client factory recording requests against scripted outcomes.
pub fn build_fake_otti_factory(
    requests: Arc<Mutex<Vec<HttpRequest>>>,
    outcomes: Vec<Result<HttpResponse, String>>,
) -> impl FnMut(&str, &str) -> Result<OttiClient, OttiError> {
    let outcomes = Arc::new(Mutex::new(VecDeque::from(outcomes)));
    move |server_url: &str, token: &str| {
        let requester = FakeHttpRequester {
            requests: Arc::clone(&requests),
            outcomes: Arc::clone(&outcomes),
        };
        OttiClient::with_requester(
            server_url,
            token,
            otti_infra::constant::DEFAULT_TIMEOUT_SECONDS,
            Box::new(requester),
        )
    }
}

/// Writes the scripted Otti token file into one directory and returns its path.
pub fn write_scripted_token_file(directory: &Path) -> PathBuf {
    let token_path = directory.join("token.txt");
    std::fs::write(
        &token_path,
        format!(" {} \n", constant::SCRIPTED_OTTI_TOKEN),
    )
    .expect("token writes");
    token_path
}

/// Recorded requests of one scripted Otti server, shared with its test.
pub type ScriptedOttiRequests = Arc<Mutex<Vec<HttpRequest>>>;

/// Builds scripted Otti outcomes and a recording factory for lifecycle tests.
pub fn build_scripted_otti_factory(
    fixture_files: &[&str],
) -> (ScriptedOttiRequests, Box<OttiClientFactory<'static>>) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let outcomes = build_otti_outcomes(fixture_files);
    let factory = build_fake_otti_factory(Arc::clone(&requests), outcomes);
    (
        requests,
        Box::new(factory) as Box<OttiClientFactory<'static>>,
    )
}

/// Records commands and replays programmed outputs, instead of running processes.
pub struct FakeProcessRunner {
    /// Shared recorder behind the runner.
    pub state: Arc<Mutex<FakeProcessState>>,
}

/// Mutable recorder behind one fake process runner.
pub struct FakeProcessState {
    /// Commands received, in order.
    pub commands: Vec<ProcessCommand>,
    /// Outputs replayed in order.
    pub outputs: VecDeque<Result<ProcessOutput, String>>,
}

impl ProcessRunner for FakeProcessRunner {
    fn run_command(&self, command: &ProcessCommand) -> Result<ProcessOutput, TransportError> {
        let mut state = self.state.lock().expect("fake state locks");
        state.commands.push(command.clone());
        match state.outputs.pop_front() {
            Some(Ok(output)) => Ok(output),
            Some(Err(message)) => Err(TransportError::new(message)),
            None => Ok(build_process_output(0, b"", b"")),
        }
    }
}

/// Locks one fake runner's recorded state.
pub fn lock_fake_state(
    state: &Arc<Mutex<FakeProcessState>>,
) -> std::sync::MutexGuard<'_, FakeProcessState> {
    state.lock().expect("fake state locks")
}

/// Builds one raw process output.
pub fn build_process_output(returncode: i32, stdout: &[u8], stderr: &[u8]) -> ProcessOutput {
    ProcessOutput {
        returncode,
        stdout: stdout.to_vec(),
        stderr: stderr.to_vec(),
    }
}

/// Builds a fake process runner holding the given outputs.
pub fn build_fake_process_runner(
    outputs: Vec<Result<ProcessOutput, String>>,
) -> (FakeProcessRunner, Arc<Mutex<FakeProcessState>>) {
    let state = Arc::new(Mutex::new(FakeProcessState {
        commands: Vec::new(),
        outputs: outputs.into_iter().collect(),
    }));
    let runner = FakeProcessRunner {
        state: Arc::clone(&state),
    };
    (runner, state)
}

/// Returns the fake repository root holding the Alloy template and blueprint fixtures.
pub fn repository_root() -> std::path::PathBuf {
    constant::fixture_directory(constant::REPOSITORY_EXAMPLE_NAME)
}
