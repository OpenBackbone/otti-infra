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
        /// Close an open Otti change when apply fails.
        #[arg(long = otti_infra::constant::CLOSE_ON_ERROR_FLAG)]
        close_on_error: bool,
        /// SSH private key path overriding the host config.
        #[arg(long = otti_infra::constant::SSH_KEY_FLAG)]
        ssh_key: Option<String>,
        /// Extra ssh `-o` options (repeatable).
        #[arg(long = otti_infra::constant::SSH_OPTION_CLI_FLAG, num_args = 1.., value_name = otti_infra::constant::OPT_VALUE_NAME)]
        ssh_options: Vec<String>,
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
        /// Close an open Otti change when teardown fails.
        #[arg(long = otti_infra::constant::CLOSE_ON_ERROR_FLAG)]
        close_on_error: bool,
        /// SSH private key path overriding the host config.
        #[arg(long = otti_infra::constant::SSH_KEY_FLAG)]
        ssh_key: Option<String>,
        /// Extra ssh `-o` options (repeatable).
        #[arg(long = otti_infra::constant::SSH_OPTION_CLI_FLAG, num_args = 1.., value_name = otti_infra::constant::OPT_VALUE_NAME)]
        ssh_options: Vec<String>,
        /// Force sudo docker for non-root remote teardowns.
        #[arg(long = otti_infra::constant::SUDO_FLAG)]
        sudo: bool,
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
            otti_server,
            otti_token_file,
            otti_actor,
            no_otti,
            close_on_error,
            ssh_key,
            ssh_options,
            sudo,
            list_targets,
        } => {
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
            let ProjectHostArguments { projects, hosts } = project_host;
            run_apply_command(otti_infra::apply::ApplyArguments {
                config,
                projects,
                hosts,
                ingress,
                all_workloads,
                exclude_projects,
                scope,
                remote_dir,
                diff,
                dry_run,
                pull,
                no_pull,
                recreate,
                otti_server,
                otti_token_file,
                otti_actor,
                no_otti,
                close_on_error,
                ssh_key,
                ssh_options,
                sudo,
                include_manual,
                changed_files_from_stdin,
                changed_files,
                list_targets,
            })
        }
        Command::Teardown {
            config,
            project_host,
            data_disposition,
            remote_dir,
            otti_server,
            otti_token_file,
            otti_actor,
            no_otti,
            close_on_error,
            ssh_key,
            ssh_options,
            sudo,
        } => run_teardown_command(otti_infra::teardown::TeardownArguments {
            config,
            projects: project_host.projects,
            hosts: project_host.hosts,
            remote_dir,
            data_disposition: Some(match data_disposition.as_str() {
                value if value == otti_infra::constant::RETAIN_VALUE => {
                    otti_infra::teardown::DataDisposition::Retain
                }
                _ => otti_infra::teardown::DataDisposition::Purge,
            }),
            otti_server,
            otti_token_file,
            otti_actor,
            no_otti,
            close_on_error,
            ssh_key,
            ssh_options,
            sudo,
        }),
    }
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
