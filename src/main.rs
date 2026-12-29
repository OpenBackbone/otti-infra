//! Parses arguments, calls the library, and maps errors to exit codes.

use clap::{Parser, Subcommand};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

/// Declared-infra engine CLI, flag-compatible subset of the Python tools.
#[derive(Debug, Parser)]
#[command(name = otti_infra::constant::BINARY_NAME, args_override_self = true)]
struct Arguments {
    /// The command to run.
    #[command(subcommand)]
    command: Command,
}

/// Project and host flags shared by selection and teardown commands.
#[derive(Debug, clap::Args)]
struct ProjectHostArguments {
    /// Workload project names to deploy (repeatable).
    #[arg(long = otti_infra::constant::PROJECT_FLAG, num_args = 1.., value_name = otti_infra::constant::NAME_VALUE_NAME)]
    projects: Vec<String>,
    /// Host id or alias limiting the targets (repeatable).
    #[arg(long = otti_infra::constant::HOST_FLAG, num_args = 1.., value_name = otti_infra::constant::HOST_VALUE_NAME)]
    hosts: Vec<String>,
}

/// Remote SSH and Otti change-tracking flags shared by `apply` and `teardown`.
#[derive(Debug, clap::Args)]
struct OttiChangeArguments {
    /// Otti server base URL override.
    #[arg(long = otti_infra::constant::OTTI_SERVER_PROJECT)]
    otti_server: Option<String>,
    /// File containing the Otti write token.
    #[arg(long = otti_infra::constant::OTTI_TOKEN_FILE_FLAG)]
    otti_token_file: Option<PathBuf>,
    /// Otti change actor name override.
    #[arg(long = otti_infra::constant::OTTI_ACTOR_FLAG)]
    otti_actor: Option<String>,
    /// Skip opening and closing an Otti change.
    #[arg(long = otti_infra::constant::NO_OTTI_FLAG)]
    no_otti: bool,
}

/// SSH connection flags shared by `apply` and `teardown`.
#[derive(Debug, clap::Args)]
struct SshArguments {
    /// SSH private key path overriding the host config.
    #[arg(long = otti_infra::constant::SSH_KEY_FLAG)]
    ssh_key: Option<String>,
    /// Extra ssh `-o` options (repeatable).
    #[arg(long = otti_infra::constant::SSH_OPTION_CLI_FLAG, num_args = 1.., value_name = otti_infra::constant::OPT_VALUE_NAME)]
    ssh_options: Vec<String>,
}

/// Remote flag bundle passed to CLI-to-library argument builders.
struct RemoteOttiArguments {
    remote_dir: String,
    otti: OttiChangeArguments,
    close_on_error: bool,
    ssh: SshArguments,
    sudo: bool,
}

/// Target selection flags shared by `list-targets` and `apply`.
#[derive(Debug, clap::Args)]
struct SelectionArguments {
    /// Project and host selection flags.
    #[command(flatten)]
    project_host: ProjectHostArguments,
    /// Ingress group to deploy (`routing`, `edge` or `all`).
    #[arg(long = otti_infra::constant::INGRESS_FLAG, value_parser = clap::builder::PossibleValuesParser::new(otti_infra::constant::INGRESS_GROUP_VALUES), value_name = otti_infra::constant::GROUP_VALUE_NAME)]
    ingress: Option<String>,
    /// Select every pipeline workload.
    #[arg(long = otti_infra::constant::ALL_WORKLOADS_FLAG)]
    all_workloads: bool,
    /// Exclude workload projects from the selection (repeatable).
    #[arg(long = otti_infra::constant::EXCLUDE_PROJECT_FLAG, num_args = 1.., value_name = otti_infra::constant::NAME_VALUE_NAME)]
    exclude_projects: Vec<String>,
    /// Limit to one scope (`workloads` or `ingress`).
    #[arg(long = otti_infra::constant::SCOPE_FLAG, value_parser = clap::builder::PossibleValuesParser::new(otti_infra::constant::SCOPE_VALUES))]
    scope: Option<String>,
    /// Allow an explicitly named `manual` workload.
    #[arg(long = otti_infra::constant::INCLUDE_MANUAL_FLAG)]
    include_manual: bool,
    /// Map changed repository paths to deploy targets (repeatable).
    #[arg(long = otti_infra::constant::CHANGED_FILE_FLAG, num_args = 1.., value_name = otti_infra::constant::PATH_VALUE_NAME)]
    changed_files: Vec<String>,
    /// Read changed repository paths, one per line, from stdin.
    #[arg(long = otti_infra::constant::CHANGED_FILES_FROM_STDIN_FLAG)]
    changed_files_from_stdin: bool,
}

