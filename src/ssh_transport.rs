//! SSH transport, deterministic bundle staging and remote command helpers.
//!
//! Ported from otti-platform `platform/apply/ssh_transport.py` (Apache-2.0).

use crate::error::TransportError;
use crate::topology::Target;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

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
        bundle: &crate::bundle::Bundle,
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
#[allow(dead_code)]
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
        let _ = (host, ssh_key, ssh_options, force_sudo);
        todo!()
    }

    /// Creates a transport running commands through a given process runner.
    pub fn with_process_runner(
        host: &Value,
        ssh_key: Option<&str>,
        ssh_options: &[String],
        force_sudo: bool,
        runner: Box<dyn ProcessRunner>,
    ) -> Result<Self, TransportError> {
        let _ = (host, ssh_key, ssh_options, force_sudo, runner);
        todo!()
    }

    /// Returns the ssh argv for one remote script.
    pub fn build_command(&self, remote_script: &str) -> Result<Vec<String>, TransportError> {
        let _ = remote_script;
        todo!()
    }
}

impl RemoteTransport for SshTransport {
    fn get_force_sudo(&self) -> bool {
        todo!()
    }

    fn set_force_sudo(&self, force_sudo: bool) {
        let _ = force_sudo;
        todo!()
    }

    fn add_redactions(&self, values: &[&str]) {
        let _ = values;
        todo!()
    }

    fn run_script(
        &self,
        script: &str,
        stdin_bytes: Option<&[u8]>,
        check: bool,
        redact_values: &[&str],
    ) -> Result<RemoteResult, TransportError> {
        let _ = (script, stdin_bytes, check, redact_values);
        todo!()
    }

    fn stage_bundle(
        &self,
        remote_dir: &str,
        target: &Target,
        bundle: &crate::bundle::Bundle,
    ) -> Result<(), TransportError> {
        let _ = (remote_dir, target, bundle);
        todo!()
    }

    fn get_current_files(
        &self,
        remote_dir: &str,
        target: &Target,
    ) -> Result<BTreeMap<String, Vec<u8>>, TransportError> {
        let _ = (remote_dir, target);
        todo!()
    }

    fn read_remote_file(&self, path: &str) -> Result<Option<String>, TransportError> {
        let _ = path;
        todo!()
    }

    fn write_remote_file(
        &self,
        path: &str,
        content: &[u8],
        mode: &str,
        redact_values: &[&str],
    ) -> Result<(), TransportError> {
        let _ = (path, content, mode, redact_values);
        todo!()
    }
}

/// Returns the SSH user and address for a host, preferring deploy config.
pub fn resolve_ssh_endpoint(host: &Value) -> Result<(String, String), TransportError> {
    let _ = host;
    todo!()
}

/// Builds the ssh argv for one host and remote command string.
pub fn build_ssh_command(
    host: &Value,
    remote_script: &str,
    ssh_key: Option<&str>,
    ssh_options: &[String],
) -> Result<Vec<String>, TransportError> {
    let _ = (host, remote_script, ssh_key, ssh_options);
    todo!()
}

/// Returns the absolute remote directory for one target.
pub fn get_target_directory(remote_dir: &str, target: &Target) -> String {
    let _ = (remote_dir, target);
    todo!()
}

/// Returns a POSIX shell preamble defining `PRIV`, `DOCKER` and invoker ids.
pub fn build_remote_preamble(force_sudo: bool) -> String {
    let _ = force_sudo;
    todo!()
}

/// Returns a shell-quoted form of one value, like Python `shlex.quote`.
pub fn quote_shell_value(value: &str) -> String {
    let _ = value;
    todo!()
}

/// Returns env values from content that must not appear in errors.
pub fn get_env_redact_values(content: &[u8], all_values: bool) -> Vec<String> {
    let _ = (content, all_values);
    todo!()
}

/// Parses a managed-files manifest into relative paths.
pub fn parse_manifest(content: &[u8]) -> Result<Vec<String>, TransportError> {
    let _ = content;
    todo!()
}
