//! Deployment orchestration: apply and SSH diff over target bundles.
//!
//! Ported from otti-platform `platform/apply/apply.py` (Apache-2.0), reusing
//! target resolution from `topology`, bundles from `bundle`, remote access
//! from `ssh_transport`, and pure diff helpers from `diff`.

use crate::bundle::{
    Bundle, build_bundle, get_hook_path, is_falsy_manifest_value, merge_env, parse_env,
    select_compose_file, split_env_lines, validate_env_keys,
};
use crate::config::Config;
use crate::constant as keys;
use crate::diff::{old_files_for_diff, unified_file_diff};
use crate::error::{ApplyError, OttiError, TransportError};
use crate::otti_client::{
    OttiClient, PythonJsonValue, convert_value_to_python_str, get_table_member,
    parse_python_json_document,
};
use crate::process::{ProcessCommand, ProcessRunner, SystemProcessRunner};
use crate::render_emitters::{RenderedOutputs, get_role_host_id, render_all};
use crate::render_workloads::{ManifestValue, get_manifest_map_value, get_manifest_python_str};
use crate::ssh_transport::{
    RemoteResult, RemoteTransport, SshTransport, build_remote_preamble, convert_json_scalar_text,
    expand_home_path, get_env_redact_values, get_target_directory, quote_shell_value,
};
use crate::text::build_python_string_repr;
use crate::text::build_templated_text;
use crate::text::get_strerror_text;
use crate::text::strip_python_whitespace;
use crate::topology::{Target, normalize_changed_path};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Arguments of one apply or diff run, mirroring the Python engine's flags.
#[derive(Debug, Clone)]
pub struct ApplyArguments {
    /// Instance config directory.
    pub config: PathBuf,
    /// Workload project names to deploy.
    pub projects: Vec<String>,
    /// Host ids or aliases limiting the targets.
    pub hosts: Vec<String>,
    /// Ingress group to deploy (`routing`, `edge` or `all`).
    pub ingress: Option<String>,
    /// Select every pipeline workload.
    pub all_workloads: bool,
    /// Workload projects removed from the selection.
    pub exclude_projects: Vec<String>,
    /// Limit to one scope (`workloads` or `ingress`).
    pub scope: Option<String>,
    /// Remote bundle root directory.
    pub remote_dir: String,
    /// Print unified diffs against the remote bundle without applying.
    pub diff: bool,
    /// Alias for `diff`: show remote changes without applying.
    pub dry_run: bool,
    /// Run docker compose pull before up instead of the missing policy.
    pub pull: bool,
    /// Skip docker compose pull.
    pub no_pull: bool,
    /// Force recreate containers on docker compose up.
    pub recreate: bool,
    /// Otti server base URL override.
    pub otti_server: Option<String>,
    /// File containing the Otti write token.
    pub otti_token_file: Option<PathBuf>,
    /// Otti change actor name override.
    pub otti_actor: Option<String>,
    /// Skip opening and closing an Otti change.
    pub no_otti: bool,
    /// Close an open Otti change when apply fails.
    pub close_on_error: bool,
    /// SSH private key path overriding the host config.
    pub ssh_key: Option<String>,
    /// Extra ssh `-o` options.
    pub ssh_options: Vec<String>,
    /// Force sudo docker for non-root remote deploys.
    pub sudo: bool,
    /// Allow an explicitly named `manual` workload to deploy.
    pub include_manual: bool,
    /// Read changed repository paths from stdin.
    pub changed_files_from_stdin: bool,
    /// Changed repository paths mapping to deploy targets.
    pub changed_files: Vec<String>,
    /// Print resolved targets as JSON without touching hosts.
    pub list_targets: bool,
}

impl Default for ApplyArguments {
    fn default() -> Self {
        Self {
            config: PathBuf::new(),
            projects: Vec::new(),
            hosts: Vec::new(),
            ingress: None,
            all_workloads: false,
            exclude_projects: Vec::new(),
            scope: None,
            remote_dir: keys::DEFAULT_REMOTE_DIR.to_string(),
            diff: false,
            dry_run: false,
            pull: false,
            no_pull: false,
            recreate: false,
            otti_server: None,
            otti_token_file: None,
            otti_actor: None,
            no_otti: false,
            close_on_error: false,
            ssh_key: None,
            ssh_options: Vec::new(),
            sudo: false,
            include_manual: false,
            changed_files_from_stdin: false,
            changed_files: Vec::new(),
            list_targets: false,
        }
    }
}

/// Creates one host's transport on demand during apply and diff runs.
pub type TransportFactory<'a> =
    dyn FnMut(&Value) -> Result<Box<dyn RemoteTransport>, TransportError> + 'a;

/// Creates the Otti client for one apply run.
pub type OttiClientFactory<'a> = dyn FnMut(&str, &str) -> Result<OttiClient, OttiError> + 'a;

/// Creates the SSH transport for one host.
pub fn create_transport(
    host: &Value,
    arguments: &ApplyArguments,
) -> Result<Box<dyn RemoteTransport>, TransportError> {
    let ssh_key = arguments.ssh_key.as_deref().filter(|key| !key.is_empty());
    let transport = SshTransport::new(host, ssh_key, &arguments.ssh_options, arguments.sudo)?;
    Ok(Box::new(transport))
}

/// Returns the Otti write token from file or environment, or `None`.
pub fn read_otti_token(arguments: &ApplyArguments) -> Result<Option<String>, ApplyError> {
    match &arguments.otti_token_file {
        Some(path) => read_token_file(path),
        None => {
            let token = std::env::var(keys::OTTI_TOKEN_ENV).unwrap_or_default();
            let token = strip_python_whitespace(&token).to_string();
            Ok(if token.is_empty() { None } else { Some(token) })
        }
    }
}

/// Reads and strips the Otti token from one token file.
fn read_token_file(path: &Path) -> Result<Option<String>, ApplyError> {
    let expanded = expand_user_path(path);
    let text = std::fs::read_to_string(&expanded).map_err(|error| {
        ApplyError::new(build_templated_text(
            keys::OTTI_TOKEN_FILE_READ_MESSAGE,
            &[
                (keys::PATH_PLACEHOLDER, &expanded.display().to_string()),
                (keys::ERROR_PLACEHOLDER, &get_strerror_text(&error)),
            ],
        ))
    })?;
    let token = strip_python_whitespace(&text).to_string();
    if token.is_empty() {
        return Err(ApplyError::new(build_templated_text(
            keys::OTTI_TOKEN_FILE_EMPTY_MESSAGE,
            &[(keys::PATH_PLACEHOLDER, &expanded.display().to_string())],
        )));
    }
    Ok(Some(token))
}

/// Expands a leading `~` of one path from `$HOME`, like `Path.expanduser`.
fn expand_user_path(path: &Path) -> PathBuf {
    PathBuf::from(expand_home_path(&path.display().to_string()))
}

