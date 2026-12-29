//! SSH transport, deterministic bundle staging and remote command helpers.
//!
//! Ported from otti-platform `platform/apply/ssh_transport.py` (Apache-2.0).

use crate::bundle::Bundle;
use crate::constant as keys;
use crate::env_file::{parse_env, split_env_lines, unquote_env_value};
use crate::error::TransportError;
pub use crate::process::{ProcessCommand, ProcessOutput, ProcessRunner, SystemProcessRunner};
use crate::text::build_templated_text;
use crate::text::strip_python_whitespace;
use crate::topology::Target;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};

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

    /// Builds one target-scoped remote script from a preamble + directory template.
    fn build_directory_script(&self, template: &str, remote_dir: &str, target: &Target) -> String {
        let directory = get_target_directory(remote_dir, target);
        build_templated_text(
            template,
            &[
                (keys::PREAMBLE_PLACEHOLDER, &self.preamble),
                (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(&directory)),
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
        let script =
            self.build_directory_script(keys::STAGE_BUNDLE_SCRIPT_TEMPLATE, remote_dir, target);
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
        let script = self.build_directory_script(
            keys::READ_CURRENT_FILES_SCRIPT_TEMPLATE,
            remote_dir,
            target,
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
        let Some((key, _)) = split_env_assignment(&raw_line) else {
            continue;
        };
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
    detail = redact_regex_matches(detail, get_authorization_bearer_cache());
    redact_regex_matches(detail, get_secret_assignment_cache())
}

/// Replaces capture group 1's suffix for every match of `pattern` with the redaction marker.
fn redact_regex_matches(detail: String, pattern: &regex::Regex) -> String {
    pattern
        .replace_all(&detail, |captures: &regex::Captures| {
            format!("{}{}", &captures[1], keys::REDACTED_TEXT)
        })
        .into_owned()
}

/// Splits one non-comment env line into trimmed `(key, value)` parts.
fn split_env_assignment(raw_line: &str) -> Option<(&str, &str)> {
    let stripped = strip_python_whitespace(raw_line);
    if stripped.is_empty() || stripped.starts_with('#') {
        return None;
    }
    let equals_index = stripped.find(keys::ENV_EQUALS_SIGN)?;
    let key = strip_python_whitespace(&stripped[..equals_index]);
    let value = strip_python_whitespace(&stripped[equals_index + keys::ENV_EQUALS_SIGN.len()..]);
    Some((key, value))
}

/// Parses env text line by line, for content `parse_env` rejects.
fn parse_env_fallback(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for raw_line in split_env_lines(text) {
        let Some((key, value)) = split_env_assignment(&raw_line) else {
            continue;
        };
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
    let mut archive = tar::Archive::new(data);
    let entries = archive.entries().map_err(|error| error.to_string())?;
    let mut files = BTreeMap::new();
    let mut extracted_total: usize = 0;
    for entry in entries {
        let mut entry = entry.map_err(|error| error.to_string())?;
        let entry_type = entry.header().entry_type();
        if entry_type == tar::EntryType::GNUSparse {
            return Err(keys::TAR_SPARSE_UNSUPPORTED_MESSAGE.to_string());
        }
        if !matches!(
            entry_type,
            tar::EntryType::Regular | tar::EntryType::Continuous
        ) {
            continue;
        }
        if let Some(extensions) = entry.pax_extensions().map_err(|error| error.to_string())? {
            for extension in extensions {
                let extension = extension.map_err(|error| error.to_string())?;
                if extension
                    .key_bytes()
                    .starts_with(keys::TAR_PAX_SPARSE_PREFIX)
                {
                    return Err(keys::TAR_SPARSE_UNSUPPORTED_MESSAGE.to_string());
                }
            }
        }
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let Some(processed) = process_remote_file_name(&name) else {
            continue;
        };
        let remaining_budget = keys::TAR_EXTRACTION_LIMIT_BYTES - extracted_total;
        let declared_size = entry.size();
        if declared_size > remaining_budget as u64 {
            files.entry(processed).or_default();
            continue;
        }
        let mut content = Vec::new();
        let limit = (remaining_budget as u64).saturating_add(1);
        std::io::Read::read_to_end(&mut std::io::Read::take(entry, limit), &mut content)
            .map_err(|error| error.to_string())?;
        if content.len() > remaining_budget {
            files.entry(processed).or_default();
            continue;
        }
        extracted_total += content.len();
        files.insert(processed, content);
    }
    Ok(files)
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
