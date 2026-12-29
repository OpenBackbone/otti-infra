//! SSH transport, deterministic bundle staging and remote command helpers.
//!
//! Ported from otti-platform `platform/apply/ssh_transport.py` (Apache-2.0).

use crate::bundle::{
    Bundle, parse_env, split_env_lines, strip_python_whitespace, unquote_env_value,
};
use crate::constant as keys;
use crate::error::TransportError;
use crate::render_emitters::build_templated_text;
use crate::topology::Target;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};

#[cfg(not(unix))]
use std::process::ChildStdin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;

#[cfg(unix)]
use mio::unix::pipe::{Receiver, Sender};

#[cfg(unix)]
use std::os::unix::io::AsRawFd;

/// Decoded output of one remote command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteResult {
    /// Remote command exit code.
    pub returncode: i32,
    /// Decoded standard output.
    pub stdout: String,
    /// Decoded standard error.
    pub stderr: String,
}

/// Raw output of one spawned process, before text decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutput {
    /// Process exit code.
    pub returncode: i32,
    /// Captured standard output bytes.
    pub stdout: Vec<u8>,
    /// Captured standard error bytes.
    pub stderr: Vec<u8>,
}

/// One local process to run, with optional stdin, working directory and timeout.
///
/// Deliberately has no `Debug` implementation: stdin may carry file contents
/// that must not leak into logs through a formatted command.
#[derive(Clone, PartialEq, Eq)]
pub struct ProcessCommand {
    /// Program and arguments to run.
    pub argv: Vec<String>,
    /// Bytes fed to the process standard input, when any.
    pub stdin_bytes: Option<Vec<u8>>,
    /// Working directory for the process, when it needs a specific one.
    pub working_directory: Option<PathBuf>,
    /// Timeout in seconds after which the process is abandoned, when any.
    pub timeout_seconds: Option<u64>,
}

/// Runs one local process (the `ssh` invocation, or a git revision lookup).
pub trait ProcessRunner {
    /// Runs one command and captures its output.
    fn run_command(&self, command: &ProcessCommand) -> Result<ProcessOutput, TransportError>;
}

/// Process runner spawning real local processes.
pub struct SystemProcessRunner;

impl ProcessRunner for SystemProcessRunner {
    fn run_command(&self, command: &ProcessCommand) -> Result<ProcessOutput, TransportError> {
        run_system_command(command)
    }
}

/// Remote operations the apply orchestration drives on one host.
pub trait RemoteTransport {
    /// Returns whether sudo is forced on this transport.
    fn get_force_sudo(&self) -> bool;
    /// Forces sudo on this transport.
    fn set_force_sudo(&self, force_sudo: bool);
    /// Registers secret strings scrubbed from future errors.
    fn add_redactions(&self, values: &[&str]);
    /// Runs one remote shell script and returns its decoded output.
    fn run_script(
        &self,
        script: &str,
        stdin_bytes: Option<&[u8]>,
        check: bool,
        redact_values: &[&str],
    ) -> Result<RemoteResult, TransportError>;
    /// Atomically stages a bundle and removes stale managed files.
    fn stage_bundle(
        &self,
        remote_dir: &str,
        target: &Target,
        bundle: &Bundle,
    ) -> Result<(), TransportError>;
    /// Fetches current managed files over SSH, never reading host `.env`.
    fn get_current_files(
        &self,
        remote_dir: &str,
        target: &Target,
    ) -> Result<BTreeMap<String, Vec<u8>>, TransportError>;
    /// Returns one remote file's text, or `None` when it does not exist.
    fn read_remote_file(&self, path: &str) -> Result<Option<String>, TransportError>;
    /// Atomically writes one remote file from stdin bytes with a private mode.
    fn write_remote_file(
        &self,
        path: &str,
        content: &[u8],
        mode: &str,
        redact_values: &[&str],
    ) -> Result<(), TransportError>;
}

/// SSH transport for one configured host.
pub struct SshTransport {
    host: Value,
    host_id: String,
    ssh_key: Option<String>,
    ssh_options: Vec<String>,
    force_sudo: Cell<bool>,
    redaction_values: RefCell<HashSet<String>>,
    runner: Box<dyn ProcessRunner>,
    preamble: String,
}

impl SshTransport {
    /// Creates a transport running real `ssh` processes for one host.
    pub fn new(
        host: &Value,
        ssh_key: Option<&str>,
        ssh_options: &[String],
        force_sudo: bool,
    ) -> Result<Self, TransportError> {
        Self::with_process_runner(
            host,
            ssh_key,
            ssh_options,
            force_sudo,
            Box::new(SystemProcessRunner),
        )
    }

    /// Creates a transport running commands through a given process runner.
    pub fn with_process_runner(
        host: &Value,
        ssh_key: Option<&str>,
        ssh_options: &[String],
        force_sudo: bool,
        runner: Box<dyn ProcessRunner>,
    ) -> Result<Self, TransportError> {
        resolve_ssh_endpoint(host)?;
        Ok(Self {
            host: host.clone(),
            host_id: get_host_id(host),
            ssh_key: ssh_key.map(str::to_string),
            ssh_options: ssh_options.to_vec(),
            force_sudo: Cell::new(force_sudo),
            redaction_values: RefCell::new(HashSet::new()),
            runner,
            preamble: build_remote_preamble(force_sudo),
        })
    }

    /// Returns the ssh argv for one remote script.
    pub fn build_command(&self, remote_script: &str) -> Result<Vec<String>, TransportError> {
        build_ssh_command(
            &self.host,
            remote_script,
            self.ssh_key.as_deref(),
            &self.ssh_options,
        )
    }

    /// Runs one ssh command through the process runner.
    fn run_process(
        &self,
        script: &str,
        stdin_bytes: Option<&[u8]>,
    ) -> Result<ProcessOutput, TransportError> {
        let argv = self.build_command(script)?;
        self.runner.run_command(&ProcessCommand {
            argv,
            stdin_bytes: stdin_bytes.map(<[u8]>::to_vec),
            working_directory: None,
            timeout_seconds: None,
        })
    }

    /// Builds one bounded, secret-free transport failure message.
    fn build_error_message(
        &self,
        action: &str,
        returncode: i32,
        stderr: &[u8],
        redact_values: &[&str],
    ) -> String {
        let mut combined: HashSet<String> = self.redaction_values.borrow().clone();
        for value in redact_values {
            if !value.is_empty() {
                combined.insert(value.to_string());
            }
        }
        let sanitized = sanitize_error_detail(&decode_output_text(stderr), &combined);
        let mut detail = strip_python_whitespace(&sanitized).to_string();
        if detail.chars().count() > keys::TRANSPORT_ERROR_DETAIL_LIMIT {
            detail = detail
                .chars()
                .take(keys::TRANSPORT_ERROR_DETAIL_LIMIT)
                .collect();
            detail.push_str(keys::TRANSPORT_ERROR_DETAIL_SUFFIX);
        }
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!("{}{}", keys::TRANSPORT_ERROR_DETAIL_SEPARATOR, detail)
        };
        build_templated_text(
            keys::TRANSPORT_ERROR_MESSAGE,
            &[
                (keys::ACTION_PLACEHOLDER, action),
                (keys::HOST_PLACEHOLDER, &self.host_id),
                (keys::CODE_PLACEHOLDER, &returncode.to_string()),
                (keys::SUFFIX_PLACEHOLDER, &suffix),
            ],
        )
    }
}

impl RemoteTransport for SshTransport {
    fn get_force_sudo(&self) -> bool {
        self.force_sudo.get()
    }

    fn set_force_sudo(&self, force_sudo: bool) {
        // The preamble stays the one captured at construction, as in Python:
        // later force-sudo changes apply to scripts built from the flag.
        self.force_sudo.set(force_sudo);
    }

    fn add_redactions(&self, values: &[&str]) {
        let mut registered = self.redaction_values.borrow_mut();
        for value in values {
            if !value.is_empty() {
                registered.insert(value.to_string());
            }
        }
    }

    fn run_script(
        &self,
        script: &str,
        stdin_bytes: Option<&[u8]>,
        check: bool,
        redact_values: &[&str],
    ) -> Result<RemoteResult, TransportError> {
        let output = self.run_process(script, stdin_bytes)?;
        let result = RemoteResult {
            returncode: output.returncode,
            stdout: decode_output_text(&output.stdout),
            stderr: decode_output_text(&output.stderr),
        };
        if check && result.returncode != 0 {
            return Err(TransportError::new(self.build_error_message(
                keys::REMOTE_COMMAND_ACTION,
                result.returncode,
                &output.stderr,
                redact_values,
            )));
        }
        Ok(result)
    }

    fn stage_bundle(
        &self,
        remote_dir: &str,
        target: &Target,
        bundle: &Bundle,
    ) -> Result<(), TransportError> {
        let directory = get_target_directory(remote_dir, target);
        let script = build_templated_text(
            keys::STAGE_BUNDLE_SCRIPT_TEMPLATE,
            &[
                (keys::PREAMBLE_PLACEHOLDER, &self.preamble),
                (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(&directory)),
            ],
        );
        let tar_bytes = bundle.build_tar_bytes();
        let output = self.run_process(&script, Some(&tar_bytes))?;
        if output.returncode != 0 {
            return Err(TransportError::new(self.build_error_message(
                keys::BUNDLE_STAGING_ACTION,
                output.returncode,
                &output.stderr,
                &[],
            )));
        }
        Ok(())
    }