/// Settings flags of the `serve` command.
#[derive(Debug, clap::Args)]
struct ServeCommandArguments {
    /// Bind address of the HTTP listener (host and port).
    #[arg(long = otti_infra::constant::SERVE_BIND_ADDRESS_FLAG, default_value = otti_infra::constant::SERVE_DEFAULT_BIND_ADDRESS)]
    bind_address: String,
    /// Directory holding the op log, artifacts and checkouts.
    #[arg(long = otti_infra::constant::SERVE_STATE_DIRECTORY_FLAG)]
    state_directory: PathBuf,
    /// Local checkout directory of the instance repository.
    #[arg(long = otti_infra::constant::SERVE_REPOSITORY_DIRECTORY_FLAG)]
    repository_directory: PathBuf,
    /// Remote url the instance repository is cloned and fetched from.
    #[arg(long = otti_infra::constant::SERVE_REMOTE_URL_FLAG)]
    remote_url: String,
    /// Reference whose config the declared endpoints serve.
    #[arg(long = otti_infra::constant::SERVE_REFERENCE_FLAG, default_value = otti_infra::constant::SERVE_DEFAULT_REFERENCE)]
    reference: String,
    /// Read-scope service bearer token (or `OTTI_INFRA_READ_TOKEN`).
    #[arg(long = otti_infra::constant::SERVE_READ_TOKEN_FLAG)]
    read_token: Option<String>,
    /// Write-scope service bearer token (or `OTTI_INFRA_WRITE_TOKEN`).
    #[arg(long = otti_infra::constant::SERVE_WRITE_TOKEN_FLAG)]
    write_token: Option<String>,
    /// Otti server base URL override (or `OTTI_SERVER`).
    #[arg(long = otti_infra::constant::OTTI_SERVER_PROJECT)]
    otti_server: Option<String>,
    /// Otti read token (or `OTTI_READ_TOKEN`).
    #[arg(long = otti_infra::constant::SERVE_OTTI_READ_TOKEN_FLAG)]
    otti_read_token: Option<String>,
    /// Deploy workflow name dispatched for applies.
    #[arg(long = otti_infra::constant::SERVE_WORKFLOW_FLAG)]
    workflow: Option<String>,
    /// Git host API base url of the workflow dispatcher.
    #[arg(long = otti_infra::constant::SERVE_WORKFLOW_BASE_URL_FLAG)]
    workflow_base_url: Option<String>,
    /// `owner/repository` the workflow dispatcher dispatches in.
    #[arg(long = otti_infra::constant::SERVE_WORKFLOW_REPOSITORY_FLAG)]
    workflow_repository: Option<String>,
    /// Workflow dispatcher token (or `OTTI_INFRA_WORKFLOW_TOKEN`).
    #[arg(long = otti_infra::constant::SERVE_WORKFLOW_TOKEN_FLAG)]
    workflow_token: Option<String>,
    /// Seconds between background run polls.
    #[arg(long = otti_infra::constant::SERVE_POLL_INTERVAL_FLAG, default_value_t = otti_infra::constant::SERVE_DEFAULT_POLL_INTERVAL_SECONDS)]
    poll_interval_seconds: u64,
    /// Seconds between background drift watch polls; zero disables.
    #[arg(long = otti_infra::constant::SERVE_DRIFT_WATCH_INTERVAL_FLAG, default_value_t = otti_infra::constant::SERVE_DRIFT_WATCH_INTERVAL_SECONDS)]
    drift_watch_interval_seconds: u64,
}

