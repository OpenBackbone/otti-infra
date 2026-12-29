//! Deployment orchestration: apply and SSH diff over target bundles.
//!
//! Ported from otti-platform `platform/apply/apply.py` (Apache-2.0), reusing
//! target resolution from `topology`, bundles from `bundle`, remote access
//! from `ssh_transport`, and pure diff helpers from `diff`.

mod change;
mod compose;
mod scripts;

use crate::bundle::{Bundle, build_bundle, get_hook_path};
use crate::config::Config;
use crate::constant as keys;
use crate::diff::{old_files_for_diff, unified_file_diff};
use crate::env_file::{merge_env, parse_env, validate_env_keys};
use crate::error::{ApplyError, OttiError, TransportError};
use crate::otti_client::{OttiClient, convert_json_value_to_text, is_json_value_truthy};
use crate::process::{ProcessCommand, ProcessRunner, SystemProcessRunner};
use crate::render::output::RenderedOutputs;
use crate::render::value::get_role_host_id;
use crate::render_emitters::render_all;
use crate::ssh_transport::{
    RemoteResult, RemoteTransport, SshTransport, convert_json_scalar_text, expand_home_path,
    get_env_redact_values, get_target_directory,
};
use crate::text::build_python_string_repr;
use crate::text::build_templated_text;
use crate::text::get_strerror_text;
use crate::text::strip_python_whitespace;
use crate::topology::Target;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use compose::{
    compose_wait_seconds, get_compose_args, get_pull_parts, should_pull, verify_compose_health,
};
use scripts::{
    build_authelia_config_script, build_caddyfile_install_script, build_caddyfile_reload_script,
    build_compose_script, build_data_directory_script, build_hook_script,
    build_required_paths_script, build_traefik_dynamic_script,
};

pub(crate) use change::{
    append_intent_part, finish_otti_change, get_sorted_target_names, get_target_label,
    open_otti_change,
};
pub use change::{build_change_intent, collect_changed_paths};

/// Arguments of one apply or diff run, mirroring the Python engine's flags.
#[derive(Debug, Clone)]
pub struct ApplyArguments {
    /// Instance config directory.
    pub config: PathBuf,
    /// Workload project names to deploy.
    pub projects: Vec<String>,
    /// Workload projects removed from the selection.
    pub exclude_projects: Vec<String>,
    /// Select every pipeline workload.
    pub all_workloads: bool,
    /// Limit to one scope (`workloads` or `ingress`).
    pub scope: Option<String>,
    /// Host ids or aliases limiting the targets.
    pub hosts: Vec<String>,
    /// Ingress group to deploy (`routing`, `edge` or `all`).
    pub ingress: Option<String>,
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
    /// Skip opening and closing an Otti change.
    pub no_otti: bool,
    /// Close an open Otti change when apply fails.
    pub close_on_error: bool,
    /// Otti server base URL override.
    pub otti_server: Option<String>,
    /// File containing the Otti write token.
    pub otti_token_file: Option<PathBuf>,
    /// Otti change actor name override.
    pub otti_actor: Option<String>,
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
            exclude_projects: Vec::new(),
            all_workloads: false,
            scope: None,
            hosts: Vec::new(),
            ingress: None,
            remote_dir: keys::DEFAULT_REMOTE_DIR.to_string(),
            diff: false,
            dry_run: false,
            pull: false,
            no_pull: false,
            recreate: false,
            no_otti: false,
            close_on_error: false,
            otti_server: None,
            otti_token_file: None,
            otti_actor: None,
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

/// Returns the service value of one key of a bundle, when present.
fn get_service_value<'a>(bundle: &'a Bundle, key: &str) -> Option<&'a Value> {
    bundle.service.get(key)
}

/// Returns whether `service.yaml` `sudo` is enabled, rejecting non-boolean values.
fn is_service_sudo_enabled(bundle: &Bundle) -> Result<bool, ApplyError> {
    match get_service_value(bundle, keys::SUDO_FLAG) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err(ApplyError::new(build_templated_text(
            keys::SERVICE_SUDO_BOOLEAN_MESSAGE,
            &[(keys::TARGET_PLACEHOLDER, &bundle.target.name)],
        ))),
    }
}

/// Returns the optional text of an absolute safe path service value.
fn get_valid_absolute_path(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => {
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

/// Returns the text spelling of one optional service value.
fn get_service_value_text(value: Option<&Value>) -> String {
    match value {
        Some(value) => convert_json_value_to_text(value),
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
    let service_sudo = is_service_sudo_enabled(bundle).map_err(ApplyFailure::Fatal)?;
    transport.set_force_sudo(arguments.sudo || service_sudo);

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

/// Builds one target-labelled failure message.
fn build_target_error(message: &str, target: &Target, detail: &str) -> ApplyError {
    ApplyError::new(build_templated_text(
        message,
        &[
            (keys::LABEL_PLACEHOLDER, &get_target_label(target)),
            (keys::ERROR_PLACEHOLDER, detail),
        ],
    ))
}

/// Runs one bundle hook phase when declared.
fn run_hook_phase(
    transport: &dyn RemoteTransport,
    bundle: &Bundle,
    directory: &str,
    phase: &str,
) -> Result<(), ApplyFailure> {
    if let Some(hook) =
        get_hook_path(bundle, phase).map_err(|error| ApplyFailure::Other(error.0))?
    {
        let script = build_hook_script(transport, directory, &hook);
        run_remote_script(transport, &script)?;
    }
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
    run_hook_phase(transport, bundle, directory, keys::PRE_HOOK_PHASE)?;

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
    run_hook_phase(transport, bundle, directory, keys::POST_HOOK_PHASE)?;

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
        Some(value) if is_json_value_truthy(value) => value,
        _ => {
            return Ok(());
        }
    };
    let entries = match data_value {
        Value::Array(items) => items,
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
    selected_targets: &[Target],
    repository_root: &Path,
    transport_factory: &mut TransportFactory<'_>,
    outputs: Option<&RenderedOutputs>,
) -> Result<(), ApplyError> {
    let diff_bundles = build_target_bundles(config, selected_targets, repository_root, outputs)?;
    let mut transports: HashMap<String, Box<dyn RemoteTransport>> = HashMap::new();
    for bundle in &diff_bundles {
        let target = &bundle.target;
        let result =
            get_or_create_transport(&mut transports, config, transport_factory, &target.host_id)
                .and_then(|transport| diff_target(transport.as_ref(), arguments, bundle));
        let (header, diffs, _changed) = match result {
            Ok(result) => result,
            Err(error) => {
                return Err(build_target_error(
                    keys::DIFF_FAILED_MESSAGE,
                    target,
                    &error.to_string(),
                ));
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
    finish_otti_change(arguments, &client, &change_id, outcome)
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
        let transport =
            get_or_create_transport(transports, config, transport_factory, &target.host_id)
                .map_err(|error| {
                    build_target_error(keys::APPLY_FAILED_MESSAGE, target, &error.to_string())
                })?;
        match apply_target_inner(transport.as_ref(), arguments, bundle) {
            Ok(()) => {}
            Err(ApplyFailure::Fatal(error)) => return Err(error),
            Err(ApplyFailure::Other(message)) => {
                return Err(build_target_error(
                    keys::APPLY_FAILED_MESSAGE,
                    target,
                    &message,
                ));
            }
        }
    }
    Ok(())
}