    fn get_current_files(
        &self,
        remote_dir: &str,
        target: &Target,
    ) -> Result<BTreeMap<String, Vec<u8>>, TransportError> {
        let directory = get_target_directory(remote_dir, target);
        let script = build_templated_text(
            keys::READ_CURRENT_FILES_SCRIPT_TEMPLATE,
            &[
                (keys::PREAMBLE_PLACEHOLDER, &self.preamble),
                (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(&directory)),
            ],
        );
        let output = self.run_process(&script, None)?;
        if output.returncode != 0 {
            return Err(TransportError::new(self.build_error_message(
                keys::REMOTE_FILE_COLLECTION_ACTION,
                output.returncode,
                &output.stderr,
                &[],
            )));
        }
        if output.stdout.is_empty() {
            return Ok(BTreeMap::new());
        }
        parse_remote_tar(&output.stdout).map_err(|error| {
            TransportError::new(build_templated_text(
                keys::REMOTE_ARCHIVE_ERROR_MESSAGE,
                &[
                    (keys::HOST_PLACEHOLDER, &self.host_id),
                    (keys::ERROR_PLACEHOLDER, &error),
                ],
            ))
        })
    }

    fn read_remote_file(&self, path: &str) -> Result<Option<String>, TransportError> {
        let script = build_templated_text(
            keys::READ_REMOTE_FILE_SCRIPT_TEMPLATE,
            &[
                (keys::PREAMBLE_PLACEHOLDER, &self.preamble),
                (keys::PATH_PLACEHOLDER, &quote_shell_value(path)),
            ],
        );
        let output = self.run_process(&script, None)?;
        if output.returncode == keys::REMOTE_FILE_MISSING_RETURNCODE {
            return Ok(None);
        }
        if output.returncode != 0 {
            return Err(TransportError::new(self.build_error_message(
                keys::REMOTE_FILE_READ_ACTION,
                output.returncode,
                &output.stderr,
                &[],
            )));
        }
        match std::str::from_utf8(&output.stdout) {
            Ok(text) => Ok(Some(text.to_string())),
            Err(_) => Err(TransportError::new(build_templated_text(
                keys::REMOTE_FILE_NOT_UTF8_MESSAGE,
                &[
                    (keys::PATH_PLACEHOLDER, path),
                    (keys::HOST_PLACEHOLDER, &self.host_id),
                ],
            ))),
        }
    }

    fn write_remote_file(
        &self,
        path: &str,
        content: &[u8],
        mode: &str,
        redact_values: &[&str],
    ) -> Result<(), TransportError> {
        let mode_value = validate_remote_file_mode(mode)?;
        let mut file_redactions: Vec<String> = redact_values
            .iter()
            .map(|value| value.to_string())
            .collect();
        file_redactions.extend(get_env_redact_values(content, false));
        let redaction_refs: Vec<&str> = file_redactions.iter().map(String::as_str).collect();
        self.add_redactions(&redaction_refs);
        let parent = get_parent_directory(path);
        let script = build_templated_text(
            keys::WRITE_REMOTE_FILE_SCRIPT_TEMPLATE,
            &[
                (keys::PREAMBLE_PLACEHOLDER, &self.preamble),
                (keys::PATH_PLACEHOLDER, &quote_shell_value(path)),
                (keys::PARENT_PLACEHOLDER, &quote_shell_value(&parent)),
                (keys::MODE_PLACEHOLDER, &mode_value),
            ],
        );
        let output = self.run_process(&script, Some(content))?;
        if output.returncode != 0 {
            return Err(TransportError::new(self.build_error_message(
                keys::REMOTE_FILE_WRITE_ACTION,
                output.returncode,
                &output.stderr,
                &redaction_refs,
            )));
        }
        Ok(())
    }
}

/// Returns the SSH user and address for a host, preferring deploy config.
pub fn resolve_ssh_endpoint(host: &Value) -> Result<(String, String), TransportError> {
    let host_id = get_host_id(host);
    let source = match host.get(keys::DEPLOY_KEY) {
        Some(value) if !value.is_null() => Some(value),
        _ => host.get(keys::SSH_KEY).filter(|value| !value.is_null()),
    };
    let Some(source) = source else {
        return Err(TransportError::new(build_templated_text(
            keys::HOST_NO_DEPLOY_CONFIG_MESSAGE,
            &[(keys::HOST_PLACEHOLDER, &host_id)],
        )));
    };
    let address_key = source.get(keys::ADDRESS_KEY);
    let address_value = address_key.and_then(Value::as_str).and_then(|key| {
        host.get(keys::ADDRESSES_KEY)
            .and_then(|addresses| addresses.get(key))
    });
    let address = match address_value {
        Some(Value::String(text)) => text.clone(),
        Some(other) => convert_json_scalar_or_none(Some(other)),
        None => {
            return Err(TransportError::new(build_templated_text(
                keys::HOST_NO_ADDRESS_MESSAGE,
                &[
                    (keys::HOST_PLACEHOLDER, &host_id),
                    (
                        keys::ADDRESS_PLACEHOLDER,
                        &convert_json_scalar_or_none(address_key),
                    ),
                ],
            )));
        }
    };
    let user = match source.get(keys::USER_KEY) {
        Some(Value::String(text)) => text.clone(),
        Some(other @ (Value::Number(_) | Value::Bool(_))) => {
            convert_json_scalar_or_none(Some(other))
        }
        _ => {
            return Err(TransportError::new(build_templated_text(
                keys::HOST_NO_USER_MESSAGE,
                &[(keys::HOST_PLACEHOLDER, &host_id)],
            )));
        }
    };
    Ok((user, address))
}

/// Builds the ssh argv for one host and remote command string.
pub fn build_ssh_command(
    host: &Value,
    remote_script: &str,
    ssh_key: Option<&str>,
    ssh_options: &[String],
) -> Result<Vec<String>, TransportError> {
    let (user, address) = resolve_ssh_endpoint(host)?;
    let mut command = vec![
        keys::SSH_PROGRAM.to_string(),
        keys::SSH_OPTION_FLAG.to_string(),
        keys::SSH_BATCH_MODE_OPTION.to_string(),
        keys::SSH_OPTION_FLAG.to_string(),
        keys::SSH_CONNECT_TIMEOUT_OPTION.to_string(),
        keys::SSH_OPTION_FLAG.to_string(),
        keys::SSH_STRICT_HOST_KEY_OPTION.to_string(),
    ];
    let identity_file = match ssh_key {
        Some(key) if !key.is_empty() => Some(key.to_string()),
        _ => get_host_identity_file(host),
    };
    if let Some(identity_file) = identity_file {
        command.push(keys::SSH_IDENTITY_FLAG.to_string());
        command.push(expand_home_path(&identity_file));
    }
    for option in ssh_options {
        command.push(keys::SSH_OPTION_FLAG.to_string());
        command.push(option.clone());
    }
    command.push(format!(
        "{}{}{}",
        user,
        keys::SSH_DESTINATION_SEPARATOR,
        address
    ));
    command.push(remote_script.to_string());
    Ok(command)
}

/// Returns the absolute remote directory for one target.
pub fn get_target_directory(remote_dir: &str, target: &Target) -> String {
    let base = remote_dir.trim_end_matches(keys::PATH_SEPARATOR);
    format!(
        "{}{}{}",
        base,
        keys::PATH_SEPARATOR,
        target.remote_directory()
    )
}

/// Returns a POSIX shell preamble defining `PRIV`, `DOCKER` and invoker ids.
pub fn build_remote_preamble(force_sudo: bool) -> String {
    let force = match force_sudo {
        true => "1",
        false => "0",
    };
    build_templated_text(
        keys::REMOTE_PREAMBLE_TEMPLATE,
        &[(keys::FORCE_PLACEHOLDER, force)],
    )
}

/// Returns a shell-quoted form of one value, like Python `shlex.quote`.
pub fn quote_shell_value(value: &str) -> String {
    if value.is_empty() {
        return keys::SHELL_EMPTY_QUOTED_VALUE.to_string();
    }
    if value
        .chars()
        .all(|character| keys::SHELL_SAFE_CHARACTERS.contains(character))
    {
        return value.to_string();
    }
    format!(
        "{}{}{}",
        keys::SINGLE_QUOTE,
        value.replace(keys::SINGLE_QUOTE, keys::SHELL_QUOTE_ESCAPE),
        keys::SINGLE_QUOTE
    )
}