/// The supported engine commands.
#[derive(Debug, Subcommand)]
enum Command {
    /// Validate one instance config directory and exit.
    #[command(name = otti_infra::constant::VALIDATE_COMMAND)]
    Validate {
        /// Instance config directory (`instance.yaml`, `hosts.yaml`, ...).
        #[arg(long = otti_infra::constant::CONFIG_FLAG)]
        config: PathBuf,
    },
    /// Render one instance config, optionally writing artifacts to a directory.
    #[command(name = otti_infra::constant::RENDER_COMMAND)]
    Render {
        /// Instance config directory (`instance.yaml`, `hosts.yaml`, ...).
        #[arg(long = otti_infra::constant::CONFIG_FLAG)]
        config: PathBuf,
        /// Directory to write rendered artifacts into.
        #[arg(long = otti_infra::constant::OUT_FLAG)]
        out: Option<PathBuf>,
        /// Validate the config and exit without writing files.
        #[arg(long = otti_infra::constant::VALIDATE_COMMAND)]
        validate: bool,
    },
    /// Print resolved deployment targets as JSON without touching hosts.
    #[command(name = otti_infra::constant::LIST_TARGETS_COMMAND)]
    ListTargets {
        /// Instance config directory (`instance.yaml`, `hosts.yaml`, ...).
        #[arg(long = otti_infra::constant::CONFIG_FLAG)]
        config: PathBuf,
        /// Target selection flags.
        #[command(flatten)]
        selection: SelectionArguments,
    },
    /// Deploy targets to their hosts, or print diffs with `--diff`.
    #[command(name = otti_infra::constant::APPLY_COMMAND)]
    Apply {
        /// Instance config directory (`instance.yaml`, `hosts.yaml`, ...).
        #[arg(long = otti_infra::constant::CONFIG_FLAG)]
        config: PathBuf,
        /// Target selection flags.
        #[command(flatten)]
        selection: SelectionArguments,
        /// Remote bundle root directory.
        #[arg(long = otti_infra::constant::REMOTE_DIR_FLAG, default_value = otti_infra::constant::DEFAULT_REMOTE_DIR)]
        remote_dir: String,
        /// Print unified diffs against the remote bundle without applying.
        #[arg(long = otti_infra::constant::DIFF_FLAG, conflicts_with = "dry_run")]
        diff: bool,
        /// Alias for `--diff`: show remote changes without applying.
        #[arg(long = otti_infra::constant::DRY_RUN_FLAG)]
        dry_run: bool,
        /// Run docker compose pull before up instead of the missing policy.
        #[arg(long = otti_infra::constant::PULL_FLAG, conflicts_with = "no_pull")]
        pull: bool,
        /// Skip docker compose pull.
        #[arg(long = otti_infra::constant::NO_PULL_FLAG)]
        no_pull: bool,
        /// Force recreate containers on docker compose up.
        #[arg(long = otti_infra::constant::RECREATE_FLAG)]
        recreate: bool,
        /// Otti change-tracking flags.
        #[command(flatten)]
        otti: OttiChangeArguments,
        /// Close an open Otti change when apply fails.
        #[arg(long = otti_infra::constant::CLOSE_ON_ERROR_FLAG)]
        close_on_error: bool,
        /// SSH connection flags.
        #[command(flatten)]
        ssh: SshArguments,
        /// Force sudo docker for non-root remote deploys.
        #[arg(long = otti_infra::constant::SUDO_FLAG)]
        sudo: bool,
        /// Print resolved targets as JSON without touching hosts.
        #[arg(long = otti_infra::constant::LIST_TARGETS_COMMAND)]
        list_targets: bool,
    },
    /// Tear down deployed workloads and remove their bundle directories.
    #[command(name = otti_infra::constant::TEARDOWN_COMMAND)]
    Teardown {
        /// Instance config directory (`instance.yaml`, `hosts.yaml`, ...).
        #[arg(long = otti_infra::constant::CONFIG_FLAG)]
        config: PathBuf,
        /// Project and host selection flags.
        #[command(flatten)]
        project_host: ProjectHostArguments,
        /// What happens to the workload data directory (required).
        #[arg(long = otti_infra::constant::DATA_DISPOSITION_FLAG, required = true, value_parser = clap::builder::PossibleValuesParser::new(otti_infra::constant::DATA_DISPOSITION_VALUES), value_name = otti_infra::constant::DISPOSITION_VALUE_NAME)]
        data_disposition: String,
        /// Remote bundle root directory.
        #[arg(long = otti_infra::constant::REMOTE_DIR_FLAG, default_value = otti_infra::constant::DEFAULT_REMOTE_DIR)]
        remote_dir: String,
        /// Otti change-tracking flags.
        #[command(flatten)]
        otti: OttiChangeArguments,
        /// Close an open Otti change when teardown fails.
        #[arg(long = otti_infra::constant::CLOSE_ON_ERROR_FLAG)]
        close_on_error: bool,
        /// SSH connection flags.
        #[command(flatten)]
        ssh: SshArguments,
        /// Force sudo docker for non-root remote teardowns.
        #[arg(long = otti_infra::constant::SUDO_FLAG)]
        sudo: bool,
    },
    /// Run the declared-infra HTTP service over the instance repository.
    #[command(name = otti_infra::constant::SERVE_COMMAND)]
    Serve {
        /// Serve settings flags.
        #[command(flatten)]
        arguments: ServeCommandArguments,
    },
}

