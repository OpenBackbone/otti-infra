//! Parses arguments, calls the library, and maps errors to exit codes.

use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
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
        #[arg(long = otti_infra::constant::INGRESS_FLAG, value_parser = clap::builder::PossibleValuesParser::new([otti_infra::constant::INGRESS_GROUP_ROUTING, otti_infra::constant::INGRESS_GROUP_EDGE, otti_infra::constant::INGRESS_GROUP_ALL]), value_name = otti_infra::constant::GROUP_VALUE_NAME)]
        ingress: Option<String>,
        /// Select every pipeline workload.
        #[arg(long = otti_infra::constant::ALL_WORKLOADS_FLAG)]
        all_workloads: bool,
        /// Exclude workload projects from the selection (repeatable).
        #[arg(long = otti_infra::constant::EXCLUDE_PROJECT_FLAG, num_args = 1.., value_name = otti_infra::constant::NAME_VALUE_NAME)]
        exclude_projects: Vec<String>,
        /// Limit to one scope (`workloads` or `ingress`).
        #[arg(long = otti_infra::constant::SCOPE_FLAG, value_parser = clap::builder::PossibleValuesParser::new([otti_infra::constant::SCOPE_WORKLOADS, otti_infra::constant::SCOPE_INGRESS]))]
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
            println!("ok: validated {}", config.display());
            Ok(())
        }
        Command::ListTargets {
            config,
            projects,
            hosts,
            ingress,
            all_workloads,
            exclude_projects,
            scope,
            include_manual,
            mut changed_files,
            changed_files_from_stdin,
        } => {
            let loaded = otti_infra::config::load_config(&config).map_err(|error| error.0)?;
            if changed_files_from_stdin {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut text)
                    .map_err(|error| error.to_string())?;
                changed_files.extend(split_changed_lines(&text));
            }
            let repository_root = get_repository_root(&config);
            let selection = otti_infra::topology::TargetSelection {
                projects,
                hosts,
                ingress,
                all_workloads,
                exclude_projects,
                scope,
                include_manual,
                changed_files,
                repository_root,
            };
            let targets = otti_infra::topology::resolve_targets(&loaded, &selection)
                .map_err(|error| error.0)?;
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
    }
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