/// Returns env values from content that must not appear in errors.
pub fn get_env_redact_values(content: &[u8], all_values: bool) -> Vec<String> {
    let text = String::from_utf8_lossy(content).into_owned();
    let parsed = match parse_env(&text) {
        Ok(values) => values,
        Err(_) => parse_env_fallback(&text),
    };
    let pattern = get_secret_key_name_cache();
    let mut ordered_keys: Vec<&String> = Vec::new();
    for raw_line in split_env_lines(&text) {
        let stripped = strip_python_whitespace(&raw_line);
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        let Some(equals_index) = stripped.find(keys::ENV_EQUALS_SIGN) else {
            continue;
        };
        let key = strip_python_whitespace(&stripped[..equals_index]);
        if let Some(parsed_key) = parsed.keys().find(|candidate| candidate.as_str() == key)
            && !ordered_keys.contains(&parsed_key)
        {
            ordered_keys.push(parsed_key);
        }
    }
    for parsed_key in parsed.keys() {
        if !ordered_keys.contains(&parsed_key) {
            ordered_keys.push(parsed_key);
        }
    }
    let mut values = Vec::new();
    for key in ordered_keys {
        let raw_value = &parsed[key];
        if !all_values && !pattern.is_match(key) {
            continue;
        }
        let stripped = strip_python_whitespace(raw_value);
        if !stripped.is_empty() {
            values.push(stripped.to_string());
        }
        let unquoted = unquote_env_value(raw_value);
        let unquoted = strip_python_whitespace(&unquoted);
        if !unquoted.is_empty() && unquoted != stripped {
            values.push(unquoted.to_string());
        }
    }
    values
}

/// Parses a managed-files manifest into relative paths.
pub fn parse_manifest(content: &[u8]) -> Result<Vec<String>, TransportError> {
    let text = match std::str::from_utf8(content) {
        Ok(text) => text,
        Err(error) => {
            return Err(TransportError::new(build_templated_text(
                keys::MANIFEST_NOT_UTF8_MESSAGE,
                &[(keys::ERROR_PLACEHOLDER, &error.to_string())],
            )));
        }
    };
    let mut paths = Vec::new();
    for raw_line in split_env_lines(text) {
        let raw_line = raw_line.as_str();
        if !raw_line.is_empty() {
            paths.push(validate_managed_path(raw_line)?);
        }
    }
    Ok(paths)
}

/// Runs one system process, capturing stdin, stdout, stderr and timeout.
fn run_system_command(command: &ProcessCommand) -> Result<ProcessOutput, TransportError> {
    let program_text = command
        .argv
        .first()
        .map(String::as_str)
        .unwrap_or_default()
        .to_string();
    let mut child = spawn_system_process(command, &program_text)?;
    let mut threads = start_process_io_threads(command, &mut child);
    let deadline = command
        .timeout_seconds
        .map(|seconds| Instant::now() + Duration::from_secs(seconds));
    let status =
        match wait_for_process_status(&mut child, deadline, &program_text, command.timeout_seconds)
        {
            Ok(status) => status,
            Err(error) => {
                threads.cancel_io.store(true, Ordering::Relaxed);
                return Err(error);
            }
        };
    collect_process_output(
        status,
        &mut threads,
        deadline,
        &program_text,
        command.timeout_seconds,
    )
}

/// Spawns the child process for one runner command.
fn spawn_system_process(
    command: &ProcessCommand,
    program_text: &str,
) -> Result<std::process::Child, TransportError> {
    let Some((program, arguments)) = command.argv.split_first() else {
        return Err(build_spawn_error(program_text, "empty argv"));
    };
    let mut process = Command::new(program);
    process.args(arguments);
    match command.stdin_bytes {
        Some(_) => {
            process.stdin(Stdio::piped());
        }
        None => {
            process.stdin(Stdio::null());
        }
    }
    process.stdout(Stdio::piped());
    process.stderr(Stdio::piped());
    if let Some(working_directory) = &command.working_directory {
        process.current_dir(working_directory);
    }
    match process.spawn() {
        Ok(child) => Ok(child),
        Err(error) => Err(build_spawn_error(program_text, &error.to_string())),
    }
}

/// Handle set for the three IO threads of one running child.
struct ProcessIoThreads {
    /// Thread writing the child stdin.
    stdin_handle: Option<std::thread::JoinHandle<()>>,
    /// Thread reading the child stdout.
    stdout_handle: Option<std::thread::JoinHandle<Vec<u8>>>,
    /// Thread reading the child stderr.
    stderr_handle: Option<std::thread::JoinHandle<Vec<u8>>>,
    /// Set on timeout so IO threads stop between chunks and release pipes.
    cancel_io: Arc<AtomicBool>,
}

/// Token registered for the single pipe of each IO poller.
#[cfg(unix)]
const PROCESS_IO_TOKEN: mio::Token = mio::Token(0);

/// Starts the stdin writer and stdout/stderr reader threads for one child.
///
/// On unix the parent pipe ends are converted to mio ends and set
/// non-blocking after spawn: only the parent descriptions change flags, so
/// the child's pipe ends keep blocking semantics.
#[cfg(unix)]
fn start_process_io_threads(
    command: &ProcessCommand,
    child: &mut std::process::Child,
) -> ProcessIoThreads {
    let cancel_io = Arc::new(AtomicBool::new(false));
    let stdin_handle = match (&command.stdin_bytes, child.stdin.take()) {
        (Some(bytes), Some(stdin)) => {
            let owned = bytes.clone();
            let cancelled = Arc::clone(&cancel_io);
            let sender = Sender::from(stdin);
            let polled = sender.set_nonblocking(true).is_ok();
            Some(std::thread::spawn(move || {
                if polled {
                    write_process_input_polled(sender, &owned, &cancelled);
                } else {
                    write_process_input_blocking(sender, &owned, &cancelled);
                }
            }))
        }
        _ => None,
    };
    let stdout_cancelled = Arc::clone(&cancel_io);
    let stdout_handle = child.stdout.take().map(|stdout| {
        let receiver = Receiver::from(stdout);
        let polled = receiver.set_nonblocking(true).is_ok();
        std::thread::spawn(move || {
            if polled {
                read_pipe_polled(receiver, &stdout_cancelled)
            } else {
                read_pipe_blocking(receiver, &stdout_cancelled)
            }
        })
    });
    let stderr_cancelled = Arc::clone(&cancel_io);
    let stderr_handle = child.stderr.take().map(|stderr| {
        let receiver = Receiver::from(stderr);
        let polled = receiver.set_nonblocking(true).is_ok();
        std::thread::spawn(move || {
            if polled {
                read_pipe_polled(receiver, &stderr_cancelled)
            } else {
                read_pipe_blocking(receiver, &stderr_cancelled)
            }
        })
    });
    ProcessIoThreads {
        stdin_handle,
        stdout_handle,
        stderr_handle,
        cancel_io,
    }
}

/// Starts the stdin writer and stdout/stderr reader threads for one child.
#[cfg(not(unix))]
fn start_process_io_threads(
    command: &ProcessCommand,
    child: &mut std::process::Child,
) -> ProcessIoThreads {
    let cancel_io = Arc::new(AtomicBool::new(false));
    let stdin_handle = match (&command.stdin_bytes, child.stdin.take()) {
        (Some(bytes), Some(stdin)) => {
            let owned = bytes.clone();
            let cancelled = Arc::clone(&cancel_io);
            Some(std::thread::spawn(move || {
                write_process_input(stdin, &owned, &cancelled);
            }))
        }
        _ => None,
    };
    let stdout_cancelled = Arc::clone(&cancel_io);
    let stdout_handle = child
        .stdout
        .take()
        .map(|stdout| std::thread::spawn(move || read_pipe_to_end(stdout, &stdout_cancelled)));
    let stderr_cancelled = Arc::clone(&cancel_io);
    let stderr_handle = child
        .stderr
        .take()
        .map(|stderr| std::thread::spawn(move || read_pipe_to_end(stderr, &stderr_cancelled)));
    ProcessIoThreads {
        stdin_handle,
        stdout_handle,
        stderr_handle,
        cancel_io,
    }
}

/// Writes process input through a polled non-blocking pipe until done.
///
/// mio readiness is edge-triggered, so each writable event drains writes
/// until `WouldBlock`; cancellation is checked between polls (10 ms) and
/// between writes, releasing the input and pipe promptly on timeout.
#[cfg(unix)]
fn write_process_input_polled(mut input: Sender, bytes: &[u8], cancelled: &AtomicBool) {
    let Ok(mut poll) = mio::Poll::new() else {
        write_process_input_blocking(input, bytes, cancelled);
        return;
    };
    let fd = input.as_raw_fd();
    if poll
        .registry()
        .register(
            &mut mio::unix::SourceFd(&fd),
            PROCESS_IO_TOKEN,
            mio::Interest::WRITABLE,
        )
        .is_err()
    {
        write_process_input_blocking(input, bytes, cancelled);
        return;
    }
    let mut events = mio::Events::with_capacity(1);
    let mut offset = 0;
    while offset < bytes.len() {
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        match poll.poll(
            &mut events,
            Some(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS)),
        ) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        if !events.iter().any(|event| event.token() == PROCESS_IO_TOKEN) {
            continue;
        }
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            let end = (offset + keys::PROCESS_IO_CHUNK_BYTES).min(bytes.len());
            match input.write(&bytes[offset..end]) {
                Ok(0) => return,
                Ok(count) => {
                    offset += count;
                    if offset >= bytes.len() {
                        return;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
        }
    }
}

/// Writes process input in chunks, stopping when IO is cancelled.
fn write_process_input_blocking<W: Write>(mut input: W, bytes: &[u8], cancelled: &AtomicBool) {
    let mut offset = 0;
    while offset < bytes.len() {
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        let end = (offset + keys::PROCESS_IO_CHUNK_BYTES).min(bytes.len());
        match input.write(&bytes[offset..end]) {
            Ok(0) => return,
            Ok(count) => offset += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS));
            }
            Err(_) => return,
        }
    }
}

