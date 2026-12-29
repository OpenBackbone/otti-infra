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
        /// Workload project names to deploy (repeatable).
        #[arg(long = otti_infra::constant::PROJECT_FLAG, num_args = 1.., value_name = otti_infra::constant::NAME_VALUE_NAME)]
        projects: Vec<String>,
        /// Host id or alias limiting the targets (repeatable).
        #[arg(long = otti_infra::constant::HOST_FLAG, num_args = 1.., value_name = otti_infra::constant::HOST_VALUE_NAME)]
        hosts: Vec<String>,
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
        Command::ListTargets {
            config,
            projects,
            hosts,
            ingress,
            all_workloads,
            exclude_projects,
            scope,
            include_manual,
            changed_files,
            changed_files_from_stdin,
        } => run_list_targets(ListTargetsArguments {
            config: &config,
            projects,
            hosts,
            ingress,
            all_workloads,
            exclude_projects,
            scope,
            include_manual,
            changed_files,
            changed_files_from_stdin,
        }),
    }
}
/// Arguments of the `list-targets` command after parsing.
struct ListTargetsArguments<'a> {
    /// Instance config directory.
    config: &'a Path,
    /// Workload project names to deploy.
    projects: Vec<String>,
    /// Host id or alias limiting the targets.
    hosts: Vec<String>,
    /// Ingress group to deploy.
    ingress: Option<String>,
    /// Select every pipeline workload.
    all_workloads: bool,
    /// Exclude workload projects from the selection.
    exclude_projects: Vec<String>,
    /// Limit to one scope.
    scope: Option<String>,
    /// Allow an explicitly named `manual` workload.
    include_manual: bool,
    /// Map changed repository paths to deploy targets.
    changed_files: Vec<String>,
    /// Read changed repository paths from stdin.
    changed_files_from_stdin: bool,
}

/// Executes the `list-targets` command and prints its JSON result.
fn run_list_targets(arguments: ListTargetsArguments<'_>) -> Result<(), String> {
    let loaded = otti_infra::config::load_config(arguments.config).map_err(|error| error.0)?;
    let mut changed_files = arguments.changed_files;
    if arguments.changed_files_from_stdin {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut text)
            .map_err(|error| error.to_string())?;
        changed_files.extend(split_changed_lines(&text));
    }
    let repository_root = get_repository_root(arguments.config);
    let selection = otti_infra::topology::TargetSelection {
        projects: arguments.projects,
        hosts: arguments.hosts,
        ingress: arguments.ingress,
        all_workloads: arguments.all_workloads,
        exclude_projects: arguments.exclude_projects,
        scope: arguments.scope,
        include_manual: arguments.include_manual,
        changed_files,
        repository_root,
    };
    let targets =
        otti_infra::topology::resolve_targets(&loaded, &selection).map_err(|error| error.0)?;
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
