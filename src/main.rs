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
        #[arg(long = "project")]
        projects: Vec<String>,
        /// Host id or alias limiting the targets (repeatable).
        #[arg(long = "host")]
        hosts: Vec<String>,
        /// Ingress group to deploy (`routing`, `edge` or `all`).
        #[arg(long)]
        ingress: Option<String>,
        /// Select every pipeline workload.
        #[arg(long)]
        all_workloads: bool,
        /// Exclude workload projects from the selection (repeatable).
        #[arg(long = "exclude-project")]
        exclude_projects: Vec<String>,
        /// Limit to one scope (`workloads` or `ingress`).
        #[arg(long)]
        scope: Option<String>,
        /// Allow an explicitly named `manual` workload.
        #[arg(long)]
        include_manual: bool,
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
        } => {
            let loaded = otti_infra::config::load_config(&config).map_err(|error| error.0)?;
            let selection = otti_infra::topology::TargetSelection {
                projects,
                hosts,
                ingress,
                all_workloads,
                exclude_projects,
                scope,
                include_manual,
                changed_files: Vec::new(),
                repository_root: None,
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