/// Writes process input on non-unix platforms.
#[cfg(not(unix))]
fn write_process_input(stdin: ChildStdin, bytes: &[u8], cancelled: &AtomicBool) {
    write_process_input_blocking(stdin, bytes, cancelled);
}

/// Reads one pipe to its end through a polled non-blocking pipe.
///
/// mio readiness is edge-triggered, so each readable event drains reads
/// until `WouldBlock`; cancellation is checked between polls (10 ms) and
/// between reads, dropping the accumulated buffer on timeout.
#[cfg(unix)]
fn read_pipe_polled(mut pipe: Receiver, cancelled: &AtomicBool) -> Vec<u8> {
    let Ok(mut poll) = mio::Poll::new() else {
        return read_pipe_blocking(pipe, cancelled);
    };
    let fd = pipe.as_raw_fd();
    if poll
        .registry()
        .register(
            &mut mio::unix::SourceFd(&fd),
            PROCESS_IO_TOKEN,
            mio::Interest::READABLE,
        )
        .is_err()
    {
        return read_pipe_blocking(pipe, cancelled);
    }
    let mut events = mio::Events::with_capacity(1);
    let mut buffer = Vec::new();
    let mut chunk = [0u8; keys::PROCESS_IO_CHUNK_BYTES];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Vec::new();
        }
        match poll.poll(
            &mut events,
            Some(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS)),
        ) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return buffer,
        }
        if cancelled.load(Ordering::Relaxed) {
            return Vec::new();
        }
        if !events.iter().any(|event| event.token() == PROCESS_IO_TOKEN) {
            continue;
        }
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Vec::new();
            }
            match pipe.read(&mut chunk) {
                Ok(0) => return buffer,
                Ok(count) => buffer.extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return buffer,
            }
        }
    }
}

/// Reads one pipe to its end with blocking reads, stopping between chunks.
fn read_pipe_blocking<R: Read>(mut pipe: R, cancelled: &AtomicBool) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; keys::PROCESS_IO_CHUNK_BYTES];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Vec::new();
        }
        match pipe.read(&mut chunk) {
            Ok(0) => return buffer,
            Ok(count) => buffer.extend_from_slice(&chunk[..count]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS));
            }
            Err(_) => return buffer,
        }
    }
}

/// Reads one pipe to its end on non-unix platforms.
#[cfg(not(unix))]
fn read_pipe_to_end<R: Read>(pipe: R, cancelled: &AtomicBool) -> Vec<u8> {
    read_pipe_blocking(pipe, cancelled)
}

/// Builds the timeout failure for one process.
fn build_timeout_error(program_text: &str, timeout_seconds: Option<u64>) -> TransportError {
    TransportError::new(build_templated_text(
        keys::PROCESS_TIMEOUT_MESSAGE,
        &[
            (keys::PROGRAM_PLACEHOLDER, program_text),
            (
                keys::SECONDS_PLACEHOLDER,
                &timeout_seconds.unwrap_or_default().to_string(),
            ),
        ],
    ))
}

/// Waits for one child to exit, killing it at the deadline.
fn wait_for_process_status(
    child: &mut std::process::Child,
    deadline: Option<Instant>,
    program_text: &str,
    timeout_seconds: Option<u64>,
) -> Result<ExitStatus, TransportError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if deadline.is_some_and(|limit| Instant::now() >= limit) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(build_timeout_error(program_text, timeout_seconds));
                }
                std::thread::sleep(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS));
            }
            Err(error) => return Err(build_spawn_error(program_text, &error.to_string())),
        }
    }
}

/// Returns whether one thread finished before the deadline.
fn wait_for_thread<T>(handle: &std::thread::JoinHandle<T>, deadline: Option<Instant>) -> bool {
    match deadline {
        None => true,
        Some(limit) => loop {
            if handle.is_finished() {
                return true;
            }
            if Instant::now() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(keys::PROCESS_WAIT_POLL_MILLIS));
        },
    }
}

/// Fails with the timeout error when one thread outlives the deadline.
///
/// On timeout the shared cancellation flag is set so the remaining IO
/// threads stop between chunks instead of buffering output indefinitely.
fn ensure_thread_finished<T>(
    handle: &Option<std::thread::JoinHandle<T>>,
    cancelled: &AtomicBool,
    deadline: Option<Instant>,
    program_text: &str,
    timeout_seconds: Option<u64>,
) -> Result<(), TransportError> {
    match handle {
        Some(handle) if !wait_for_thread(handle, deadline) => {
            cancelled.store(true, Ordering::Relaxed);
            Err(build_timeout_error(program_text, timeout_seconds))
        }
        _ => Ok(()),
    }
}

/// Collects one finished child's output, honouring the deadline throughout.
///
/// A descendant that inherited an output pipe can outlive the child and
/// keep a reader thread past EOF; the join therefore stops at the deadline
/// and cancels IO so the threaded readers release their pipes instead of
/// waiting forever, matching subprocess timeouts.
fn collect_process_output(
    status: ExitStatus,
    threads: &mut ProcessIoThreads,
    deadline: Option<Instant>,
    program_text: &str,
    timeout_seconds: Option<u64>,
) -> Result<ProcessOutput, TransportError> {
    ensure_thread_finished(
        &threads.stdin_handle,
        &threads.cancel_io,
        deadline,
        program_text,
        timeout_seconds,
    )?;
    if let Some(handle) = threads.stdin_handle.take() {
        let _ = handle.join();
    }
    ensure_thread_finished(
        &threads.stdout_handle,
        &threads.cancel_io,
        deadline,
        program_text,
        timeout_seconds,
    )?;
    ensure_thread_finished(
        &threads.stderr_handle,
        &threads.cancel_io,
        deadline,
        program_text,
        timeout_seconds,
    )?;
    let stdout = threads
        .stdout_handle
        .take()
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stderr = threads
        .stderr_handle
        .take()
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    Ok(ProcessOutput {
        returncode: get_returncode(&status),
        stdout,
        stderr,
    })
}

/// Builds one process spawn failure message.
fn build_spawn_error(program: &str, error: &str) -> TransportError {
    TransportError::new(build_templated_text(
        keys::PROCESS_SPAWN_ERROR_MESSAGE,
        &[
            (keys::PROGRAM_PLACEHOLDER, program),
            (keys::ERROR_PLACEHOLDER, error),
        ],
    ))
}

/// Returns the exit code of one finished process, negative when signalled.
fn get_returncode(status: &ExitStatus) -> i32 {
    match status.code() {
        Some(code) => code,
        None => get_signal_returncode(status),
    }
}

/// Returns the negative signal number of one signal-terminated process.
#[cfg(unix)]
fn get_signal_returncode(status: &ExitStatus) -> i32 {
    match status.signal() {
        Some(signal) => -signal,
        None => -1,
    }
}

/// Returns the negative signal number of one signal-terminated process.
#[cfg(not(unix))]
fn get_signal_returncode(_status: &ExitStatus) -> i32 {
    -1
}

/// Returns the display host id of one host document.
fn get_host_id(host: &Value) -> String {
    match host.get(keys::ID_KEY) {
        None => keys::UNKNOWN_HOST_ID.to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(other @ (Value::Number(_) | Value::Bool(_) | Value::Null)) => {
            convert_json_scalar_or_none(Some(other))
        }
        Some(_) => keys::UNKNOWN_HOST_ID.to_string(),
    }
}

/// Renders one JSON scalar the way Python `str()` would, when it is a scalar.
pub(crate) fn convert_json_scalar_text(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::Bool(true)) => Some(keys::PYTHON_TRUE_VALUE.to_string()),
        Some(Value::Bool(false)) => Some(keys::PYTHON_FALSE_VALUE.to_string()),
        Some(Value::Number(number)) => Some(number.to_string()),
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

/// Renders one JSON scalar the way Python `str()` would, `None` included.
fn convert_json_scalar_or_none(value: Option<&Value>) -> String {
    convert_json_scalar_text(value).unwrap_or_else(|| keys::PYTHON_NONE_VALUE.to_string())
}

/// Returns the host `identity_file` text, when ssh config declares one.
fn get_host_identity_file(host: &Value) -> Option<String> {
    let identity = host
        .get(keys::SSH_KEY)
        .and_then(|ssh| ssh.get(keys::IDENTITY_FILE_KEY))?;
    match identity {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) if number.as_f64().is_some_and(|number| number != 0.0) => {
            Some(number.to_string())
        }
        Value::Bool(true) => Some(keys::PYTHON_TRUE_VALUE.to_string()),
        _ => None,
    }
}

/// Expands a leading `~` of one path from `$HOME`, like `Path.expanduser`.
pub(crate) fn expand_home_path(path: &str) -> String {
    if path != keys::CURRENT_HOME_DIRECTORY && !path.starts_with(keys::TILDE_HOME_PREFIX) {
        return path.to_string();
    }
    match std::env::var(keys::HOME_ENVIRONMENT_VARIABLE) {
        Ok(home) if !home.is_empty() => {
            format!("{}{}", home, &path[keys::CURRENT_HOME_DIRECTORY.len()..])
        }
        _ => path.to_string(),
    }
}

