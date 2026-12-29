//! Git synchronization of the instance repository the service operates on.
//!
//! The service clones and fetches the configured remote through the shared
//! process-runner trait, resolves references to commit ids, and checks
//! references out into scratch directories for config loads.

use crate::error::GitSyncError;
use crate::ssh_transport::ProcessRunner;
use std::path::{Path, PathBuf};

/// One synchronized checkout of the instance repository.
pub struct GitSync {
    /// Runner spawning the local `git` processes.
    pub runner: Box<dyn ProcessRunner + Send>,
    /// Directory holding the bare working checkout.
    pub repository_directory: PathBuf,
    /// Remote url the repository is cloned from and fetched from.
    pub remote_url: String,
}

impl GitSync {
    /// Builds one synchronizer over an owned process runner.
    pub fn new(
        _runner: Box<dyn ProcessRunner + Send>,
        _repository_directory: PathBuf,
        _remote_url: String,
    ) -> Self {
        todo!("git sync construction")
    }

    /// Clones the remote when the checkout is missing, then fetches it.
    pub fn ensure_repository(&self) -> Result<(), GitSyncError> {
        todo!("git sync ensure")
    }

    /// Fetches every ref from the remote into the local checkout.
    pub fn fetch(&self) -> Result<(), GitSyncError> {
        todo!("git sync fetch")
    }

    /// Resolves one reference or revision expression to a commit id.
    pub fn resolve_reference(&self, _reference: &str) -> Result<String, GitSyncError> {
        todo!("git ref resolve")
    }

    /// Checks one reference out into a destination directory.
    ///
    /// Returns the commit id the reference resolved to.
    pub fn checkout_reference(
        &self,
        _reference: &str,
        _destination: &Path,
    ) -> Result<String, GitSyncError> {
        todo!("git ref checkout")
    }
}
