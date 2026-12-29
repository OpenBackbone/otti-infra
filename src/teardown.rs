//! First-class workload teardown with an explicit data disposition.
//!
//! New behavior from the Phase 1 design (no Python-engine equivalent):
//! removing a workload stops its containers, deletes its bundle directory
//! with symlink guards, and retains or purges its data directory only as
//! the operator's explicit `data_disposition` says.

use crate::apply::{
    ApplyArguments, OttiClientFactory, TransportFactory, append_intent_part,
    close_change_after_apply, get_git_short_sha, get_or_create_transport, get_sorted_target_names,
    get_target_label, open_otti_change, report_open_change_after_failure,
};
use crate::config::Config;
use crate::constant as keys;
use crate::error::ApplyError;
use crate::render_emitters::build_templated_text;
use crate::ssh_transport::{
    RemoteTransport, SystemProcessRunner, build_remote_preamble, get_target_directory,
    quote_shell_value,
};
use crate::topology::{Target, TargetSelection, resolve_removal_targets};
use std::collections::HashMap;
use std::path::PathBuf;

/// What happens to a torn-down workload's data directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataDisposition {
    /// Leave `/data/<name>` in place.
    Retain,
    /// Delete `/data/<name>` with the workload directory.
    Purge,
}

/// Arguments of one teardown run.
#[derive(Debug, Clone)]
pub struct TeardownArguments {
    /// Instance config directory.
    pub config: PathBuf,
    /// Workload project names to tear down.
    pub projects: Vec<String>,
    /// Host ids or aliases limiting the targets.
    pub hosts: Vec<String>,
    /// Remote bundle root directory.
    pub remote_dir: String,
    /// Explicit data disposition; never guessed.
    pub data_disposition: Option<DataDisposition>,
    /// Otti server base URL override.
    pub otti_server: Option<String>,
    /// File containing the Otti write token.
    pub otti_token_file: Option<PathBuf>,
    /// Otti change actor name override.
    pub otti_actor: Option<String>,
    /// Skip opening and closing an Otti change.
    pub no_otti: bool,
    /// Close an open Otti change when teardown fails.
    pub close_on_error: bool,
    /// SSH private key path overriding the host config.
    pub ssh_key: Option<String>,
    /// Extra ssh `-o` options.
    pub ssh_options: Vec<String>,
    /// Force sudo docker for non-root remote teardowns.
    pub sudo: bool,
}

impl Default for TeardownArguments {
    fn default() -> Self {
        Self {
            config: PathBuf::new(),
            projects: Vec::new(),
            hosts: Vec::new(),
            remote_dir: keys::DEFAULT_REMOTE_DIR.to_string(),
            data_disposition: None,
            otti_server: None,
            otti_token_file: None,
            otti_actor: None,
            no_otti: false,
            close_on_error: false,
            ssh_key: None,
            ssh_options: Vec::new(),
            sudo: false,
        }
    }
}

/// Resolves teardown targets, refusing ingress components and `gitea`.
///
/// Removal resolution admits `scaffold` and `manual` workloads (see
/// `topology::resolve_removal_targets`): decommission scaffolds the
/// workload, tears it down, then deletes its config.
pub fn resolve_teardown_targets(
    config: &Config,
    arguments: &TeardownArguments,
) -> Result<Vec<Target>, ApplyError> {
    let selection = TargetSelection {
        projects: arguments.projects.clone(),
        hosts: arguments.hosts.clone(),
        ingress: None,
        all_workloads: false,
        exclude_projects: Vec::new(),
        scope: None,
        include_manual: false,
        changed_files: Vec::new(),
        repository_root: None,
    };
    let targets =
        resolve_removal_targets(config, &selection).map_err(|error| ApplyError::new(error.0))?;
    refuse_teardown_targets(&targets)?;
    Ok(targets)
}

/// Refuses ingress components, unknown kinds, unsafe names and `gitea`.
fn refuse_teardown_targets(targets: &[Target]) -> Result<(), ApplyError> {
    let project_pattern = regex::Regex::new(keys::PROJECT_NAME_PATTERN).expect("project pattern");
    for target in targets {
        if target.kind == keys::TARGET_KIND_INGRESS {
            return Err(ApplyError::new(build_templated_text(
                keys::TEARDOWN_REFUSE_INGRESS_MESSAGE,
                &[(keys::NAME_PLACEHOLDER, &target.name)],
            )));
        }
        if target.kind != keys::TARGET_KIND_WORKLOAD {
            return Err(ApplyError::new(build_templated_text(
                keys::TEARDOWN_REFUSE_KIND_MESSAGE,
                &[
                    (keys::NAME_PLACEHOLDER, &target.name),
                    (keys::KIND_PLACEHOLDER, &target.kind),
                ],
            )));
        }
        if !project_pattern.is_match(&target.name) {
            return Err(ApplyError::new(build_templated_text(
                keys::TEARDOWN_INVALID_NAME_MESSAGE,
                &[(keys::NAME_PLACEHOLDER, &target.name)],
            )));
        }
        if target.name == keys::GITEA_PROJECT {
            return Err(ApplyError::new(build_templated_text(
                keys::TEARDOWN_REFUSE_PROTECTED_MESSAGE,
                &[(keys::NAME_PLACEHOLDER, &target.name)],
            )));
        }
    }
    Ok(())
}