/// Returns the POSIX parent directory of one path, `/` when it has none.
fn get_parent_directory(path: &str) -> String {
    let head = match path.rfind(keys::PATH_SEPARATOR) {
        Some(index) => &path[..=index],
        None => "",
    };
    let head = match head.chars().any(|character| character != '/') {
        true => head.trim_end_matches(keys::PATH_SEPARATOR),
        false => head,
    };
    match head.is_empty() {
        true => keys::PATH_SEPARATOR.to_string(),
        false => head.to_string(),
    }
}

/// Returns a validated octal mode string for one remote file.
fn validate_remote_file_mode(mode: &str) -> Result<String, TransportError> {
    let is_valid = keys::REMOTE_FILE_MODE_LENGTHS.contains(&mode.len())
        && mode
            .chars()
            .all(|character| ('0'..='7').contains(&character));
    match is_valid {
        true => Ok(mode.to_string()),
        false => Err(TransportError::new(build_templated_text(
            keys::INVALID_REMOTE_FILE_MODE_MESSAGE,
            &[(keys::MODE_PLACEHOLDER, mode)],
        ))),
    }
}

/// Returns whether one path matches the Python safe-managed-path pattern.
fn is_safe_managed_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(keys::PATH_SEPARATOR)
        && !path.contains(keys::LINE_ENDING)
        && !path
            .split(keys::PATH_SEPARATOR)
            .any(|segment| segment == keys::PARENT_DIRECTORY_SEGMENT)
}

/// Returns a safe manifest path or fails with a transport error.
fn validate_managed_path(relative_path: &str) -> Result<String, TransportError> {
    if relative_path.is_empty() {
        return Err(TransportError::new(keys::MANAGED_MANIFEST_EMPTY_MESSAGE));
    }
    if relative_path.contains(keys::LINE_ENDING) || relative_path.contains(keys::CARRIAGE_RETURN) {
        return Err(TransportError::new(
            keys::MANAGED_MANIFEST_LINE_BREAK_MESSAGE,
        ));
    }
    if relative_path.starts_with(keys::PATH_SEPARATOR)
        || relative_path.contains(keys::SINGLE_BACKSLASH)
        || !is_safe_managed_path(relative_path)
    {
        return Err(TransportError::new(build_templated_text(
            keys::MANAGED_MANIFEST_UNSAFE_MESSAGE,
            &[(keys::PATH_PLACEHOLDER, relative_path)],
        )));
    }
    Ok(relative_path.to_string())
}

/// Decodes process output bytes to text, replacing invalid sequences.
fn decode_output_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Removes explicit secrets and common credential patterns from error text.
fn sanitize_error_detail(text: &str, redact_values: &HashSet<String>) -> String {
    let mut sorted: Vec<&String> = redact_values
        .iter()
        .filter(|value| !value.is_empty())
        .collect();
    sorted.sort_by_key(|value| std::cmp::Reverse(value.chars().count()));
    let mut detail = text.to_string();
    for value in sorted {
        detail = detail.replace(value.as_str(), keys::REDACTED_TEXT);
    }
    detail = get_authorization_bearer_cache()
        .replace_all(&detail, |captures: &regex::Captures| {
            format!("{}{}", &captures[1], keys::REDACTED_TEXT)
        })
        .into_owned();
    detail = get_secret_assignment_cache()
        .replace_all(&detail, |captures: &regex::Captures| {
            format!("{}{}", &captures[1], keys::REDACTED_TEXT)
        })
        .into_owned();
    detail
}

/// Parses env text line by line, for content `parse_env` rejects.
fn parse_env_fallback(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for raw_line in split_env_lines(text) {
        let stripped = strip_python_whitespace(&raw_line);
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        let Some(equals_index) = stripped.find(keys::ENV_EQUALS_SIGN) else {
            continue;
        };
        let key = strip_python_whitespace(&stripped[..equals_index]);
        let value =
            strip_python_whitespace(&stripped[equals_index + keys::ENV_EQUALS_SIGN.len()..]);
        values.insert(key.to_string(), value.to_string());
    }
    values
}

/// Returns the compiled Authorization bearer pattern.
fn get_authorization_bearer_cache() -> &'static regex::Regex {
    keys::AUTHORIZATION_BEARER_CACHE.get_or_init(|| {
        regex::Regex::new(keys::AUTHORIZATION_BEARER_PATTERN).expect("bearer pattern")
    })
}

/// Returns the compiled secret assignment pattern.
fn get_secret_assignment_cache() -> &'static regex::Regex {
    keys::SECRET_ASSIGNMENT_CACHE
        .get_or_init(|| regex::Regex::new(keys::SECRET_ASSIGNMENT_PATTERN).expect("secret pattern"))
}

/// Returns the compiled secret-bearing env key name pattern.
fn get_secret_key_name_cache() -> &'static regex::Regex {
    keys::SECRET_KEY_NAME_CACHE.get_or_init(|| {
        regex::Regex::new(keys::SECRET_KEY_NAME_PATTERN).expect("secret key pattern")
    })
}

/// Parses one remote tar archive of managed files, skipping unsafe names.
fn parse_remote_tar(data: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    if data.is_empty() {
        return Err(keys::TAR_EMPTY_FILE_MESSAGE.to_string());
    }
    let mut reader = TarReader::new(data);
    let mut files = BTreeMap::new();
    let mut extracted_total: usize = 0;
    loop {
        match reader.next_member() {
            Ok(Some(member)) => {
                if !is_regular_tar_type(member.type_flag) {
                    continue;
                }
                if let Some(processed) = process_remote_file_name(&member.name) {
                    let remaining_budget = keys::TAR_EXTRACTION_LIMIT_BYTES - extracted_total;
                    let content = extract_tar_member(data, &member, remaining_budget);
                    match extracted_total.checked_add(content.len()) {
                        Some(total) if total <= keys::TAR_EXTRACTION_LIMIT_BYTES => {
                            extracted_total = total;
                            files.insert(processed, content);
                        }
                        _ => {
                            files.entry(processed).or_default();
                        }
                    }
                }
            }
            Ok(None) => break,
            Err(error) => return Err(error),
        }
    }
    Ok(files)
}

/// Returns whether one tar type flag denotes a regular file member.
fn is_regular_tar_type(type_flag: u8) -> bool {
    type_flag == keys::TAR_TYPE_REGULAR
        || type_flag == keys::TAR_TYPE_LEGACY_REGULAR
        || type_flag == keys::TAR_TYPE_CONTIGUOUS
        || type_flag == keys::TAR_TYPE_GNU_SPARSE
}

/// Returns whether one tar type flag is in CPython's supported set.
fn is_supported_tar_type(type_flag: u8) -> bool {
    keys::TAR_SUPPORTED_TYPE_FLAGS.contains(&type_flag)
}

/// One tar member collected from an archive, before name filtering.
struct TarMember {
    /// Member name after prefix, GNU longname and PAX processing.
    name: String,
    /// Type flag byte of the member.
    type_flag: u8,
    /// Logical member size after PAX and sparse processing.
    size: i128,
    /// Byte offset of the member data in the archive.
    offset_data: usize,
    /// Sparse segments `(offset, byte_count)`, when the member is sparse.
    sparse_segments: Option<Vec<(i128, i128)>>,
    /// Old GNU sparse structures collected from the header block.
    sparse_structs: Vec<(i128, i128)>,
    /// Whether sparse structures continue in extension blocks.
    sparse_is_extended: bool,
    /// Original (real) size recorded by an old GNU sparse header.
    sparse_original_size: i128,
}

/// Ways reading one tar header can fail, mirroring CPython tarfile errors.
enum TarHeaderError {
    /// Read returned no bytes at all.
    Empty,
    /// Read returned an all-zero end-of-archive block.
    EndOfFile,
    /// Read returned a partial header block.
    Truncated,
    /// Header content is invalid; carries the CPython message text.
    Invalid(String),
    /// A following header after a PAX or GNU longname header is invalid.
    Subsequent(String),
}

impl TarHeaderError {
    /// Returns the CPython message text of this header error.
    fn get_message(&self) -> String {
        match self {
            TarHeaderError::Empty => keys::TAR_EMPTY_HEADER_MESSAGE.to_string(),
            TarHeaderError::EndOfFile => keys::TAR_END_OF_FILE_MESSAGE.to_string(),
            TarHeaderError::Truncated => keys::TAR_TRUNCATED_HEADER_MESSAGE.to_string(),
            TarHeaderError::Invalid(message) | TarHeaderError::Subsequent(message) => {
                message.clone()
            }
        }
    }

    /// Builds an invalid-header error with the standard message.
    fn build_invalid_header_error() -> Self {
        TarHeaderError::Invalid(keys::TAR_INVALID_HEADER_MESSAGE.to_string())
    }
}