/// Resolves the Otti URL from flags, environment or the otti-server role host.
pub fn resolve_otti_server_url(
    arguments: &ApplyArguments,
    config: &Config,
) -> Result<String, ApplyError> {
    let configured = match arguments.otti_server.as_deref() {
        Some(value) if !value.is_empty() => value.to_string(),
        _ => std::env::var(keys::OTTI_SERVER_ENV).unwrap_or_default(),
    };
    let configured = strip_python_whitespace(&configured)
        .trim_end_matches(keys::PATH_SEPARATOR)
        .to_string();
    if !configured.is_empty() {
        return Ok(configured);
    }
    let host_id = get_role_host_id(config, keys::ROLE_OTTI_SERVER);
    let lan_address = config
        .hosts_by_id
        .get(&host_id)
        .and_then(|host| host.get(keys::ADDRESSES_KEY))
        .and_then(|addresses| addresses.get(keys::LAN_KEY))
        .and_then(|value| convert_json_scalar_text(Some(value)))
        .filter(|text| !text.is_empty());
    match lan_address {
        Some(address) => Ok(build_templated_text(
            keys::OTTI_SERVER_URL_TEMPLATE,
            &[
                (keys::ADDRESS_PLACEHOLDER, &address),
                (keys::PORT_PLACEHOLDER, &keys::OTTI_SERVER_PORT.to_string()),
            ],
        )),
        None => Err(ApplyError::new(build_templated_text(
            keys::OTTI_SERVER_URL_MISSING_LAN_MESSAGE,
            &[
                (keys::ROLE_PLACEHOLDER, keys::ROLE_OTTI_SERVER),
                (keys::HOST_PLACEHOLDER, &host_id),
            ],
        ))),
    }
}

/// Returns the Otti change actor name.
pub fn resolve_actor(arguments: &ApplyArguments) -> String {
    if let Some(actor) = arguments.otti_actor.as_deref()
        && !actor.is_empty()
    {
        return actor.to_string();
    }
    let environment_actor = std::env::var(keys::OTTI_ACTOR_ENV).unwrap_or_default();
    let environment_actor = strip_python_whitespace(&environment_actor);
    if !environment_actor.is_empty() {
        return environment_actor.to_string();
    }
    keys::OTTI_DEFAULT_ACTOR.to_string()
}

/// Returns the short current git revision, or `None` when unavailable.
///
/// Runs git through the given process runner in `repository_root` with a
/// five-second timeout; runner failures and non-zero exits yield `None`.
pub fn get_git_short_sha(runner: &dyn ProcessRunner, repository_root: &Path) -> Option<String> {
    let command = ProcessCommand {
        argv: vec![
            keys::GIT_PROGRAM.to_string(),
            keys::GIT_REV_PARSE_ARG.to_string(),
            keys::GIT_SHORT_ARG.to_string(),
            keys::GIT_HEAD_ARG.to_string(),
        ],
        stdin_bytes: None,
        working_directory: Some(repository_root.to_path_buf()),
        timeout_seconds: Some(keys::GIT_SHORT_SHA_TIMEOUT_SECONDS),
    };
    let output = runner.run_command(&command).ok()?;
    if output.returncode != 0 {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let value = strip_python_whitespace(&text).to_string();
    if value.is_empty() { None } else { Some(value) }
}

/// Builds one concise Otti change intent summarizing the targets.
pub fn build_change_intent(targets: &[Target], revision: Option<&str>) -> String {
    let workloads = get_sorted_target_names(targets, keys::TARGET_KIND_WORKLOAD);
    let ingress = get_sorted_target_names(targets, keys::TARGET_KIND_INGRESS);
    let mut intent = keys::CHANGE_INTENT_PREFIX.to_string();
    append_intent_part(&mut intent, keys::WORKLOADS_INTENT_PREFIX, &workloads);
    append_intent_part(&mut intent, keys::INGRESS_INTENT_PREFIX, &ingress);
    if let Some(revision_text) = revision
        && !revision_text.is_empty()
    {
        intent.push_str(&build_templated_text(
            keys::INTENT_REVISION_TEMPLATE,
            &[(keys::REVISION_PLACEHOLDER, revision_text)],
        ));
    }
    intent
}

/// Returns the sorted names of targets of one kind.
pub(crate) fn get_sorted_target_names(targets: &[Target], kind: &str) -> Vec<String> {
    let mut names: Vec<String> = targets
        .iter()
        .filter(|target| target.kind == kind)
        .map(|target| target.name.clone())
        .collect();
    names.sort();
    names
}

/// Appends one `prefix=name,...` part to a change intent.
pub(crate) fn append_intent_part(intent: &mut String, prefix: &str, names: &[String]) {
    if names.is_empty() {
        return;
    }
    intent.push_str(keys::DIFF_LINE_PREFIX_SPACE);
    intent.push_str(prefix);
    intent.push_str(&names.join(keys::VIA_SEPARATOR));
}

/// Returns all changed paths from flags and optional stdin text.
pub fn collect_changed_paths(
    arguments: &ApplyArguments,
    stdin_text: Option<&str>,
    repository_root: Option<&Path>,
) -> Vec<String> {
    let mut changed: Vec<String> = arguments
        .changed_files
        .iter()
        .map(|path| normalize_changed_path(path, repository_root))
        .filter(|path| !path.is_empty())
        .collect();
    if arguments.changed_files_from_stdin
        && let Some(text) = stdin_text
    {
        for line in split_env_lines(text) {
            let path = normalize_changed_path(&line, repository_root);
            if !path.is_empty() {
                changed.push(path);
            }
        }
    }
    changed
}

/// Returns the short human-readable label of one target.
pub(crate) fn get_target_label(target: &Target) -> String {
    build_templated_text(
        keys::TARGET_LABEL_TEMPLATE,
        &[
            (keys::KIND_PLACEHOLDER, &target.kind),
            (keys::NAME_PLACEHOLDER, &target.name),
        ],
    )
}

/// Returns the service value of one key of a bundle, when present.
fn get_service_value<'a>(bundle: &'a Bundle, key: &str) -> Option<&'a ManifestValue> {
    get_manifest_map_value(&bundle.service, key)
}

/// Returns whether one service flag value is truthy under Python rules.
fn is_service_value_truthy(value: Option<&ManifestValue>) -> bool {
    match value {
        Some(value) => !is_falsy_manifest_value(value),
        None => false,
    }
}