/// Runs one command and prints its outcome.
fn main() -> ExitCode {
    let arguments = Arguments::parse();
    match run(arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{} {message}", otti_infra::constant::ERROR_PREFIX);
            ExitCode::FAILURE
        }
    }
}

/// Executes the parsed command.
fn run(arguments: Arguments) -> Result<(), String> {
    match arguments.command {
        Command::Validate { config } => {
            let _config = otti_infra::config::load_config(&config).map_err(|error| error.0)?;
            print_validated_message(&config);
            Ok(())
        }
        Command::Render {
            config,
            out,
            validate,
        } => run_render(&config, out, validate),
        Command::ListTargets { config, selection } => run_list_targets(&config, selection),
        Command::Apply {
            config,
            selection,
            remote_dir,
            diff,
            dry_run,
            pull,
            no_pull,
            recreate,
            otti,
            close_on_error,
            ssh,
            sudo,
            list_targets,
        } => run_apply_command(cli_apply_arguments(
            config,
            selection,
            RemoteOttiArguments {
                remote_dir,
                otti,
                close_on_error,
                ssh,
                sudo,
            },
            ApplyModeFlags {
                diff,
                dry_run,
                pull,
                no_pull,
                recreate,
                list_targets,
            },
        )),
        Command::Teardown {
            config,
            project_host,
            data_disposition,
            remote_dir,
            otti,
            close_on_error,
            ssh,
            sudo,
        } => run_teardown_command(cli_teardown_arguments(
            config,
            project_host,
            data_disposition,
            RemoteOttiArguments {
                remote_dir,
                otti,
                close_on_error,
                ssh,
                sudo,
            },
        )),
        Command::Serve { arguments } => run_serve_command(arguments),
    }
}

/// Apply-only mode flags outside target selection and shared remote flags.
struct ApplyModeFlags {
    diff: bool,
    dry_run: bool,
    pull: bool,
    no_pull: bool,
    recreate: bool,
    list_targets: bool,
}

/// Copies shared remote SSH, Otti, and sudo CLI flags onto a library argument struct.
macro_rules! copy_remote_flags {
    ($target:expr, $remote:expr) => {
        $target.remote_dir = $remote.remote_dir;
        $target.otti_server = $remote.otti.otti_server;
        $target.otti_token_file = $remote.otti.otti_token_file;
        $target.otti_actor = $remote.otti.otti_actor;
        $target.no_otti = $remote.otti.no_otti;
        $target.close_on_error = $remote.close_on_error;
        $target.ssh_key = $remote.ssh.ssh_key;
        $target.ssh_options = $remote.ssh.ssh_options;
        $target.sudo = $remote.sudo;
    };
}

/// Builds library apply arguments from parsed CLI values.
fn cli_apply_arguments(
    config: PathBuf,
    selection: SelectionArguments,
    remote: RemoteOttiArguments,
    mode: ApplyModeFlags,
) -> otti_infra::apply::ApplyArguments {
    let SelectionArguments {
        project_host,
        ingress,
        all_workloads,
        exclude_projects,
        scope,
        include_manual,
        changed_files_from_stdin,
        changed_files,
    } = selection;
    let mut arguments = otti_infra::apply::ApplyArguments {
        config,
        projects: project_host.projects,
        hosts: project_host.hosts,
        ingress,
        all_workloads,
        exclude_projects,
        scope,
        diff: mode.diff,
        dry_run: mode.dry_run,
        pull: mode.pull,
        no_pull: mode.no_pull,
        recreate: mode.recreate,
        include_manual,
        changed_files_from_stdin,
        changed_files,
        list_targets: mode.list_targets,
        ..Default::default()
    };
    copy_remote_flags!(arguments, remote);
    arguments
}