/// Sequential tar reader mirroring CPython `TarFile.next()` behavior.
struct TarReader<'a> {
    /// Whole archive bytes.
    data: &'a [u8],
    /// Position of the next unread byte.
    position: usize,
    /// Byte offset where the next member header starts, as CPython tracks it.
    offset: i128,
    /// Global PAX headers applied to every following member.
    global_headers: Vec<(String, String)>,
}

impl<'a> TarReader<'a> {
    /// Creates a reader over one archive's bytes.
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            position: 0,
            offset: 0,
            global_headers: Vec::new(),
        }
    }

    /// Returns the next member, or `None` when the archive ends.
    ///
    /// Header failures raise only before the first member, exactly like
    /// CPython: later failures end the archive silently, except failures
    /// of a header following a PAX or GNU longname header.
    fn next_member(&mut self) -> Result<Option<TarMember>, String> {
        if self.offset != self.position as i128 {
            if self.offset == 0 {
                return Ok(None);
            }
            if self.offset < 0 || self.offset > self.data.len() as i128 {
                return Err(keys::TAR_TRUNCATED_DATA_MESSAGE.to_string());
            }
            self.position = self.offset as usize;
        }
        match self.read_member() {
            Ok(member) => Ok(Some(member)),
            Err(TarHeaderError::EndOfFile) => Ok(None),
            Err(TarHeaderError::Subsequent(message)) => Err(message),
            Err(error) => match self.offset == 0 {
                true => Err(error.get_message()),
                false => Ok(None),
            },
        }
    }

    /// Reads blocks for `size` bytes, advancing past what was read.
    fn read_padded_blocks(&mut self, size: i128) -> &'a [u8] {
        let start = self.position;
        let available = &self.data[start..];
        if size < 0 {
            self.position = self.data.len();
            return available;
        }
        let padded = block_tar_size(size);
        let taken = match padded >= available.len() as i128 {
            true => available.len(),
            false => padded as usize,
        };
        self.position = start + taken;
        &available[..taken]
    }

    /// Reads one member starting at the current position (`fromtarfile`).
    fn read_member(&mut self) -> Result<TarMember, TarHeaderError> {
        let start = self.position;
        let available = &self.data[start..];
        let taken = keys::TAR_BLOCK_SIZE.min(available.len());
        let block = &available[..taken];
        let mut member = parse_tar_header_block(block)?;
        self.position = start + taken;
        member.offset_data = self.position;
        self.process_member(member)
    }

    /// Dispatches on the member type like CPython `_proc_member`.
    fn process_member(&mut self, member: TarMember) -> Result<TarMember, TarHeaderError> {
        match member.type_flag {
            keys::TAR_TYPE_GNU_LONGNAME | keys::TAR_TYPE_GNU_LONGLINK => {
                self.process_gnu_long(member)
            }
            keys::TAR_TYPE_GNU_SPARSE => self.process_sparse(member),
            keys::TAR_TYPE_PAX | keys::TAR_TYPE_PAX_GLOBAL | keys::TAR_TYPE_PAX_SOLARIS => {
                self.process_pax(member)
            }
            _ => self.process_builtin(member),
        }
    }

    /// Handles a builtin (or unknown) member like CPython `_proc_builtin`.
    fn process_builtin(&mut self, mut member: TarMember) -> Result<TarMember, TarHeaderError> {
        member.offset_data = self.position;
        if is_regular_tar_type(member.type_flag) || !is_supported_tar_type(member.type_flag) {
            self.offset = member.offset_data as i128 + block_tar_size(member.size);
        } else {
            self.offset = member.offset_data as i128;
        }
        let global_headers = self.global_headers.clone();
        apply_pax_headers(&mut member, &global_headers)?;
        if member.type_flag == keys::TAR_TYPE_DIRECTORY {
            member.name = member
                .name
                .trim_end_matches(keys::PATH_SEPARATOR)
                .to_string();
        }
        Ok(member)
    }

    /// Handles a GNU longname/longlink member like CPython `_proc_gnulong`.
    fn process_gnu_long(&mut self, member: TarMember) -> Result<TarMember, TarHeaderError> {
        let buffer = self.read_padded_blocks(member.size);
        let mut next = self
            .read_member()
            .map_err(|error| TarHeaderError::Subsequent(error.get_message()))?;
        if member.type_flag == keys::TAR_TYPE_GNU_LONGNAME {
            next.name = decode_tar_cstring(buffer);
        }
        if next.type_flag == keys::TAR_TYPE_DIRECTORY && next.name.ends_with(keys::PATH_SEPARATOR) {
            next.name.pop();
        }
        Ok(next)
    }

    /// Handles an old GNU sparse member like CPython `_proc_sparse`.
    fn process_sparse(&mut self, mut member: TarMember) -> Result<TarMember, TarHeaderError> {
        let mut structs = std::mem::take(&mut member.sparse_structs);
        let mut is_extended = member.sparse_is_extended;
        while is_extended {
            let taken = keys::TAR_BLOCK_SIZE.min(self.data.len() - self.position);
            let block = &self.data[self.position..self.position + taken];
            self.position += taken;
            if block.len() < keys::TAR_BLOCK_SIZE {
                return Err(TarHeaderError::build_invalid_header_error());
            }
            let mut field_position = 0;
            for _ in 0..keys::TAR_SPARSE_EXTENSION_STRUCT_COUNT {
                let segment_offset = parse_tar_number(
                    &block[field_position..field_position + 2 * keys::TAR_SPARSE_FIELD_SIZE],
                )?;
                let segment_size = parse_tar_number(
                    &block[field_position + keys::TAR_SPARSE_FIELD_SIZE
                        ..field_position + 2 * keys::TAR_SPARSE_FIELD_SIZE],
                )?;
                if segment_offset != 0 && segment_size != 0 {
                    structs.push((segment_offset, segment_size));
                }
                field_position += 2 * keys::TAR_SPARSE_FIELD_SIZE;
            }
            is_extended = block[keys::TAR_SPARSE_EXTENSION_FLAG_OFFSET] != 0;
        }
        member.offset_data = self.position;
        self.offset = member.offset_data as i128 + block_tar_size(member.size);
        member.size = member.sparse_original_size;
        member.sparse_segments = Some(structs);
        Ok(member)
    }

    /// Handles PAX extended/global headers like CPython `_proc_pax`.
    fn process_pax(&mut self, member: TarMember) -> Result<TarMember, TarHeaderError> {
        let is_global = member.type_flag == keys::TAR_TYPE_PAX_GLOBAL;
        let buffer = self.read_padded_blocks(member.size);
        let records = parse_pax_records(buffer)?;
        let mut headers = self.global_headers.clone();
        for (keyword, value) in &records {
            set_pax_header(&mut headers, keyword.clone(), value.clone());
        }
        if is_global {
            self.global_headers = headers.clone();
        }
        let mut next = self
            .read_member()
            .map_err(|error| TarHeaderError::Subsequent(error.get_message()))?;
        process_pax_sparse_headers(&mut next, &headers, &records, self)?;
        if !is_global {
            apply_pax_headers(&mut next, &headers)?;
            if find_pax_header(&headers, keys::TAR_PAX_SIZE_KEYWORD).is_some() {
                let mut offset = next.offset_data as i128;
                if is_regular_tar_type(next.type_flag) || !is_supported_tar_type(next.type_flag) {
                    offset += block_tar_size(next.size);
                }
                self.offset = offset;
            }
        }
        Ok(next)
    }

    /// Reads the version 1.0 sparse map at the current position.
    fn read_sparse_map_10(&mut self) -> Result<Vec<(i128, i128)>, TarHeaderError> {
        let mut buffer: Vec<u8> = Vec::new();
        let mut needed: Option<i128> = None;
        let mut numbers: Vec<i128> = Vec::new();
        loop {
            if buffer.is_empty() {
                let taken = keys::TAR_BLOCK_SIZE.min(self.data.len() - self.position);
                buffer.extend_from_slice(&self.data[self.position..self.position + taken]);
                self.position += taken;
                if taken == 0 && needed.is_none() {
                    return Err(TarHeaderError::build_invalid_header_error());
                }
            }
            let Some(newline_index) = buffer.iter().position(|byte| *byte == b'\n') else {
                if self.position >= self.data.len() {
                    return Err(TarHeaderError::build_invalid_header_error());
                }
                let taken = keys::TAR_BLOCK_SIZE.min(self.data.len() - self.position);
                buffer.extend_from_slice(&self.data[self.position..self.position + taken]);
                self.position += taken;
                continue;
            };
            let line: Vec<u8> = buffer.drain(..=newline_index).collect();
            let text = String::from_utf8_lossy(&line[..line.len() - 1]).into_owned();
            let number = parse_python_integer(&text)
                .ok_or_else(TarHeaderError::build_invalid_header_error)?;
            match needed {
                None => needed = Some(number),
                Some(count) => {
                    numbers.push(number);
                    if numbers.len() as i128 >= count * 2 {
                        break;
                    }
                }
            }
        }
        Ok(numbers
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| (pair[0], pair[1]))
            .collect())
    }
}