/// Returns the optional text of an absolute safe path service value.
fn get_valid_absolute_path(value: Option<&ManifestValue>) -> Option<String> {
    match value {
        Some(ManifestValue::Str(text)) => {
            let has_parent = text
                .split(keys::PATH_SEPARATOR)
                .any(|part| part == keys::PARENT_DIRECTORY_SEGMENT);
            if text.starts_with(keys::PATH_SEPARATOR) && text != keys::PATH_SEPARATOR && !has_parent
            {
                Some(text.clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Returns the Python `str` spelling of one optional service value.
fn get_service_value_text(value: Option<&ManifestValue>) -> String {
    match value {
        Some(value) => get_manifest_python_str(value),
        None => keys::PYTHON_NONE_VALUE.to_string(),
    }
}

/// Returns whether one text is an octal file mode of three or four digits.
fn is_valid_data_mode(mode: &str) -> bool {
    let length = mode.chars().count();
    (3..=4).contains(&length)
        && mode
            .chars()
            .all(|character| ('0'..='7').contains(&character))
}

/// Returns the remote shell preamble for a transport's current sudo setting.
fn get_full_preamble(transport: &dyn RemoteTransport) -> String {
    build_remote_preamble(transport.get_force_sudo())
}

/// Returns the remote shell preamble without its trailing newline.
fn get_trimmed_preamble(transport: &dyn RemoteTransport) -> String {
    get_full_preamble(transport)
        .trim_end_matches(keys::LINE_ENDING)
        .to_string()
}

/// Joins script lines with newlines and adds the final newline.
fn join_script_lines(lines: &[String]) -> String {
    let mut script = lines.join(keys::LINE_ENDING);
    script.push_str(keys::LINE_ENDING);
    script
}

/// Returns the shell-quoted parts of a command joined by spaces.
fn quote_command_parts(parts: &[String]) -> String {
    parts
        .iter()
        .map(|part| quote_shell_value(part))
        .collect::<Vec<String>>()
        .join(keys::DIFF_LINE_PREFIX_SPACE)
}

/// Builds a remote script running one docker compose command in directory.
fn build_compose_script(
    transport: &dyn RemoteTransport,
    directory: &str,
    compose_args: &[String],
    command_parts: &[String],
) -> String {
    build_templated_text(
        keys::COMPOSE_SCRIPT_TEMPLATE,
        &[
            (keys::PREAMBLE_PLACEHOLDER, &get_full_preamble(transport)),
            (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(directory)),
            (keys::ARGS_PLACEHOLDER, &quote_command_parts(compose_args)),
            (
                keys::COMMAND_PLACEHOLDER,
                &quote_command_parts(command_parts),
            ),
        ],
    )
}

/// Builds the remote script creating data directories from service.yaml.
fn build_data_directory_script(
    transport: &dyn RemoteTransport,
    data_entries: &[ManifestValue],
) -> Result<String, ApplyError> {
    let mut lines: Vec<String> = vec![get_full_preamble(transport)];
    for entry in data_entries {
        let entries = match entry {
            ManifestValue::Map(_) => entry,
            _ => {
                return Err(ApplyError::new(keys::SERVICE_DATA_ENTRIES_MESSAGE));
            }
        };
        let raw_path = get_manifest_map_value(entries, keys::PATH_KEY);
        let path = match get_valid_absolute_path(raw_path) {
            Some(path) => path,
            None => {
                return Err(ApplyError::new(build_templated_text(
                    keys::SERVICE_DATA_PATH_MESSAGE,
                    &[(keys::PATH_PLACEHOLDER, &get_service_value_text(raw_path))],
                )));
            }
        };
        let mode_value = get_manifest_map_value(entries, keys::MODE_KEY);
        let mode = match mode_value {
            Some(value) => get_manifest_python_str(value),
            None => keys::DEFAULT_DATA_MODE.to_string(),
        };
        if !is_valid_data_mode(&mode) {
            return Err(ApplyError::new(build_templated_text(
                keys::SERVICE_DATA_MODE_MESSAGE,
                &[
                    (keys::MODE_PLACEHOLDER, &mode),
                    (keys::PATH_PLACEHOLDER, &path),
                ],
            )));
        }
        let quoted_path = quote_shell_value(&path);
        lines.push(build_templated_text(
            keys::DATA_MKDIR_TEMPLATE,
            &[(keys::PATH_PLACEHOLDER, &quoted_path)],
        ));
        lines.push(build_templated_text(
            keys::DATA_CHMOD_TEMPLATE,
            &[
                (keys::MODE_PLACEHOLDER, &quote_shell_value(&mode)),
                (keys::PATH_PLACEHOLDER, &quoted_path),
            ],
        ));
        if let Some(owner) = get_manifest_map_value(entries, keys::OWNER_KEY)
            && !matches!(owner, ManifestValue::Null)
        {
            lines.push(build_templated_text(
                keys::DATA_CHOWN_TEMPLATE,
                &[
                    (
                        keys::OWNER_PLACEHOLDER,
                        &quote_shell_value(&get_manifest_python_str(owner)),
                    ),
                    (keys::PATH_PLACEHOLDER, &quoted_path),
                ],
            ));
        }
    }
    Ok(join_script_lines(&lines))
}

/// Builds a remote script executing one bundle hook as the deploy user.
fn build_hook_script(transport: &dyn RemoteTransport, directory: &str, hook: &str) -> String {
    build_templated_text(
        keys::HOOK_SCRIPT_TEMPLATE,
        &[
            (keys::PREAMBLE_PLACEHOLDER, &get_trimmed_preamble(transport)),
            (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(directory)),
            (keys::HOOK_PLACEHOLDER, &quote_shell_value(hook)),
        ],
    )
}

/// Syncs staged Traefik dynamic files into the live bind-mounted directory.
fn build_traefik_dynamic_script(transport: &dyn RemoteTransport, directory: &str) -> String {
    build_templated_text(
        keys::TRAEFIK_DYNAMIC_SCRIPT_TEMPLATE,
        &[
            (keys::PREAMBLE_PLACEHOLDER, &get_trimmed_preamble(transport)),
            (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(directory)),
            (
                keys::TARGET_PLACEHOLDER,
                &quote_shell_value(keys::TRAEFIK_DYNAMIC_DIRECTORY),
            ),
        ],
    )
}

/// Builds the remote script rendering the Authelia configuration.
fn build_authelia_config_script(transport: &dyn RemoteTransport, directory: &str) -> String {
    let config_path = format!(
        "{}{}{}",
        keys::AUTHELIA_STATE_DIRECTORY,
        keys::PATH_SEPARATOR,
        keys::AUTHELIA_BUNDLE_CONFIG_FILENAME
    );
    build_templated_text(
        keys::AUTHELIA_CONFIG_SCRIPT_TEMPLATE,
        &[
            (keys::PREAMBLE_PLACEHOLDER, &get_full_preamble(transport)),
            (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(directory)),
            (
                keys::CONFIG_PATH_PLACEHOLDER,
                &quote_shell_value(&config_path),
            ),
            (
                keys::STATE_DIRECTORY_PLACEHOLDER,
                &quote_shell_value(keys::AUTHELIA_STATE_DIRECTORY),
            ),
            (keys::OWNER_PLACEHOLDER, keys::AUTHELIA_OWNER),
            (
                keys::CHANGED_MARKER_PLACEHOLDER,
                &quote_shell_value(keys::AUTHELIA_CHANGED_MARKER),
            ),
            (
                keys::UNCHANGED_MARKER_PLACEHOLDER,
                &quote_shell_value(keys::AUTHELIA_UNCHANGED_MARKER),
            ),
        ],
    )
}

/// Builds the remote script validating and installing a staged Caddyfile.
fn build_caddyfile_install_script(transport: &dyn RemoteTransport, directory: &str) -> String {
    build_templated_text(
        keys::CADDYFILE_INSTALL_SCRIPT_TEMPLATE,
        &[
            (keys::PREAMBLE_PLACEHOLDER, &get_trimmed_preamble(transport)),
            (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(directory)),
            (
                keys::ETC_PLACEHOLDER,
                &quote_shell_value(keys::CADDY_ETC_DIRECTORY),
            ),
            (
                keys::LOCK_PLACEHOLDER,
                &quote_shell_value(&get_caddy_lock_path()),
            ),
            (
                keys::INNER_PLACEHOLDER,
                keys::CADDYFILE_INSTALL_INNER_SCRIPT,
            ),
        ],
    )
}

/// Builds the remote script validating, reloading and replacing the Caddyfile.
fn build_caddyfile_reload_script(transport: &dyn RemoteTransport, directory: &str) -> String {
    build_templated_text(
        keys::CADDYFILE_RELOAD_SCRIPT_TEMPLATE,
        &[
            (keys::PREAMBLE_PLACEHOLDER, &get_trimmed_preamble(transport)),
            (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(directory)),
            (
                keys::ETC_PLACEHOLDER,
                &quote_shell_value(keys::CADDY_ETC_DIRECTORY),
            ),
            (
                keys::LOCK_PLACEHOLDER,
                &quote_shell_value(&get_caddy_lock_path()),
            ),
            (keys::INNER_PLACEHOLDER, keys::CADDYFILE_RELOAD_INNER_SCRIPT),
        ],
    )
}

/// Returns the lock path serializing Caddyfile installs on hosts.
fn get_caddy_lock_path() -> String {
    format!(
        "{}{}{}",
        keys::CADDY_ETC_DIRECTORY,
        keys::PATH_SEPARATOR,
        keys::CADDY_LOCK_FILENAME
    )
}

/// Returns the integer text of a Python `int()` conversion, when it succeeds.
fn get_python_int_text(value: &ManifestValue) -> Option<String> {
    match value {
        ManifestValue::Int(text) => Some(text.clone()),
        ManifestValue::Float(number) => get_float_int_text(*number),
        ManifestValue::Str(text) => get_string_int_text(text),
        ManifestValue::Bytes(data) => get_bytes_int_text(data),
        _ => None,
    }
}

/// Returns the integer text of parsing one bytes value like Python `int()`.
///
/// Unlike strings, bytes accept only ASCII digits and whitespace.
fn get_bytes_int_text(data: &[u8]) -> Option<String> {
    if !data.is_ascii() {
        return None;
    }
    get_string_int_text(std::str::from_utf8(data).ok()?)
}

/// Returns the integer text of truncating one float, when finite.
fn get_float_int_text(number: f64) -> Option<String> {
    if !number.is_finite() {
        return None;
    }
    let truncated = number.trunc();
    if truncated == 0.0 {
        return Some(keys::JSON_ZERO_TEXT.to_string());
    }
    let text = format!("{:.0}", truncated);
    Some(text.trim_start_matches(keys::POSITIVE_SIGN).to_string())
}

/// Returns the integer text of parsing one string like Python `int()`.
fn get_string_int_text(text: &str) -> Option<String> {
    let (negative, digits) = parse_python_integer_digits(text, 10)?;
    let joined: String = digits
        .iter()
        .map(|digit| char::from_digit(u32::from(*digit), 10).unwrap_or_default())
        .collect();
    let normalized = joined.trim_start_matches('0');
    let normalized = if normalized.is_empty() {
        keys::JSON_ZERO_TEXT
    } else {
        normalized
    };
    if normalized == keys::JSON_ZERO_TEXT {
        return Some(keys::JSON_ZERO_TEXT.to_string());
    }
    if negative {
        Some(format!("{}{}", keys::NEGATIVE_SIGN, normalized))
    } else {
        Some(normalized.to_string())
    }
}

/// Parses one Python `int()` string into a sign and its digit values.
///
/// Python's `int()` trims Unicode whitespace except U+001C through U+001F and
/// accepts any Unicode decimal digit (category Nd).
fn parse_python_integer_digits(text: &str, radix: u32) -> Option<(bool, Vec<u8>)> {
    let stripped =
        text.trim_matches(|ch: char| ch.is_whitespace() && !matches!(ch, '\u{1c}'..='\u{1f}'));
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
        let codepoint = character as u32;
        let digit = keys::UNICODE_DECIMAL_DIGIT_ZERO_STARTS
            .iter()
            .find(|&&start| (start..start + 10).contains(&codepoint))
            .map(|&start| codepoint - start)?;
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

/// Returns the service.yaml wait timeout of a bundle as decimal text.
fn compose_wait_seconds(bundle: &Bundle) -> Result<String, ApplyError> {
    let value = match get_service_value(bundle, keys::SERVICE_WAIT_KEY) {
        Some(value) => value.clone(),
        None => {
            return Ok(keys::DEFAULT_WAIT_SECONDS.to_string());
        }
    };
    if matches!(value, ManifestValue::Bool(_)) {
        return Err(ApplyError::new(build_templated_text(
            keys::SERVICE_WAIT_INTEGER_MESSAGE,
            &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
        )));
    }
    let text = match get_python_int_text(&value) {
        Some(text) => text,
        None => {
            return Err(ApplyError::new(build_templated_text(
                keys::SERVICE_WAIT_INTEGER_MESSAGE,
                &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
            )));
        }
    };
    let is_positive = !text.starts_with(keys::NEGATIVE_SIGN) && text != keys::JSON_ZERO_TEXT;
    if !is_positive {
        return Err(ApplyError::new(build_templated_text(
            keys::SERVICE_WAIT_POSITIVE_MESSAGE,
            &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
        )));
    }
    Ok(text)
}

/// Returns whether pull should run and whether a full pull was requested.
fn should_pull(arguments: &ApplyArguments, bundle: &Bundle) -> (bool, bool) {
    if arguments.no_pull {
        return (false, false);
    }
    if arguments.pull {
        return (true, true);
    }
    let is_never = match get_service_value(bundle, keys::PULL_FLAG) {
        Some(ManifestValue::Str(text)) => {
            strip_python_whitespace(text).to_lowercase() == keys::PULL_NEVER_VALUE
        }
        _ => false,
    };
    if is_never {
        return (false, false);
    }
    (true, false)
}

/// Builds a remote script checking service.yaml required host paths.
fn build_required_paths_script(
    transport: &dyn RemoteTransport,
    bundle: &Bundle,
) -> Result<Option<String>, ApplyError> {
    let require = match get_service_value(bundle, keys::SERVICE_REQUIRE_KEY) {
        Some(value) => value,
        None => {
            return Ok(None);
        }
    };
    let require_map = match require {
        ManifestValue::Map(_) => require,
        ManifestValue::Null => {
            return Ok(None);
        }
        _ => {
            return Err(ApplyError::new(build_templated_text(
                keys::SERVICE_REQUIRE_MESSAGE,
                &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
            )));
        }
    };
    let paths_value = get_manifest_map_value(require_map, keys::SERVICE_PATHS_KEY);
    let paths = match paths_value {
        None => Vec::new(),
        Some(value) if is_falsy_manifest_value(value) => Vec::new(),
        Some(ManifestValue::Seq(items)) => items.clone(),
        Some(_) => {
            return Err(ApplyError::new(build_templated_text(
                keys::SERVICE_REQUIRE_PATHS_MESSAGE,
                &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
            )));
        }
    };
    if paths.is_empty() {
        return Ok(None);
    }
    let mut lines: Vec<String> = vec![get_full_preamble(transport)];
    for path_value in &paths {
        let path = match get_valid_absolute_path(Some(path_value)) {
            Some(path) => path,
            None => {
                return Err(ApplyError::new(build_templated_text(
                    keys::SERVICE_REQUIRED_PATH_MESSAGE,
                    &[(keys::PATH_PLACEHOLDER, &get_manifest_python_str(path_value))],
                )));
            }
        };
        let missing = build_templated_text(
            keys::REQUIRED_PATH_MISSING_TEMPLATE,
            &[(keys::PATH_PLACEHOLDER, &path)],
        );
        lines.push(build_templated_text(
            keys::REQUIRED_PATH_BLOCK_TEMPLATE,
            &[
                (keys::PATH_PLACEHOLDER, &quote_shell_value(&path)),
                (
                    keys::JSON_ERROR_MESSAGE_PLACEHOLDER,
                    &quote_shell_value(&missing),
                ),
            ],
        ));
    }
    Ok(Some(join_script_lines(&lines)))
}

/// Parses docker compose ps JSON array or NDJSON output into entries.
fn parse_compose_ps_entries(output: &str) -> Result<Vec<PythonJsonValue>, ApplyError> {
    let text = strip_python_whitespace(output);
    if text.is_empty() {
        return Err(ApplyError::new(keys::COMPOSE_PS_EMPTY_MESSAGE));
    }
    let entries = match parse_python_json_document(text) {
        Ok(PythonJsonValue::List(items)) => items,
        Ok(document @ PythonJsonValue::Table(_)) => vec![document],
        Ok(_) => {
            return Err(ApplyError::new(keys::COMPOSE_PS_SHAPE_MESSAGE));
        }
        Err(_) => parse_compose_ps_ndjson(text)?,
    };
    if entries.is_empty() {
        return Err(ApplyError::new(keys::COMPOSE_PS_NONE_MESSAGE));
    }
    Ok(entries)
}

/// Parses each non-empty line of compose ps output as one JSON entry.
fn parse_compose_ps_ndjson(text: &str) -> Result<Vec<PythonJsonValue>, ApplyError> {
    let mut entries = Vec::new();
    for line in split_env_lines(text) {
        let line_text = strip_python_whitespace(&line).to_string();
        if line_text.is_empty() {
            continue;
        }
        match parse_python_json_document(&line_text) {
            Ok(entry) => entries.push(entry),
            Err(message) => {
                return Err(ApplyError::new(build_templated_text(
                    keys::COMPOSE_PS_PARSE_MESSAGE,
                    &[(keys::ERROR_PLACEHOLDER, &message)],
                )));
            }
        }
    }
    Ok(entries)
}

/// Returns whether one JSON value is truthy under Python rules.
fn is_python_value_truthy(value: &PythonJsonValue) -> bool {
    match value {
        PythonJsonValue::Null => false,
        PythonJsonValue::Bool(flag) => *flag,
        PythonJsonValue::Integer(text) => text != keys::JSON_ZERO_TEXT,
        PythonJsonValue::Float(number) => *number != 0.0,
        PythonJsonValue::Text(text) => !text.is_empty(),
        PythonJsonValue::List(items) => !items.is_empty(),
        PythonJsonValue::Table(entries) => !entries.is_empty(),
    }
}

/// Returns the first truthy member text of a compose ps entry, if any.
fn get_truthy_member_text(entry: &PythonJsonValue, keys_to_try: &[&str]) -> Option<String> {
    for key in keys_to_try {
        if let Some(value) = get_table_member(entry, key)
            && is_python_value_truthy(value)
        {
            return Some(convert_value_to_python_str(value));
        }
    }
    None
}

/// Returns the Python `str` spelling of one member, or empty when falsy.
fn get_ps_member_text(entry: &PythonJsonValue, key: &str) -> String {
    match get_table_member(entry, key) {
        Some(value) if is_python_value_truthy(value) => convert_value_to_python_str(value),
        _ => String::new(),
    }
}

/// Returns the normalized health text of a compose ps entry.
fn get_ps_health_text(entry: &PythonJsonValue) -> String {
    match get_table_member(entry, keys::PS_HEALTH_KEY) {
        Some(value) if !value.is_null() => {
            strip_python_whitespace(&convert_value_to_python_str(value)).to_lowercase()
        }
        _ => String::new(),
    }
}

/// Verifies every Compose container is running and healthy when checked.
fn verify_compose_health(output: &str) -> Result<(), ApplyError> {
    for entry in parse_compose_ps_entries(output)? {
        if !matches!(entry, PythonJsonValue::Table(_)) {
            return Err(ApplyError::new(keys::COMPOSE_PS_ENTRY_MESSAGE));
        }
        let name = get_truthy_member_text(&entry, &[keys::PS_NAME_KEY, keys::PS_SERVICE_KEY])
            .unwrap_or_else(|| keys::CONTAINER_FALLBACK_NAME.to_string());
        let state =
            strip_python_whitespace(&get_ps_member_text(&entry, keys::PS_STATE_KEY)).to_lowercase();
        let status = get_ps_member_text(&entry, keys::PS_STATUS_KEY);
        let status_lower = status.to_lowercase();
        if !state.is_empty() {
            if state != keys::CONTAINER_RUNNING_STATE {
                return Err(ApplyError::new(build_templated_text(
                    keys::COMPOSE_NOT_RUNNING_STATE_MESSAGE,
                    &[
                        (keys::NAME_PLACEHOLDER, &name),
                        (keys::STATE_PLACEHOLDER, &state),
                    ],
                )));
            }
        } else {
            let is_not_running = !status_lower.starts_with(keys::COMPOSE_UP_COMMAND)
                || status_lower.contains(keys::CONTAINER_UNHEALTHY_TEXT)
                || status_lower.contains(keys::CONTAINER_EXITED_TEXT);
            if is_not_running {
                return Err(ApplyError::new(build_templated_text(
                    keys::COMPOSE_NOT_RUNNING_STATUS_MESSAGE,
                    &[
                        (keys::NAME_PLACEHOLDER, &name),
                        (keys::STATUS_PLACEHOLDER, &status),
                    ],
                )));
            }
        }
        let health = get_ps_health_text(&entry);
        if !health.is_empty()
            && health != keys::CONTAINER_HEALTHY_VALUE
            && health != keys::CONTAINER_NO_HEALTH_VALUE
        {
            return Err(ApplyError::new(build_templated_text(
                keys::COMPOSE_NOT_HEALTHY_HEALTH_MESSAGE,
                &[
                    (keys::NAME_PLACEHOLDER, &name),
                    (keys::HEALTH_PLACEHOLDER, &health),
                ],
            )));
        }
        if status_lower.contains(keys::CONTAINER_UNHEALTHY_MARKER)
            || status_lower.contains(keys::CONTAINER_STARTING_MARKER)
        {
            return Err(ApplyError::new(build_templated_text(
                keys::COMPOSE_NOT_HEALTHY_STATUS_MESSAGE,
                &[
                    (keys::NAME_PLACEHOLDER, &name),
                    (keys::STATUS_PLACEHOLDER, &status),
                ],
            )));
        }
    }
    Ok(())
}

/// One failure of staging or applying a target, distinguishing errors the
/// Python engine re-raises as-is from errors it wraps with the target label.
enum ApplyFailure {
    /// An `ApplyError` raised by the apply flow itself.
    Fatal(ApplyError),
    /// A transport, bundle or env error the caller wraps with the label.
    Other(String),
}

impl From<TransportError> for ApplyFailure {
    fn from(error: TransportError) -> Self {
        ApplyFailure::Other(error.0)
    }
}

/// Runs one checked remote script, mapping transport failures to `Other`.
fn run_remote_script(
    transport: &dyn RemoteTransport,
    script: &str,
) -> Result<RemoteResult, ApplyFailure> {
    transport
        .run_script(script, None, true, &[])
        .map_err(ApplyFailure::from)
}

/// Stages, configures, starts and verifies one target on its host.
pub fn apply_target(
    transport: &dyn RemoteTransport,
    arguments: &ApplyArguments,
    bundle: &Bundle,
) -> Result<(), ApplyError> {
    match apply_target_inner(transport, arguments, bundle) {
        Ok(()) => Ok(()),
        Err(ApplyFailure::Fatal(error)) => Err(error),
        Err(ApplyFailure::Other(message)) => Err(ApplyError::new(message)),
    }
}

/// Applies one target, keeping Python's wrapped/unwrapped error distinction.
fn apply_target_inner(
    transport: &dyn RemoteTransport,
    arguments: &ApplyArguments,
    bundle: &Bundle,
) -> Result<(), ApplyFailure> {
    let target = &bundle.target;
    let directory = get_target_directory(&arguments.remote_dir, target);
    transport.set_force_sudo(
        arguments.sudo || is_service_value_truthy(get_service_value(bundle, keys::SUDO_FLAG)),
    );

    // 1. Check required host paths, then stage managed bundle files.
    let require_script =
        build_required_paths_script(transport, bundle).map_err(ApplyFailure::Fatal)?;
    if let Some(script) = &require_script {
        run_remote_script(transport, script)?;
    }
    transport
        .stage_bundle(&arguments.remote_dir, target, bundle)
        .map_err(ApplyFailure::from)?;

    // 2. Create data directories declared in service.yaml.
    apply_data_directories(transport, bundle)?;

    // 3. Merge rendered env with the host-only env file and validate keys.
    apply_merged_env(transport, &directory, bundle)?;

    // 4. Component config rendering and pre-deploy hooks.
    let mut force_recreate = arguments.recreate;
    apply_component_config(transport, bundle, &directory, &mut force_recreate)?;

    // 5. Compose phases: config, pull, up, reload, post hook, health.
    run_compose_phases(transport, arguments, bundle, &directory, force_recreate)?;

    Ok(())
}

/// Renders component configuration and runs the pre-deploy hook.
fn apply_component_config(
    transport: &dyn RemoteTransport,
    bundle: &Bundle,
    directory: &str,
    force_recreate: &mut bool,
) -> Result<(), ApplyFailure> {
    let target = &bundle.target;
    if target.kind == keys::TARGET_KIND_INGRESS && target.name == keys::VIA_TRAEFIK {
        let script = build_traefik_dynamic_script(transport, directory);
        run_remote_script(transport, &script)?;
    }
    if target.kind == keys::TARGET_KIND_INGRESS && target.name == keys::INGRESS_CADDY_COMPONENT {
        let script = build_caddyfile_install_script(transport, directory);
        run_remote_script(transport, &script)?;
    }
    if target.kind == keys::TARGET_KIND_INGRESS && target.name == keys::INGRESS_AUTHELIA_COMPONENT {
        let script = build_authelia_config_script(transport, directory);
        run_remote_script(transport, &script)?;
        // Authelia does not hot-reload its configuration; always recreate so
        // a retry after a post-render failure never leaves stale config up.
        *force_recreate = true;
    }
    if let Some(hook) =
        get_hook_path(bundle, keys::PRE_HOOK_PHASE).map_err(|error| ApplyFailure::Other(error.0))?
    {
        let script = build_hook_script(transport, directory, &hook);
        run_remote_script(transport, &script)?;
    }

    Ok(())
}

/// Runs the Compose config, pull, up, reload, hook and health phases.
fn run_compose_phases(
    transport: &dyn RemoteTransport,
    arguments: &ApplyArguments,
    bundle: &Bundle,
    directory: &str,
    force_recreate: bool,
) -> Result<(), ApplyFailure> {
    let target = &bundle.target;
    // 5. Determine Compose arguments.
    let compose_args = get_compose_args(bundle).map_err(|error| ApplyFailure::Other(error.0))?;

    // 6. Validate the rendered Compose definition before touching containers.
    let config_script = build_compose_script(
        transport,
        directory,
        &compose_args,
        &[
            keys::CONFIG_FLAG.to_string(),
            keys::COMPOSE_QUIET_FLAG.to_string(),
        ],
    );
    run_remote_script(transport, &config_script)?;

    // 7. Pull according to service.yaml and CLI flags.
    let (pull, full_pull) = should_pull(arguments, bundle);
    if pull {
        let pull_parts = get_pull_parts(full_pull);
        let script = build_compose_script(transport, directory, &compose_args, &pull_parts);
        run_remote_script(transport, &script)?;
    }

    // 8. Start containers and wait for Compose health.
    let wait_seconds = compose_wait_seconds(bundle).map_err(ApplyFailure::Fatal)?;
    let mut up_parts = vec![
        keys::COMPOSE_UP_COMMAND.to_string(),
        keys::COMPOSE_DETACH_FLAG.to_string(),
        keys::COMPOSE_WAIT_FLAG.to_string(),
        keys::COMPOSE_WAIT_TIMEOUT_FLAG.to_string(),
        wait_seconds,
        keys::COMPOSE_REMOVE_ORPHANS_FLAG.to_string(),
    ];
    if force_recreate {
        up_parts.push(keys::COMPOSE_FORCE_RECREATE_FLAG.to_string());
    }
    let up_script = build_compose_script(transport, directory, &compose_args, &up_parts);
    run_remote_script(transport, &up_script)?;
    if target.kind == keys::TARGET_KIND_INGRESS && target.name == keys::INGRESS_CADDY_COMPONENT {
        let script = build_caddyfile_reload_script(transport, directory);
        run_remote_script(transport, &script)?;
    }

    // 9. Run the post-deploy hook when present.
    if let Some(hook) = get_hook_path(bundle, keys::POST_HOOK_PHASE)
        .map_err(|error| ApplyFailure::Other(error.0))?
    {
        let script = build_hook_script(transport, directory, &hook);
        run_remote_script(transport, &script)?;
    }

    // 10. Verify every reported container is running and healthy.
    let ps_script = build_compose_script(
        transport,
        directory,
        &compose_args,
        &[
            keys::COMPOSE_PS_COMMAND.to_string(),
            keys::COMPOSE_FORMAT_FLAG.to_string(),
            keys::COMPOSE_JSON_FORMAT.to_string(),
        ],
    );
    let result = run_remote_script(transport, &ps_script)?;
    verify_compose_health(&result.stdout).map_err(ApplyFailure::Fatal)?;
    Ok(())
}

/// Creates the declared data directories of one bundle, when any are declared.
fn apply_data_directories(
    transport: &dyn RemoteTransport,
    bundle: &Bundle,
) -> Result<(), ApplyFailure> {
    let data_value = match get_service_value(bundle, keys::SERVICE_DATA_KEY) {
        Some(value) if !is_falsy_manifest_value(value) => value,
        _ => {
            return Ok(());
        }
    };
    let entries = match data_value {
        ManifestValue::Seq(items) => items,
        _ => {
            return Err(ApplyFailure::Fatal(ApplyError::new(
                keys::SERVICE_DATA_ENTRIES_MESSAGE,
            )));
        }
    };
    if entries.is_empty() {
        return Ok(());
    }
    let script = build_data_directory_script(transport, entries).map_err(ApplyFailure::Fatal)?;
    run_remote_script(transport, &script)?;
    Ok(())
}

/// Merges and writes the bundle env file, when rendered or required keys exist.
fn apply_merged_env(
    transport: &dyn RemoteTransport,
    directory: &str,
    bundle: &Bundle,
) -> Result<(), ApplyFailure> {
    let required_keys = bundle
        .get_env_keys()
        .map_err(|error| ApplyFailure::Other(error.0))?;
    let host_env_text = match bundle.get_host_env_path() {
        Some(path) => transport
            .read_remote_file(&path)
            .map_err(ApplyFailure::from)?,
        None => None,
    };
    let rendered_env_text = bundle
        .get_env_rendered_text()
        .map_err(|error| ApplyFailure::Other(error.0))?;
    if rendered_env_text.is_none() && host_env_text.is_none() && required_keys.is_empty() {
        return Ok(());
    }
    let merged_env = merge_env(
        rendered_env_text.as_deref().unwrap_or_default(),
        host_env_text.as_deref().unwrap_or_default(),
    )
    .map_err(|error| ApplyFailure::Other(error.0))?;
    let host_redactions: Vec<String> = get_env_redact_values(
        host_env_text.as_deref().unwrap_or_default().as_bytes(),
        true,
    )
    .into_iter()
    .filter(|value| value.chars().count() >= 4)
    .collect();
    add_transport_redactions(transport, &host_redactions);
    let merged_redactions = get_env_redact_values(merged_env.as_bytes(), false);
    add_transport_redactions(transport, &merged_redactions);
    if !required_keys.is_empty() {
        let parsed = parse_env(&merged_env).map_err(|error| ApplyFailure::Other(error.0))?;
        validate_env_keys(&parsed, &required_keys).map_err(|error| ApplyFailure::Other(error.0))?;
    }
    let env_path = format!(
        "{}{}{}",
        directory,
        keys::PATH_SEPARATOR,
        keys::OUTPUT_WORKLOAD_ENV_FILENAME
    );
    transport
        .write_remote_file(
            &env_path,
            merged_env.as_bytes(),
            keys::DEFAULT_REMOTE_FILE_MODE,
            &[],
        )
        .map_err(ApplyFailure::from)?;
    Ok(())
}

/// Registers secret strings on a transport for error scrubbing.
fn add_transport_redactions(transport: &dyn RemoteTransport, values: &[String]) {
    let references: Vec<&str> = values.iter().map(String::as_str).collect();
    transport.add_redactions(&references);
}

/// Returns the compose `-f` arguments of one bundle.
fn get_compose_args(bundle: &Bundle) -> Result<Vec<String>, crate::error::BundleError> {
    let compose_file = select_compose_file(bundle)?;
    let mut compose_args = vec![keys::COMPOSE_FILE_FLAG.to_string(), compose_file];
    if bundle
        .files
        .contains_key(keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME)
    {
        compose_args.push(keys::COMPOSE_FILE_FLAG.to_string());
        compose_args.push(keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME.to_string());
    }
    Ok(compose_args)
}

/// Returns the compose pull command parts for one pull mode.
fn get_pull_parts(full_pull: bool) -> Vec<String> {
    if full_pull {
        return vec![keys::PULL_FLAG.to_string()];
    }
    vec![
        keys::PULL_FLAG.to_string(),
        keys::DEFAULT_PULL_FLAG.to_string(),
        keys::DEFAULT_PULL_POLICY.to_string(),
    ]
}

/// Returns the diff header, diff text and changed flag for one target.
pub fn diff_target(
    transport: &dyn RemoteTransport,
    arguments: &ApplyArguments,
    bundle: &Bundle,
) -> Result<(String, String, bool), TransportError> {
    let target = &bundle.target;
    let directory = get_target_directory(&arguments.remote_dir, target);
    let current = transport.get_current_files(&arguments.remote_dir, target)?;
    let new_paths: HashSet<String> = bundle.files.keys().cloned().collect();
    let old_files = old_files_for_diff(&current, Some(&new_paths));
    let mut pieces: Vec<String> = Vec::new();
    let mut all_paths: BTreeSet<&String> = BTreeSet::new();
    all_paths.extend(old_files.keys());
    all_paths.extend(bundle.files.keys());
    for path in all_paths {
        let piece = unified_file_diff(
            path,
            old_files.get(path).map(Vec::as_slice),
            bundle.files.get(path).map(Vec::as_slice),
        );
        if !piece.is_empty() {
            pieces.push(piece);
        }
    }
    let location = build_templated_text(
        keys::DIFF_LOCATION_TEMPLATE,
        &[
            (keys::LABEL_PLACEHOLDER, &get_target_label(target)),
            (keys::HOST_PLACEHOLDER, &target.host_id),
            (keys::DIRECTORY_PLACEHOLDER, &directory),
        ],
    );
    if pieces.is_empty() {
        let header = build_templated_text(
            keys::DIFF_UNCHANGED_TEMPLATE,
            &[(keys::LOCATION_PLACEHOLDER, &location)],
        );
        Ok((header, String::new(), false))
    } else {
        let header = build_templated_text(
            keys::DIFF_HEADER_TEMPLATE,
            &[(keys::LOCATION_PLACEHOLDER, &location)],
        );
        Ok((header, pieces.concat(), true))
    }
}

/// Returns the cached transport of one host, creating it on first use.
pub(crate) fn get_or_create_transport<'a>(
    cache: &'a mut HashMap<String, Box<dyn RemoteTransport>>,
    config: &Config,
    factory: &mut TransportFactory<'_>,
    host_id: &str,
) -> Result<&'a mut Box<dyn RemoteTransport>, TransportError> {
    if cache.contains_key(host_id) {
        return match cache.get_mut(host_id) {
            Some(transport) => Ok(transport),
            None => Err(TransportError::new(build_python_string_repr(host_id))),
        };
    }
    let host = config
        .hosts_by_id
        .get(host_id)
        .ok_or_else(|| TransportError::new(build_python_string_repr(host_id)))?;
    let transport = factory(host)?;
    cache.insert(host_id.to_string(), transport);
    match cache.get_mut(host_id) {
        Some(transport) => Ok(transport),
        None => Err(TransportError::new(build_python_string_repr(host_id))),
    }
}

/// Builds every target bundle, rendering outputs first when not supplied.
fn build_target_bundles(
    config: &Config,
    targets: &[Target],
    repository_root: &Path,
    outputs: Option<&RenderedOutputs>,
) -> Result<Vec<Bundle>, ApplyError> {
    let owned_outputs: Option<RenderedOutputs> = match outputs {
        Some(_) => None,
        None => Some(
            render_all(config, repository_root)
                .map_err(|error| ApplyError::new(error.to_string()))?,
        ),
    };
    let outputs_ref = match outputs {
        Some(outputs) => outputs,
        None => owned_outputs.as_ref().expect("outputs rendered above"),
    };
    let mut bundles = Vec::new();
    for target in targets {
        bundles.push(build_bundle(config, repository_root, target, outputs_ref)?);
    }
    Ok(bundles)
}

/// Prints unified diffs against remote bundles without modifying hosts.
pub fn run_diff(
    arguments: &ApplyArguments,
    config: &Config,
    targets: &[Target],
    repository_root: &Path,
    transport_factory: &mut TransportFactory<'_>,
    outputs: Option<&RenderedOutputs>,
) -> Result<(), ApplyError> {
    let bundles = build_target_bundles(config, targets, repository_root, outputs)?;
    let mut transports: HashMap<String, Box<dyn RemoteTransport>> = HashMap::new();
    for bundle in &bundles {
        let target = &bundle.target;
        let result =
            get_or_create_transport(&mut transports, config, transport_factory, &target.host_id)
                .and_then(|transport| diff_target(transport.as_ref(), arguments, bundle));
        let (header, diffs, _changed) = match result {
            Ok(result) => result,
            Err(error) => {
                return Err(ApplyError::new(build_templated_text(
                    keys::DIFF_FAILED_MESSAGE,
                    &[
                        (keys::LABEL_PLACEHOLDER, &get_target_label(target)),
                        (keys::ERROR_PLACEHOLDER, &error.to_string()),
                    ],
                )));
            }
        };
        print!("{}", header);
        print!("{}", diffs);
        let _ = std::io::stdout().flush();
    }
    Ok(())
}

/// Opens one Otti change, applies all targets and closes on success.
pub fn run_apply(
    arguments: &ApplyArguments,
    config: &Config,
    targets: &[Target],
    repository_root: &Path,
    transport_factory: &mut TransportFactory<'_>,
    otti_client_factory: Option<&mut OttiClientFactory<'_>>,
    outputs: Option<&RenderedOutputs>,
) -> Result<(), ApplyError> {
    let bundles = build_target_bundles(config, targets, repository_root, outputs)?;

    let revision = get_git_short_sha(&SystemProcessRunner, repository_root);
    let intent = build_change_intent(targets, revision.as_deref());
    let (client, change_id) =
        open_otti_change(arguments, config, targets, &intent, otti_client_factory)?;

    let mut transports: HashMap<String, Box<dyn RemoteTransport>> = HashMap::new();
    let outcome = apply_all_bundles(
        arguments,
        config,
        &bundles,
        transport_factory,
        &mut transports,
    );
    let mut closed = false;
    let outcome = match outcome {
        Ok(()) => close_change_after_apply(&client, &change_id, &mut closed),
        Err(error) => Err(error),
    };
    if let Err(error) = outcome {
        report_open_change_after_failure(arguments, &client, &change_id, closed);
        return Err(error);
    }
    Ok(())
}

/// Applies every bundle in order, wrapping non-ApplyError failures by label.
fn apply_all_bundles(
    arguments: &ApplyArguments,
    config: &Config,
    bundles: &[Bundle],
    transport_factory: &mut TransportFactory<'_>,
    transports: &mut HashMap<String, Box<dyn RemoteTransport>>,
) -> Result<(), ApplyError> {
    for bundle in bundles {
        let target = &bundle.target;
        let transport_result =
            get_or_create_transport(transports, config, transport_factory, &target.host_id);
        let transport = match transport_result {
            Ok(transport) => transport,
            Err(error) => {
                return Err(ApplyError::new(build_templated_text(
                    keys::APPLY_FAILED_MESSAGE,
                    &[
                        (keys::LABEL_PLACEHOLDER, &get_target_label(target)),
                        (keys::ERROR_PLACEHOLDER, &error.to_string()),
                    ],
                )));
            }
        };
        match apply_target_inner(transport.as_ref(), arguments, bundle) {
            Ok(()) => {}
            Err(ApplyFailure::Fatal(error)) => return Err(error),
            Err(ApplyFailure::Other(message)) => {
                return Err(ApplyError::new(build_templated_text(
                    keys::APPLY_FAILED_MESSAGE,
                    &[
                        (keys::LABEL_PLACEHOLDER, &get_target_label(target)),
                        (keys::ERROR_PLACEHOLDER, &message),
                    ],
                )));
            }
        }
    }
    Ok(())
}

/// Opens one Otti change for a run, unless Otti was skipped.
///
/// Returns the client and change id, both `None` when skipped.
pub(crate) fn open_otti_change(
    arguments: &ApplyArguments,
    config: &Config,
    targets: &[Target],
    intent: &str,
    otti_client_factory: Option<&mut OttiClientFactory<'_>>,
) -> Result<(Option<OttiClient>, Option<String>), ApplyError> {
    if arguments.no_otti {
        return Ok((None, None));
    }
    let token = match read_otti_token(arguments)? {
        Some(token) => token,
        None => {
            return Err(ApplyError::new(keys::APPLY_OTTI_TOKEN_REQUIRED_MESSAGE));
        }
    };
    let server_url = resolve_otti_server_url(arguments, config)?;
    let created_client = match otti_client_factory {
        Some(factory) => factory(&server_url, &token),
        None => OttiClient::new(&server_url, &token),
    }
    .map_err(ApplyError::from)?;
    let actor = resolve_actor(arguments);
    let touches: Vec<String> = targets
        .iter()
        .map(|target| target.host_id.clone())
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect();
    let change_id = created_client.open_change(intent, &actor, &touches)?;
    println!(
        "{}",
        build_templated_text(
            keys::OTTI_OPENED_CHANGE_MESSAGE,
            &[(keys::CHANGE_PLACEHOLDER, change_id.as_str())],
        )
    );
    Ok((Some(created_client), Some(change_id)))
}

/// Closes the open change after a successful apply, when one is open.
pub(crate) fn close_change_after_apply(
    client: &Option<OttiClient>,
    change_id: &Option<String>,
    closed: &mut bool,
) -> Result<(), ApplyError> {
    if let (Some(client), Some(identifier)) = (client, change_id) {
        client.close_change(identifier)?;
        *closed = true;
        println!(
            "{}",
            build_templated_text(
                keys::OTTI_CLOSED_CHANGE_MESSAGE,
                &[(keys::CHANGE_PLACEHOLDER, identifier)],
            )
        );
    }
    Ok(())
}

/// Reports an open Otti change left behind by a failed apply.
pub(crate) fn report_open_change_after_failure(
    arguments: &ApplyArguments,
    client: &Option<OttiClient>,
    change_id: &Option<String>,
    closed: bool,
) {
    if closed {
        return;
    }
    let identifier = match change_id {
        Some(identifier) => identifier,
        None => {
            return;
        }
    };
    let client = match client {
        Some(client) => client,
        None => {
            return;
        }
    };
    if arguments.close_on_error {
        match client.close_change(identifier) {
            Ok(_) => {
                eprintln!(
                    "{}",
                    build_templated_text(
                        keys::OTTI_CLOSED_AFTER_FAILURE_MESSAGE,
                        &[(keys::CHANGE_PLACEHOLDER, identifier)],
                    )
                );
            }
            Err(error) => {
                eprintln!(
                    "{}",
                    build_templated_text(
                        keys::OTTI_LEFT_OPEN_CLOSE_FAILED_MESSAGE,
                        &[
                            (keys::CHANGE_PLACEHOLDER, identifier),
                            (keys::ERROR_PLACEHOLDER, &error.message),
                        ],
                    )
                );
            }
        }
    } else {
        eprintln!(
            "{}",
            build_templated_text(
                keys::OTTI_LEFT_OPEN_MESSAGE,
                &[(keys::CHANGE_PLACEHOLDER, identifier)],
            )
        );
    }
}