/// Builds library teardown arguments from parsed CLI values.
fn cli_teardown_arguments(
    config: PathBuf,
    project_host: ProjectHostArguments,
    data_disposition: String,
    remote: RemoteOttiArguments,
) -> otti_infra::teardown::TeardownArguments {
    let data_disposition = if data_disposition == otti_infra::constant::RETAIN_VALUE {
        otti_infra::teardown::DataDisposition::Retain
    } else {
        otti_infra::teardown::DataDisposition::Purge
    };
    let mut arguments = otti_infra::teardown::TeardownArguments {
        config,
        projects: project_host.projects,
        hosts: project_host.hosts,
        data_disposition: Some(data_disposition),
        ..Default::default()
    };
    copy_remote_flags!(arguments, remote);
    arguments
}

/// Loads one config and resolves its targets for one selection.
fn load_and_resolve_targets(
    config: &Path,
    selection: SelectionArguments,
) -> Result<
    (
        otti_infra::config::Config,
        Vec<otti_infra::topology::Target>,
        Option<PathBuf>,
    ),
    String,
> {
    let loaded = otti_infra::config::load_config(config).map_err(|error| error.0)?;
    let repository_root = get_repository_root(config);
    let target_selection = otti_infra::topology::TargetSelection {
        projects: selection.project_host.projects,
        hosts: selection.project_host.hosts,
        ingress: selection.ingress,
        all_workloads: selection.all_workloads,
        exclude_projects: selection.exclude_projects,
        scope: selection.scope,
        include_manual: selection.include_manual,
        changed_files: selection.changed_files,
        repository_root: repository_root.clone(),
    };
    let targets = otti_infra::topology::resolve_targets(&loaded, &target_selection)
        .map_err(|error| error.0)?;
    Ok((loaded, targets, repository_root))
}

/// Prints resolved targets as pretty JSON, like the Python `--list-targets`.
fn print_target_documents(targets: &[otti_infra::topology::Target]) -> Result<(), String> {
    let documents: Vec<serde_json::Value> = targets
        .iter()
        .map(|target| target.convert_to_json())
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&documents).map_err(|error| error.to_string())?
    );
    Ok(())
}

/// Executes the `list-targets` command and prints its JSON result.
fn run_list_targets(config: &Path, mut selection: SelectionArguments) -> Result<(), String> {
    if selection.changed_files_from_stdin {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut text)
            .map_err(|error| error.to_string())?;
        selection.changed_files.extend(split_changed_lines(&text));
    }
    let (_loaded, targets, _repository_root) = load_and_resolve_targets(config, selection)?;
    print_target_documents(&targets)
}

/// Executes the `apply` command: resolve targets, then diff or apply them.
fn run_apply_command(arguments: otti_infra::apply::ApplyArguments) -> Result<(), String> {
    let stdin_text = match arguments.changed_files_from_stdin {
        true => {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut text)
                .map_err(|error| error.to_string())?;
            Some(text)
        }
        false => None,
    };
    let collect_root = get_repository_root(&arguments.config);
    let changed_files = otti_infra::apply::collect_changed_paths(
        &arguments,
        stdin_text.as_deref(),
        collect_root.as_deref(),
    );
    let selection = SelectionArguments {
        project_host: ProjectHostArguments {
            projects: arguments.projects.clone(),
            hosts: arguments.hosts.clone(),
        },
        ingress: arguments.ingress.clone(),
        all_workloads: arguments.all_workloads,
        exclude_projects: arguments.exclude_projects.clone(),
        scope: arguments.scope.clone(),
        include_manual: arguments.include_manual,
        changed_files,
        changed_files_from_stdin: arguments.changed_files_from_stdin,
    };
    let (loaded, targets, repository_root) =
        load_and_resolve_targets(&arguments.config, selection)?;
    if arguments.list_targets {
        return print_target_documents(&targets);
    }
    if targets.is_empty() {
        println!("{}", otti_infra::constant::OK_NO_TARGETS_MESSAGE);
        return Ok(());
    }
    let root = repository_root.unwrap_or_default();
    let mut transport_factory: Box<otti_infra::apply::TransportFactory<'_>> =
        Box::new(|host: &serde_json::Value| otti_infra::apply::create_transport(host, &arguments));
    if arguments.diff || arguments.dry_run {
        return otti_infra::apply::run_diff(
            &arguments,
            &loaded,
            &targets,
            &root,
            &mut transport_factory,
            None,
        )
        .map_err(|error| error.0);
    }
    otti_infra::apply::run_apply(
        &arguments,
        &loaded,
        &targets,
        &root,
        &mut transport_factory,
        None,
        None,
    )
    .map_err(|error| error.0)
}