/// Parses one 512-byte tar header block like CPython `TarInfo.frombuf`.
fn parse_tar_header_block(block: &[u8]) -> Result<TarMember, TarHeaderError> {
    if block.is_empty() {
        return Err(TarHeaderError::Empty);
    }
    if block.len() != keys::TAR_BLOCK_SIZE {
        return Err(TarHeaderError::Truncated);
    }
    if block.iter().all(|byte| *byte == 0) {
        return Err(TarHeaderError::EndOfFile);
    }
    let checksum_field =
        &block[keys::TAR_CHECKSUM_OFFSET..keys::TAR_CHECKSUM_OFFSET + keys::TAR_SHORT_FIELD_SIZE];
    let stored_checksum = parse_tar_number(checksum_field)?;
    if stored_checksum != tar_unsigned_checksum(block)
        && stored_checksum != tar_signed_checksum(block)
    {
        return Err(TarHeaderError::Invalid(
            keys::TAR_BAD_CHECKSUM_MESSAGE.to_string(),
        ));
    }
    let mut name = decode_tar_cstring(&block[..keys::TAR_NAME_FIELD_SIZE]);
    let _mode = parse_tar_number(
        &block[keys::TAR_MODE_OFFSET..keys::TAR_MODE_OFFSET + keys::TAR_SHORT_FIELD_SIZE],
    )?;
    let _uid = parse_tar_number(
        &block[keys::TAR_UID_OFFSET..keys::TAR_UID_OFFSET + keys::TAR_SHORT_FIELD_SIZE],
    )?;
    let _gid = parse_tar_number(
        &block[keys::TAR_GID_OFFSET..keys::TAR_GID_OFFSET + keys::TAR_SHORT_FIELD_SIZE],
    )?;
    let size = parse_tar_number(
        &block[keys::TAR_SIZE_OFFSET..keys::TAR_SIZE_OFFSET + keys::TAR_LONG_FIELD_SIZE],
    )?;
    let _mtime = parse_tar_number(
        &block[keys::TAR_MTIME_OFFSET..keys::TAR_MTIME_OFFSET + keys::TAR_LONG_FIELD_SIZE],
    )?;
    let mut type_flag = block[keys::TAR_TYPE_OFFSET];
    let _dev_major = parse_tar_number(
        &block[keys::TAR_DEVMAJOR_OFFSET..keys::TAR_DEVMAJOR_OFFSET + keys::TAR_DEVICE_FIELD_SIZE],
    )?;
    let _dev_minor = parse_tar_number(
        &block[keys::TAR_DEVMINOR_OFFSET..keys::TAR_DEVMINOR_OFFSET + keys::TAR_DEVICE_FIELD_SIZE],
    )?;
    let prefix = decode_tar_cstring(
        &block[keys::TAR_PREFIX_OFFSET..keys::TAR_PREFIX_OFFSET + keys::TAR_PREFIX_FIELD_SIZE],
    );
    if type_flag == keys::TAR_TYPE_LEGACY_REGULAR && name.ends_with(keys::PATH_SEPARATOR) {
        type_flag = keys::TAR_TYPE_DIRECTORY;
    }
    let mut sparse_structs = Vec::new();
    let mut sparse_is_extended = false;
    let mut sparse_original_size = 0;
    if type_flag == keys::TAR_TYPE_GNU_SPARSE {
        let mut field_position = keys::TAR_SPARSE_STRUCT_OFFSET;
        for _ in 0..keys::TAR_SPARSE_STRUCT_COUNT {
            let segment_offset = parse_tar_number(
                &block[field_position..field_position + keys::TAR_SPARSE_FIELD_SIZE],
            )?;
            let segment_size = parse_tar_number(
                &block[field_position + keys::TAR_SPARSE_FIELD_SIZE
                    ..field_position + 2 * keys::TAR_SPARSE_FIELD_SIZE],
            )?;
            sparse_structs.push((segment_offset, segment_size));
            field_position += 2 * keys::TAR_SPARSE_FIELD_SIZE;
        }
        sparse_is_extended = block[keys::TAR_SPARSE_EXTENDED_OFFSET] != 0;
        sparse_original_size = parse_tar_number(
            &block[keys::TAR_SPARSE_ORIGINAL_SIZE_OFFSET
                ..keys::TAR_SPARSE_ORIGINAL_SIZE_OFFSET
                    + keys::TAR_SPARSE_ORIGINAL_SIZE_FIELD_SIZE],
        )?;
    }
    if type_flag == keys::TAR_TYPE_DIRECTORY {
        name = name.trim_end_matches(keys::PATH_SEPARATOR).to_string();
    }
    if !prefix.is_empty() && !keys::TAR_GNU_TYPE_FLAGS.contains(&type_flag) {
        name = format!("{}{}{}", prefix, keys::PATH_SEPARATOR, name);
    }
    Ok(TarMember {
        name,
        type_flag,
        size,
        offset_data: 0,
        sparse_segments: None,
        sparse_structs,
        sparse_is_extended,
        sparse_original_size,
    })
}

/// Applies PAX sparse declarations to the following member, when present.
fn process_pax_sparse_headers(
    next: &mut TarMember,
    headers: &[(String, String)],
    records: &[(String, String)],
    reader: &mut TarReader,
) -> Result<(), TarHeaderError> {
    if let Some(map) = find_pax_header(headers, keys::TAR_PAX_SPARSE_MAP_KEYWORD.as_bytes()) {
        let mut numbers = Vec::new();
        for part in map.split(',') {
            numbers.push(
                parse_python_integer(part)
                    .ok_or_else(TarHeaderError::build_invalid_header_error)?,
            );
        }
        next.sparse_segments = Some(
            numbers
                .chunks(2)
                .filter(|pair| pair.len() == 2)
                .map(|pair| (pair[0], pair[1]))
                .collect(),
        );
        return Ok(());
    }
    let has_sparse_size =
        find_pax_header(headers, keys::TAR_PAX_SPARSE_SIZE_KEYWORD.as_bytes()).is_some();
    let is_sparse_10 = find_pax_header(headers, keys::TAR_PAX_SPARSE_MAJOR_KEYWORD.as_bytes())
        == Some(keys::TAR_SPARSE_VERSION_10_MAJOR)
        && find_pax_header(headers, keys::TAR_PAX_SPARSE_MINOR_KEYWORD.as_bytes())
            == Some(keys::TAR_SPARSE_VERSION_10_MINOR);
    if has_sparse_size {
        let mut offsets = Vec::new();
        let mut numbytes_values = Vec::new();
        for (keyword, value) in records {
            match keyword.as_str() {
                keys::TAR_PAX_SPARSE_OFFSET_KEYWORD => {
                    offsets.push(
                        parse_python_integer(value)
                            .ok_or_else(TarHeaderError::build_invalid_header_error)?,
                    );
                }
                keys::TAR_PAX_SPARSE_NUMBYTES_KEYWORD => {
                    numbytes_values.push(
                        parse_python_integer(value)
                            .ok_or_else(TarHeaderError::build_invalid_header_error)?,
                    );
                }
                _ => {}
            }
        }
        next.sparse_segments = Some(
            offsets
                .into_iter()
                .zip(numbytes_values)
                .map(|pair| (pair.0, pair.1))
                .collect(),
        );
        return Ok(());
    }
    if is_sparse_10 {
        next.sparse_segments = Some(reader.read_sparse_map_10()?);
        next.offset_data = reader.position;
    }
    Ok(())
}

/// Applies PAX headers to one member like CPython `_apply_pax_info`.
fn apply_pax_headers(
    member: &mut TarMember,
    headers: &[(String, String)],
) -> Result<(), TarHeaderError> {
    for (keyword, value) in headers {
        match keyword.as_str() {
            keys::TAR_PAX_SPARSE_NAME_KEYWORD => member.name = value.clone(),
            keys::TAR_PAX_SPARSE_SIZE_KEYWORD | keys::TAR_PAX_SPARSE_REALSIZE_KEYWORD => {
                member.size = parse_python_integer(value)
                    .ok_or_else(TarHeaderError::build_invalid_header_error)?;
            }
            keys::PATH_KEY => {
                member.name = value.trim_end_matches(keys::PATH_SEPARATOR).to_string();
            }
            _ if keyword.as_bytes() == keys::TAR_PAX_SIZE_KEYWORD => {
                member.size = parse_python_integer(value).unwrap_or(0);
            }
            _ => {}
        }
    }
    Ok(())
}

/// Sets one PAX header, replacing any earlier value for the same keyword.
fn set_pax_header(headers: &mut Vec<(String, String)>, keyword: String, value: String) {
    for (existing_keyword, existing_value) in headers.iter_mut() {
        if *existing_keyword == keyword {
            *existing_value = value;
            return;
        }
    }
    headers.push((keyword, value));
}

/// Returns one PAX header value by keyword bytes, when present.
fn find_pax_header<'a>(headers: &'a [(String, String)], keyword: &[u8]) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.as_bytes() == keyword)
        .map(|(_, value)| value.as_str())
}

