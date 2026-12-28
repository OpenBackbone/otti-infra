//! Parses arguments, calls the library, and maps errors to exit codes.

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

/// Declared-infra engine CLI, flag-compatible subset of the Python tools.
#[derive(Debug, Parser)]
#[command(name = "otti-infra")]
struct Arguments {
    /// The command to run.
    #[command(subcommand)]
    command: Command,
}

/// The supported engine commands.
#[derive(Debug, Subcommand)]
enum Command {
    /// Validate one instance config directory and exit.
    Validate {
        /// Instance config directory (`instance.yaml`, `hosts.yaml`, ...).
        #[arg(long)]
        config: PathBuf,
    },
    /// Print resolved deployment targets as JSON without touching hosts.
    ListTargets {
        /// Instance config directory (`instance.yaml`, `hosts.yaml`, ...).
        #[arg(long)]
        config: PathBuf,
        /// Workload project names to deploy (repeatable).
        #[arg(long = "project", num_args = 1.., value_name = "NAME")]
        projects: Vec<String>,
        /// Host id or alias limiting the targets (repeatable).
        #[arg(long = "host", num_args = 1.., value_name = "HOST")]
        hosts: Vec<String>,
        /// Ingress group to deploy (`routing`, `edge` or `all`).
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new([otti_infra::constant::INGRESS_GROUP_ROUTING, otti_infra::constant::INGRESS_GROUP_EDGE, otti_infra::constant::INGRESS_GROUP_ALL]), value_name = "GROUP")]
        ingress: Option<String>,
        /// Select every pipeline workload.
        #[arg(long)]
        all_workloads: bool,
        /// Exclude workload projects from the selection (repeatable).
        #[arg(long = "exclude-project", num_args = 1.., value_name = "NAME")]
        exclude_projects: Vec<String>,
        /// Limit to one scope (`workloads` or `ingress`).
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new([otti_infra::constant::SCOPE_WORKLOADS, otti_infra::constant::SCOPE_INGRESS]))]
        scope: Option<String>,
        /// Allow an explicitly named `manual` workload.
        #[arg(long)]
        include_manual: bool,
        /// Map changed repository paths to deploy targets (repeatable).
        #[arg(long = "changed-file", num_args = 1.., value_name = "PATH")]
        changed_files: Vec<String>,
        /// Read changed repository paths, one per line, from stdin.
        #[arg(long)]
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
                changed_files.extend(text.lines().map(str::to_string));
            }
            let repository_root = config
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(|parent| parent.to_path_buf());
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