/// Executes the `teardown` command: resolve targets, then tear them down.
fn run_teardown_command(arguments: otti_infra::teardown::TeardownArguments) -> Result<(), String> {
    let loaded = otti_infra::config::load_config(&arguments.config).map_err(|error| error.0)?;
    let targets = otti_infra::teardown::resolve_teardown_targets(&loaded, &arguments)
        .map_err(|error| error.0)?;
    if targets.is_empty() {
        println!("{}", otti_infra::constant::OK_NO_TARGETS_MESSAGE);
        return Ok(());
    }
    let apply_arguments = otti_infra::apply::ApplyArguments {
        ssh_key: arguments.ssh_key.clone(),
        ssh_options: arguments.ssh_options.clone(),
        sudo: arguments.sudo,
        ..otti_infra::apply::ApplyArguments::default()
    };
    let mut transport_factory: Box<otti_infra::apply::TransportFactory<'_>> =
        Box::new(|host: &serde_json::Value| {
            otti_infra::apply::create_transport(host, &apply_arguments)
        });
    otti_infra::teardown::run_teardown(&loaded, &targets, &arguments, &mut transport_factory, None)
        .map_err(|error| error.0)
}

/// Executes the `serve` command: resolve settings, build state, serve.
///
/// Token and workflow settings are validated before any repository
/// work, so a misconfigured process fails fast instead of syncing.
fn run_serve_command(arguments: ServeCommandArguments) -> Result<(), String> {
    let write_token = get_serve_token(
        arguments.write_token,
        otti_infra::constant::SERVE_WRITE_TOKEN_ENV,
    );
    if write_token.is_empty() {
        return Err(otti_infra::constant::SERVE_WRITE_TOKEN_REQUIRED_MESSAGE.to_string());
    }
    let dispatcher = build_serve_dispatcher(
        &arguments.workflow,
        arguments.workflow_base_url,
        arguments.workflow_repository,
        get_serve_token(
            arguments.workflow_token,
            otti_infra::constant::SERVE_WORKFLOW_TOKEN_ENV,
        ),
    )?;
    let state = otti_infra::serve::build_serve_state(
        otti_infra::serve::ServeArguments {
            bind_address: arguments.bind_address,
            read_token: get_serve_token(
                arguments.read_token,
                otti_infra::constant::SERVE_READ_TOKEN_ENV,
            ),
            write_token,
            state_directory: arguments.state_directory,
            repository_directory: arguments.repository_directory,
            remote_url: arguments.remote_url,
            reference: arguments.reference,
            otti_server: get_serve_otti_server(arguments.otti_server),
            otti_read_token: get_serve_token(
                arguments.otti_read_token,
                otti_infra::constant::OTTI_READ_TOKEN_ENV,
            ),
            workflow: arguments.workflow,
            poll_interval_seconds: arguments.poll_interval_seconds,
            drift_watch_interval_seconds: arguments.drift_watch_interval_seconds,
        },
        dispatcher,
    )
    .map_err(|error| error.0)?;
    otti_infra::serve::run_server(state).map_err(|error| error.0)
}

/// Returns one serve token from its flag value or its environment variable.
fn get_serve_token(value: Option<String>, environment_name: &str) -> String {
    match value {
        Some(token) => token,
        None => std::env::var(environment_name)
            .unwrap_or_default()
            .trim()
            .to_string(),
    }
}