/// Extracts one member's logical file bytes from the archive.
fn extract_tar_member(data: &[u8], member: &TarMember, remaining_budget: usize) -> Vec<u8> {
    if let Some(segments) = &member.sparse_segments {
        // The declared logical size is untrusted: an absurd value must fail
        // closed (empty extraction) instead of aborting on allocation.
        let Ok(logical_size) = usize::try_from(member.size) else {
            return Vec::new();
        };
        if logical_size == 0 || logical_size > keys::TAR_EXTRACTION_LIMIT_BYTES {
            return Vec::new();
        }
        // The aggregate budget is checked before allocation, so over-budget
        // members never allocate their declared logical size.
        if member.size > remaining_budget as i128 {
            return Vec::new();
        }
        let mut output: Vec<u8> = Vec::new();
        if output.try_reserve_exact(logical_size).is_err() {
            return Vec::new();
        }
        output.resize(logical_size, 0);
        let mut stored_position = member.offset_data;
        for (segment_offset, segment_size) in segments {
            let available = if stored_position < data.len() {
                &data[stored_position..]
            } else {
                &[]
            };
            let count = (*segment_size).clamp(0, available.len() as i128) as usize;
            if *segment_offset >= 0 && *segment_offset <= usize::MAX as i128 && *segment_size > 0 {
                let destination = *segment_offset as usize;
                if destination < output.len() {
                    let writable = count.min(output.len() - destination);
                    output[destination..destination + writable]
                        .copy_from_slice(&available[..writable]);
                }
            }
            let advance = (*segment_size).clamp(0, usize::MAX as i128) as usize;
            stored_position = stored_position.saturating_add(advance);
        }
        return output;
    }
    if member.size <= 0 {
        return Vec::new();
    }
    let start = member.offset_data.min(data.len());
    let count = match member.size >= (data.len() - start) as i128 {
        true => data.len() - start,
        false => member.size as usize,
    };
    if count > remaining_budget {
        return Vec::new();
    }
    data[start..start + count].to_vec()
}

/// Returns the managed path for one remote tar member name, when safe and kept.
fn process_remote_file_name(name: &str) -> Option<String> {
    let candidate = match name.strip_prefix(keys::CURRENT_DIRECTORY_PREFIX) {
        Some(stripped) => stripped,
        None => name,
    };
    if candidate.is_empty()
        || candidate == keys::DOT
        || candidate == keys::OUTPUT_WORKLOAD_ENV_FILENAME
        || candidate.starts_with(keys::STAGE_PREFIX)
        || candidate.contains(keys::LINE_ENDING)
        || !is_safe_managed_path(candidate)
    {
        return None;
    }
    Some(candidate.to_string())
}

/// Returns the unsigned tar header checksum of one block.
fn tar_unsigned_checksum(block: &[u8]) -> i128 {
    tar_checksum(block, false)
}

/// Returns the signed tar header checksum of one block.
fn tar_signed_checksum(block: &[u8]) -> i128 {
    tar_checksum(block, true)
}

/// Computes one tar header checksum with the checksum field as spaces.
fn tar_checksum(block: &[u8], signed: bool) -> i128 {
    let checksum_range =
        keys::TAR_CHECKSUM_OFFSET..keys::TAR_CHECKSUM_OFFSET + keys::TAR_SHORT_FIELD_SIZE;
    let mut total: i128 = 0;
    for (index, byte) in block.iter().enumerate() {
        let contribution = match (checksum_range.contains(&index), signed) {
            (true, _) => keys::TAR_CHECKSUM_SPACE_BYTE,
            (false, true) => i128::from(*byte as i8),
            (false, false) => i128::from(*byte),
        };
        total += contribution;
    }
    total
}

/// Parses one tar numeric field like CPython `nti`.
fn parse_tar_number(field: &[u8]) -> Result<i128, TarHeaderError> {
    if field.is_empty() {
        return Err(TarHeaderError::build_invalid_header_error());
    }
    if field[0] == keys::TAR_BASE256_POSITIVE_MARKER
        || field[0] == keys::TAR_BASE256_NEGATIVE_MARKER
    {
        let mut value: i128 = 0;
        for byte in &field[1..] {
            value = (value << 8) | i128::from(*byte);
        }
        if field[0] == keys::TAR_BASE256_NEGATIVE_MARKER {
            let modulus = 1i128 << (8 * (field.len() - 1));
            value = -(modulus - value);
        }
        return Ok(value);
    }
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    let bytes = &field[..end];
    if bytes.iter().any(|byte| *byte > 0x7f) {
        return Err(TarHeaderError::build_invalid_header_error());
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(TarHeaderError::build_invalid_header_error());
    };
    if strip_python_whitespace(text).is_empty() {
        return Ok(0);
    }
    match parse_python_integer_radix(text, 8) {
        Some(number) => Ok(number),
        None => Err(TarHeaderError::build_invalid_header_error()),
    }
}

/// Parses one base-10 Python integer string, underscores included.
fn parse_python_integer(text: &str) -> Option<i128> {
    parse_python_integer_radix(text, 10)
}

/// Parses one Python `int(text, radix)` string in radix 8 or 10.
fn parse_python_integer_radix(text: &str, radix: u32) -> Option<i128> {
    let (negative, digits) = parse_python_integer_digits(text, radix)?;
    let mut value: i128 = 0;
    for digit in digits {
        value = value
            .checked_mul(i128::from(radix))?
            .checked_add(i128::from(digit))?;
    }
    if negative { Some(-value) } else { Some(value) }
}

/// Parses one Python `int()` string into a sign and its digit values.
///
/// Digit values are the integer values of each character, so callers keep
/// arbitrary precision instead of a machine integer. Python's `int()` trims
/// Unicode whitespace except U+001C through U+001F, which `str.strip()` but
/// not `int()` treats as whitespace. Decimal digits may be any Unicode
/// category Nd character, not only ASCII.
pub(crate) fn parse_python_integer_digits(text: &str, radix: u32) -> Option<(bool, Vec<u8>)> {
    let stripped = text.trim_matches(is_python_int_whitespace);
    if stripped.is_empty() {
        return None;
    }
    let (negative, digits) = match stripped.strip_prefix(keys::NEGATIVE_SIGN) {
        Some(rest) => (true, rest),
        None => match stripped.strip_prefix(keys::POSITIVE_SIGN) {
            Some(rest) => (false, rest),
            None => (false, stripped),
        },
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
    {
        return None;
    }
    let mut values: Vec<u8> = Vec::new();
    for character in digits.chars() {
        if character == '_' {
            continue;
        }
        let digit = get_unicode_decimal_digit(character)?;
        if digit >= radix {
            return None;
        }
        values.push(digit as u8);
    }
    if values.is_empty() {
        return None;
    }
    Some((negative, values))
}

/// Returns whether one character is trimmed by Python `int()` parsing.
fn is_python_int_whitespace(character: char) -> bool {
    character.is_whitespace() && !matches!(character, '\u{1c}'..='\u{1f}')
}

/// Returns the Unicode decimal digit value of one character, when it is one.
fn get_unicode_decimal_digit(character: char) -> Option<u32> {
    let codepoint = character as u32;
    for start in keys::UNICODE_DECIMAL_DIGIT_ZERO_STARTS {
        if (start..start + 10).contains(&codepoint) {
            return Some(codepoint - start);
        }
    }
    None
}

/// Returns the byte count CPython `_block` computes for one size.
fn block_tar_size(size: i128) -> i128 {
    let mut blocks = size.div_euclid(keys::TAR_BLOCK_SIZE as i128);
    if size.rem_euclid(keys::TAR_BLOCK_SIZE as i128) != 0 {
        blocks += 1;
    }
    blocks * keys::TAR_BLOCK_SIZE as i128
}

/// Decodes one NUL-terminated tar string field.
fn decode_tar_cstring(field: &[u8]) -> String {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// Parses the records of one PAX extended header data block.
fn parse_pax_records(data: &[u8]) -> Result<Vec<(String, String)>, TarHeaderError> {
    let mut records = Vec::new();
    let mut position = 0;
    while position < data.len() && data[position] != 0 {
        let digit_start = position;
        while position < data.len() && data[position].is_ascii_digit() {
            position += 1;
        }
        let digit_count = position - digit_start;
        if digit_count == 0
            || digit_count > keys::TAR_PAX_LENGTH_MAX_DIGITS
            || position >= data.len()
            || data[position] != b' '
        {
            return Err(TarHeaderError::build_invalid_header_error());
        }
        let Ok(length_text) = std::str::from_utf8(&data[digit_start..position]) else {
            return Err(TarHeaderError::build_invalid_header_error());
        };
        let Ok(record_length) = length_text.parse::<usize>() else {
            return Err(TarHeaderError::build_invalid_header_error());
        };
        if record_length < keys::TAR_PAX_MIN_RECORD_LENGTH
            || digit_start + record_length > data.len()
        {
            return Err(TarHeaderError::build_invalid_header_error());
        }
        let record_start = position + 1;
        let record_end = digit_start + record_length;
        if data[record_end - 1] != b'\n' {
            return Err(TarHeaderError::build_invalid_header_error());
        }
        let body = &data[record_start..record_end - 1];
        let Some(equals_index) = body.iter().position(|byte| *byte == b'=') else {
            return Err(TarHeaderError::build_invalid_header_error());
        };
        if equals_index == 0 {
            return Err(TarHeaderError::build_invalid_header_error());
        }
        records.push((
            String::from_utf8_lossy(&body[..equals_index]).into_owned(),
            String::from_utf8_lossy(&body[equals_index + 1..]).into_owned(),
        ));
        position = record_end;
    }
    Ok(records)
}