/// Returns the explicit data disposition, refusing to guess one.
fn get_required_data_disposition(
    arguments: &TeardownArguments,
) -> Result<DataDisposition, ApplyError> {
    match arguments.data_disposition {
        Some(disposition) => Ok(disposition),
        None => Err(ApplyError::new(keys::TEARDOWN_DISPOSITION_REQUIRED_MESSAGE)),
    }
}

/// Builds the remote script tearing down one target on its host.
pub fn build_teardown_script(
    transport: &dyn RemoteTransport,
    remote_dir: &str,
    target: &Target,
    disposition: &DataDisposition,
) -> String {
    build_teardown_script_with_data_root(
        transport,
        remote_dir,
        keys::DATA_DIRECTORY_PREFIX,
        target,
        disposition,
    )
}

/// Builds the remote script tearing down one target under one data root.
pub fn build_teardown_script_with_data_root(
    transport: &dyn RemoteTransport,
    remote_dir: &str,
    data_root: &str,
    target: &Target,
    disposition: &DataDisposition,
) -> String {
    let directory = get_target_directory(remote_dir, target);
    let remote_root = remote_dir.trim_end_matches(keys::PATH_SEPARATOR);
    let workloads_root = format!(
        "{}{}{}",
        remote_root,
        keys::PATH_SEPARATOR,
        keys::WORKLOAD_REMOTE_KIND
    );
    let data_root_text = get_data_root_text(data_root);
    let data_directory = format!("{}{}{}", data_root_text, keys::PATH_SEPARATOR, target.name);
    let preamble = build_remote_preamble(transport.get_force_sudo());
    let data_removal = match disposition {
        DataDisposition::Retain => keys::TEARDOWN_DATA_RETAIN_COMMAND,
        DataDisposition::Purge => keys::TEARDOWN_DATA_PURGE_COMMAND,
    };
    build_templated_text(
        keys::TEARDOWN_SCRIPT_TEMPLATE,
        &[
            (keys::PREAMBLE_PLACEHOLDER, preamble.trim_end()),
            (
                keys::REMOTE_ROOT_PLACEHOLDER,
                &quote_shell_value(remote_root),
            ),
            (
                keys::WORKLOADS_ROOT_PLACEHOLDER,
                &quote_shell_value(&workloads_root),
            ),
            (keys::DIRECTORY_PLACEHOLDER, &quote_shell_value(&directory)),
            (
                keys::DATA_ROOT_PLACEHOLDER,
                &quote_shell_value(data_root_text),
            ),
            (
                keys::BUNDLE_NAME_PLACEHOLDER,
                &quote_shell_value(&target.name),
            ),
            (
                keys::WORKLOADS_NAME_PLACEHOLDER,
                &quote_shell_value(keys::WORKLOAD_REMOTE_KIND),
            ),
            (
                keys::DATA_DIRECTORY_PLACEHOLDER,
                &quote_shell_value(&data_directory),
            ),
            (
                keys::PRIMARY_COMPOSE_FILE_PLACEHOLDER,
                keys::BLUEPRINT_COMPOSE_FILENAMES[0],
            ),
            (
                keys::SECONDARY_COMPOSE_FILE_PLACEHOLDER,
                keys::BLUEPRINT_COMPOSE_FILENAMES[1],
            ),
            (keys::DATA_REMOVAL_PLACEHOLDER, data_removal),
        ],
    )
}

/// Returns the trimmed data root, falling back to the default data root.
fn get_data_root_text(data_root: &str) -> &str {
    let trimmed = data_root.trim_end_matches(keys::PATH_SEPARATOR);
    match trimmed.is_empty() {
        true => keys::DATA_DIRECTORY_PREFIX.trim_end_matches(keys::PATH_SEPARATOR),
        false => trimmed,
    }
}