/// Returns the configured Otti server, trimmed of trailing slashes.
fn get_serve_otti_server(value: Option<String>) -> Option<String> {
    let configured = match value {
        Some(server) => server,
        None => std::env::var(otti_infra::constant::OTTI_SERVER_ENV).unwrap_or_default(),
    };
    let trimmed = configured
        .trim()
        .trim_end_matches(otti_infra::constant::PATH_SEPARATOR);
    match trimmed.is_empty() {
        true => None,
        false => Some(trimmed.to_string()),
    }
}

/// Builds the workflow dispatcher of a configured workflow name.
///
/// Without a workflow name there is no dispatcher and applies fail
/// closed at dispatch time; with one, every dispatcher setting must
/// be present before the service starts.
fn build_serve_dispatcher(
    workflow: &Option<String>,
    base_url: Option<String>,
    repository: Option<String>,
    token: String,
) -> Result<
    Option<std::sync::Arc<dyn otti_infra::workflow::WorkflowDispatcher + Send + Sync>>,
    String,
> {
    match workflow {
        None => Ok(None),
        Some(_name) => match (base_url, repository) {
            (Some(base_url), Some(repository))
                if !base_url.trim().is_empty()
                    && !repository.trim().is_empty()
                    && !token.trim().is_empty() =>
            {
                Ok(Some(
                    std::sync::Arc::new(otti_infra::workflow::HttpWorkflowDispatcher::new(
                        base_url,
                        repository,
                        token,
                        Box::new(otti_infra::http::UreqHttpRequester),
                    ))
                        as std::sync::Arc<
                            dyn otti_infra::workflow::WorkflowDispatcher + Send + Sync,
                        >,
                ))
            }
            _ => Err(otti_infra::constant::SERVE_WORKFLOW_CONFIGURATION_MESSAGE.to_string()),
        },
    }
}

/// Prints the validate-only success line of the Python engine.
fn print_validated_message(config: &Path) {
    println!("ok: validated {}", get_normalized_display_path(config));
}

/// Returns the `pathlib.Path` spelling of one CLI path for display.
///
/// Rebuilding from components drops `.` segments and trailing separators,
/// matching what Python prints for the same command-line paths.
fn get_normalized_display_path(path: &Path) -> String {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::RootDir => normalized.push(otti_infra::constant::PATH_SEPARATOR),
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::ParentDir => normalized.push(Component::ParentDir.as_os_str()),
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        otti_infra::constant::DOT.to_string()
    } else {
        normalized.display().to_string()
    }
}

/// Executes the `render` command: validate-only, in-memory, or writing outputs.
fn run_render(config: &Path, out: Option<PathBuf>, validate: bool) -> Result<(), String> {
    let loaded = otti_infra::config::load_config(config).map_err(|error| error.0)?;
    if validate && out.is_none() {
        print_validated_message(config);
        return Ok(());
    }
    let repository_root = get_repository_root(config).unwrap_or_default();
    let outputs = otti_infra::render_emitters::render_all(&loaded, &repository_root)
        .map_err(|error| error.to_string())?;
    if let Some(out_directory) = out {
        let written = otti_infra::render_emitters::write_outputs(&outputs, &out_directory)
            .map_err(|error| error.0)?;
        for relative_path in written {
            let path = out_directory.join(&relative_path);
            println!(
                "{}",
                otti_infra::constant::WROTE_OUTPUT_FORMAT
                    .replace("{path}", &get_normalized_display_path(&path))
            );
        }
    }
    Ok(())
}

/// Splits changed-path stdin text on the Python engine's line boundaries.
///
/// Python `splitlines` also breaks on a bare carriage return, which Rust
/// `str::lines` misses; the empty pieces a `\r\n` pair yields are filtered
/// out during changed-path normalization.
fn split_changed_lines(text: &str) -> Vec<String> {
    text.split(|character: char| {
        otti_infra::constant::CHANGED_PATH_LINE_BREAKS.contains(&character)
    })
    .map(str::to_string)
    .collect()
}

/// Returns the repository root that changed paths are relative to.
///
/// A bare relative config directory such as `config` has an empty parent,
/// which names the working directory the paths were given from.
fn get_repository_root(config: &Path) -> Option<PathBuf> {
    match config.parent() {
        Some(parent) if parent.as_os_str().is_empty() => std::env::current_dir().ok(),
        Some(parent) => Some(parent.to_path_buf()),
        None => None,
    }
}
