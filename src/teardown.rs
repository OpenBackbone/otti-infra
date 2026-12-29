//! First-class workload teardown with an explicit data disposition.
//!
//! New behavior from the Phase 1 design (no Python-engine equivalent):
//! removing a workload stops its containers, deletes its bundle directory
//! with symlink guards, and retains or purges its data directory only as
//! the operator's explicit `data_disposition` says.

use crate::apply::{OttiClientFactory, TransportFactory};
use crate::config::Config;
use crate::constant as keys;
use crate::error::ApplyError;
use crate::ssh_transport::RemoteTransport;
use crate::topology::Target;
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
pub fn resolve_teardown_targets(
    config: &Config,
    arguments: &TeardownArguments,
) -> Result<Vec<Target>, ApplyError> {
    let _ = (config, arguments);
    todo!()
}

/// Builds the remote script tearing down one target on its host.
pub fn build_teardown_script(
    transport: &dyn RemoteTransport,
    remote_dir: &str,
    target: &Target,
    disposition: &DataDisposition,
) -> String {
    let _ = (transport, remote_dir, target, disposition);
    todo!()
}

/// Tears down one target: compose down, then guarded directory removal.
pub fn teardown_target(
    transport: &dyn RemoteTransport,
    arguments: &TeardownArguments,
    target: &Target,
) -> Result<(), ApplyError> {
    let _ = (transport, arguments, target);
    todo!()
}

/// Tears down all targets inside one Otti change.
pub fn run_teardown(
    config: &Config,
    targets: &[Target],
    arguments: &TeardownArguments,
    transport_factory: &mut TransportFactory<'_>,
    otti_client_factory: Option<&mut OttiClientFactory<'_>>,
) -> Result<(), ApplyError> {
    let _ = (
        config,
        targets,
        arguments,
        transport_factory,
        otti_client_factory,
    );
    todo!()
}