/// Tears down one target: compose down, then guarded directory removal.
pub fn teardown_target(
    transport: &dyn RemoteTransport,
    arguments: &TeardownArguments,
    target: &Target,
) -> Result<(), ApplyError> {
    refuse_teardown_targets(std::slice::from_ref(target))?;
    let disposition = get_required_data_disposition(arguments)?;
    teardown_target_inner(transport, arguments, target, &disposition).map_err(ApplyError::new)
}

/// Runs one teardown script, keeping transport failures addressable by label.
fn teardown_target_inner(
    transport: &dyn RemoteTransport,
    arguments: &TeardownArguments,
    target: &Target,
    disposition: &DataDisposition,
) -> Result<(), String> {
    transport.set_force_sudo(arguments.sudo);
    let script = build_teardown_script(transport, &arguments.remote_dir, target, disposition);
    transport
        .run_script(&script, None, true, &[])
        .map_err(|error| error.0)?;
    Ok(())
}

/// Tears down all targets inside one Otti change.
pub fn run_teardown(
    config: &Config,
    targets: &[Target],
    arguments: &TeardownArguments,
    transport_factory: &mut TransportFactory<'_>,
    otti_client_factory: Option<&mut OttiClientFactory<'_>>,
) -> Result<(), ApplyError> {
    refuse_teardown_targets(targets)?;
    let disposition = get_required_data_disposition(arguments)?;
    let apply_arguments = build_apply_arguments(arguments);
    let revision = get_git_short_sha(&SystemProcessRunner, &arguments.config);
    let intent = build_teardown_intent(targets, revision.as_deref());
    let (client, change_id) = open_otti_change(
        &apply_arguments,
        config,
        targets,
        &intent,
        otti_client_factory,
    )?;

    let mut transports: HashMap<String, Box<dyn RemoteTransport>> = HashMap::new();
    let outcome = teardown_all_targets(
        config,
        targets,
        arguments,
        &disposition,
        transport_factory,
        &mut transports,
    );
    let mut closed = false;
    let outcome = match outcome {
        Ok(()) => close_change_after_apply(&client, &change_id, &mut closed),
        Err(error) => Err(error),
    };
    if let Err(error) = outcome {
        report_open_change_after_failure(&apply_arguments, &client, &change_id, closed);
        return Err(error);
    }
    Ok(())
}

/// Builds the shared apply-shaped arguments carrying token, Otti and ssh flags.
fn build_apply_arguments(arguments: &TeardownArguments) -> ApplyArguments {
    ApplyArguments {
        otti_server: arguments.otti_server.clone(),
        otti_token_file: arguments.otti_token_file.clone(),
        otti_actor: arguments.otti_actor.clone(),
        no_otti: arguments.no_otti,
        close_on_error: arguments.close_on_error,
        ssh_key: arguments.ssh_key.clone(),
        ssh_options: arguments.ssh_options.clone(),
        sudo: arguments.sudo,
        ..ApplyArguments::default()
    }
}

/// Tears down every target in order, wrapping failures with the target label.
fn teardown_all_targets(
    config: &Config,
    targets: &[Target],
    arguments: &TeardownArguments,
    disposition: &DataDisposition,
    transport_factory: &mut TransportFactory<'_>,
    transports: &mut HashMap<String, Box<dyn RemoteTransport>>,
) -> Result<(), ApplyError> {
    for target in targets {
        let transport_result =
            get_or_create_transport(transports, config, transport_factory, &target.host_id);
        let transport = match transport_result {
            Ok(transport) => transport,
            Err(error) => {
                return Err(ApplyError::new(build_templated_text(
                    keys::TEARDOWN_FAILED_MESSAGE,
                    &[
                        (keys::LABEL_PLACEHOLDER, &get_target_label(target)),
                        (keys::ERROR_PLACEHOLDER, &error.to_string()),
                    ],
                )));
            }
        };
        teardown_target_inner(transport.as_ref(), arguments, target, disposition).map_err(
            |message| {
                ApplyError::new(build_templated_text(
                    keys::TEARDOWN_FAILED_MESSAGE,
                    &[
                        (keys::LABEL_PLACEHOLDER, &get_target_label(target)),
                        (keys::ERROR_PLACEHOLDER, &message),
                    ],
                ))
            },
        )?;
    }
    Ok(())
}

/// Builds the Otti change intent of one teardown run.
fn build_teardown_intent(targets: &[Target], revision: Option<&str>) -> String {
    let workloads = get_sorted_target_names(targets, keys::TARGET_KIND_WORKLOAD);
    let mut intent = keys::TEARDOWN_INTENT_PREFIX.to_string();
    append_intent_part(&mut intent, keys::WORKLOADS_INTENT_PREFIX, &workloads);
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
