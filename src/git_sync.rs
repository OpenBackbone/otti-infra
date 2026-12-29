//! Git synchronization of the instance repository the service operates on.
//!
//! The service clones and fetches the configured remote through the shared
//! process-runner trait, resolves references to commit ids, and checks
//! references out into scratch directories for config loads.

use crate::apply::get_strerror_text;
use crate::bundle::strip_python_whitespace;
use crate::constant as keys;
use crate::error::GitSyncError;
use crate::render_emitters::build_templated_text;
use crate::ssh_transport::{ProcessCommand, ProcessOutput, ProcessRunner};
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
        runner: Box<dyn ProcessRunner + Send>,
        repository_directory: PathBuf,
        remote_url: String,
    ) -> Self {
        Self {
            runner,
            repository_directory,
            remote_url,
        }
    }

    /// Clones the remote when the checkout is missing, then fetches it.
    pub fn ensure_repository(&self) -> Result<(), GitSyncError> {
        match self
            .repository_directory
            .join(keys::GIT_REPOSITORY_MARKER)
            .exists()
        {
            true => {}
            false => self.clone_repository()?,
        }
        self.fetch()
    }

    /// Fetches every ref from the remote into the local checkout.
    pub fn fetch(&self) -> Result<(), GitSyncError> {
        self.run_git_checked(
            self.build_repository_arguments(vec![
                keys::GIT_FETCH_ARG.to_string(),
                keys::GIT_PRUNE_FLAG.to_string(),
                keys::GIT_DEFAULT_REMOTE.to_string(),
            ]),
            None,
            keys::GIT_SYNC_TIMEOUT_SECONDS,
            |detail| build_fetch_error(&self.repository_directory, detail),
        )?;
        Ok(())
    }

    /// Resolves one reference or revision expression to a commit id.
    ///
    /// A plain name resolves against the fetched remote-tracking ref
    /// first, so a branch served by the service tracks the remote tip
    /// after a fetch; any other expression resolves as given.
    pub fn resolve_reference(&self, reference: &str) -> Result<String, GitSyncError> {
        self.validate_reference(reference)?;
        let remote_target = format!(
            "{}{}{}{}",
            keys::GIT_DEFAULT_REMOTE,
            keys::PATH_SEPARATOR,
            reference,
            keys::GIT_COMMIT_SUFFIX
        );
        match self.resolve_target(&remote_target, reference) {
            Ok(sha) => Ok(sha),
            Err(_remote_error) => {
                let target = format!("{}{}", reference, keys::GIT_COMMIT_SUFFIX);
                self.resolve_target(&target, reference)
            }
        }
    }

    /// Resolves one rev-parse target to its trimmed commit id output.
    fn resolve_target(&self, target: &str, reference: &str) -> Result<String, GitSyncError> {
        let output = self.run_git_checked(
            self.build_repository_arguments(vec![
                keys::GIT_REV_PARSE_ARG.to_string(),
                keys::GIT_VERIFY_FLAG.to_string(),
                target.to_string(),
            ]),
            None,
            keys::GIT_SYNC_TIMEOUT_SECONDS,
            |detail| build_resolve_error(reference, detail),
        )?;
        Ok(strip_python_whitespace(&String::from_utf8_lossy(&output.stdout)).to_string())
    }

    /// Checks one reference out into a destination directory.
    ///
    /// Returns the commit id the reference resolved to. An existing
    /// destination is removed first, so checking out one commit twice
    /// leaves one clean worktree.
    pub fn checkout_reference(
        &self,
        reference: &str,
        destination: &Path,
    ) -> Result<String, GitSyncError> {
        let sha = self.resolve_reference(reference)?;
        let destination = get_absolute_path(destination)?;
        self.prepare_checkout_destination(&destination)?;
        self.create_parent_directory(&destination)?;
        let target = destination.display().to_string();
        self.run_git_checked(
            self.build_repository_arguments(vec![
                keys::GIT_WORKTREE_ARG.to_string(),
                keys::GIT_ADD_ARG.to_string(),
                keys::GIT_DETACH_FLAG.to_string(),
                target,
                sha.clone(),
            ]),
            None,
            keys::GIT_SYNC_TIMEOUT_SECONDS,
            |detail| build_checkout_error(reference, detail),
        )?;
        Ok(sha)
    }

    /// Clones the configured remote into the repository directory.
    fn clone_repository(&self) -> Result<(), GitSyncError> {
        if let Some(parent) = self.repository_directory.parent() {
            match parent.as_os_str().is_empty() {
                true => {}
                false => std::fs::create_dir_all(parent)
                    .map_err(|error| build_prepare_error(parent, &get_strerror_text(&error)))?,
            }
        }
        self.run_git_checked(
            vec![
                keys::GIT_PROGRAM.to_string(),
                keys::GIT_CLONE_ARG.to_string(),
                self.remote_url.clone(),
                self.repository_directory.display().to_string(),
            ],
            None,
            keys::GIT_CLONE_TIMEOUT_SECONDS,
            |detail| build_clone_error(&self.repository_directory, detail),
        )?;
        Ok(())
    }

    /// Removes one existing checkout destination before it is recreated.
    fn prepare_checkout_destination(&self, destination: &Path) -> Result<(), GitSyncError> {
        if self.remove_checkout_destination(destination)? {
            self.prune_worktree_metadata();
        }
        Ok(())
    }

    /// Prunes stale git worktree registrations after checkout removals.
    fn prune_worktree_metadata(&self) {
        self.run_git_best_effort(vec![
            keys::GIT_WORKTREE_ARG.to_string(),
            keys::GIT_PRUNE_ARG.to_string(),
        ]);
    }

    /// Removes one checkout directory and its git worktree registration.
    ///
    /// Returns whether an existing destination was removed.
    fn remove_checkout_destination(&self, destination: &Path) -> Result<bool, GitSyncError> {
        let metadata = match destination.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(build_prepare_error(destination, &get_strerror_text(&error))),
        };
        self.run_git_best_effort(vec![
            keys::GIT_WORKTREE_ARG.to_string(),
            keys::GIT_REMOVE_ARG.to_string(),
            keys::GIT_FORCE_FLAG.to_string(),
            destination.display().to_string(),
        ]);
        let removal = match metadata.file_type().is_dir() {
            true => std::fs::remove_dir_all(destination),
            false => std::fs::remove_file(destination),
        };
        match removal {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(build_prepare_error(destination, &get_strerror_text(&error))),
        }
        Ok(true)
    }

    /// Removes stale commit-named checkout directories not in the keep list.
    ///
    /// Only directories named as full git commit ids are candidates, so
    /// unrelated files and directories under the checkout root survive.
    /// Stale worktree registrations are pruned once after the removals so
    /// the repository metadata does not retain deleted checkouts.
    pub fn prune_checkouts(
        &self,
        checkouts_directory: &Path,
        keep_names: &[String],
    ) -> Result<(), GitSyncError> {
        let entries = match std::fs::read_dir(checkouts_directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(build_prepare_error(
                    checkouts_directory,
                    &get_strerror_text(&error),
                ));
            }
        };
        let mut removed_any = false;
        for entry in entries {
            let entry = entry.map_err(|error| {
                build_prepare_error(checkouts_directory, &get_strerror_text(&error))
            })?;
            let name = entry.file_name();
            let keep_entry = name
                .to_str()
                .is_some_and(|text| keep_names.iter().any(|keep| keep == text));
            if keep_entry || !is_commit_checkout_entry(&entry)? {
                continue;
            }
            removed_any = self.remove_checkout_destination(&entry.path())? || removed_any;
        }
        if removed_any {
            self.prune_worktree_metadata();
        }
        Ok(())
    }

    /// Creates the parent directory of one checkout destination.
    fn create_parent_directory(&self, destination: &Path) -> Result<(), GitSyncError> {
        match destination.parent() {
            Some(parent) => match parent.as_os_str().is_empty() {
                true => Ok(()),
                false => std::fs::create_dir_all(parent)
                    .map_err(|error| build_prepare_error(parent, &get_strerror_text(&error))),
            },
            None => Ok(()),
        }
    }

    /// Rejects references a git invocation could read as options.
    fn validate_reference(&self, reference: &str) -> Result<(), GitSyncError> {
        match reference.is_empty() || reference.starts_with(keys::NEGATIVE_SIGN) {
            true => Err(GitSyncError::new(build_templated_text(
                keys::GIT_SYNC_INVALID_REFERENCE_MESSAGE,
                &[(keys::REFERENCE_PLACEHOLDER, reference)],
            ))),
            false => Ok(()),
        }
    }

    /// Builds one git argument list run against the local checkout.
    fn build_repository_arguments(&self, tail: Vec<String>) -> Vec<String> {
        self.build_directory_arguments(&self.repository_directory.clone(), tail)
    }

    /// Builds one git argument list run against one directory.
    fn build_directory_arguments(&self, directory: &Path, tail: Vec<String>) -> Vec<String> {
        let mut arguments = Vec::with_capacity(tail.len() + 3);
        arguments.push(keys::GIT_PROGRAM.to_string());
        arguments.push(keys::GIT_CWD_ARG.to_string());
        arguments.push(directory.display().to_string());
        arguments.extend(tail);
        arguments
    }

    /// Runs one checked git command inside the local checkout.
    ///
    /// Runner failures and non-zero exits become the error the given
    /// builder formats from the failure detail.
    fn run_git_checked(
        &self,
        arguments: Vec<String>,
        working_directory: Option<PathBuf>,
        timeout_seconds: u64,
        build_error: impl Fn(&str) -> GitSyncError,
    ) -> Result<ProcessOutput, GitSyncError> {
        match self.run_git(arguments, working_directory, timeout_seconds) {
            Ok(output) => match output.returncode {
                0 => Ok(output),
                _ => Err(build_error(&get_output_detail(&output))),
            },
            Err(detail) => Err(build_error(&detail)),
        }
    }

    /// Returns whether one checkout sits cleanly at one commit.
    ///
    /// A checkout is reused only when its HEAD is the requested commit
    /// and its working tree is clean; anything else is replaced.
    pub fn is_checkout_at(&self, directory: &Path, sha: &str) -> bool {
        let head = self.run_git_checked(
            self.build_directory_arguments(
                directory,
                vec![
                    keys::GIT_REV_PARSE_ARG.to_string(),
                    keys::GIT_HEAD_ARG.to_string(),
                ],
            ),
            None,
            keys::GIT_SYNC_TIMEOUT_SECONDS,
            |detail| build_resolve_error(sha, detail),
        );
        let status = self.run_git_checked(
            self.build_directory_arguments(
                directory,
                vec![
                    keys::GIT_STATUS_ARG.to_string(),
                    keys::GIT_PORCELAIN_FLAG.to_string(),
                ],
            ),
            None,
            keys::GIT_SYNC_TIMEOUT_SECONDS,
            |detail| build_resolve_error(sha, detail),
        );
        match (head, status) {
            (Ok(head_output), Ok(status_output)) => {
                let head_owned = String::from_utf8_lossy(&head_output.stdout).into_owned();
                let head_text = strip_python_whitespace(&head_owned);
                let status_owned = String::from_utf8_lossy(&status_output.stdout).into_owned();
                let status_text = strip_python_whitespace(&status_owned);
                head_text == sha && status_text.is_empty()
            }
            _ => false,
        }
    }

    /// Runs one git command whose outcome the caller does not require.
    fn run_git_best_effort(&self, arguments: Vec<String>) {
        let _ = self.run_git(
            self.build_repository_arguments(arguments),
            None,
            keys::GIT_SYNC_TIMEOUT_SECONDS,
        );
    }

    /// Runs one git command and returns its captured output.
    fn run_git(
        &self,
        arguments: Vec<String>,
        working_directory: Option<PathBuf>,
        timeout_seconds: u64,
    ) -> Result<ProcessOutput, String> {
        let command = ProcessCommand {
            argv: arguments,
            stdin_bytes: None,
            working_directory,
            timeout_seconds: Some(timeout_seconds),
        };
        self.runner.run_command(&command).map_err(|error| error.0)
    }
}

/// Returns whether one checkout root entry is a commit-named directory.
fn is_commit_checkout_entry(entry: &std::fs::DirEntry) -> Result<bool, GitSyncError> {
    let name = entry.file_name();
    let Some(name_text) = name.to_str() else {
        return Ok(false);
    };
    if !is_commit_id_name(name_text) {
        return Ok(false);
    }
    match entry.file_type() {
        Ok(file_type) => Ok(file_type.is_dir()),
        Err(error) => Err(build_prepare_error(
            &entry.path(),
            &get_strerror_text(&error),
        )),
    }
}

/// Returns whether one name is a full lowercase git commit id.
fn is_commit_id_name(name: &str) -> bool {
    name.len() == keys::GIT_COMMIT_ID_LENGTH
        && name
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Returns the absolute form of one path.
///
/// Checkout destinations must be absolute so filesystem operations
/// (relative to the process directory) and `git -C` operations
/// (relative to the repository directory) cannot diverge; a path
/// that cannot be made absolute fails before anything is removed.
fn get_absolute_path(path: &Path) -> Result<PathBuf, GitSyncError> {
    std::path::absolute(path).map_err(|error| build_prepare_error(path, &get_strerror_text(&error)))
}

/// Returns the failure detail of one git output.
fn get_output_detail(output: &ProcessOutput) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let detail = strip_python_whitespace(&stderr).to_string();
    match detail.is_empty() {
        true => strip_python_whitespace(&String::from_utf8_lossy(&output.stdout)).to_string(),
        false => detail,
    }
}

/// Builds the error of a failed clone of one repository.
fn build_clone_error(path: &Path, detail: &str) -> GitSyncError {
    build_path_detail_error(keys::GIT_SYNC_CLONE_FAILED_MESSAGE, path, detail)
}

/// Builds the error of a failed fetch of one repository.
fn build_fetch_error(path: &Path, detail: &str) -> GitSyncError {
    build_path_detail_error(keys::GIT_SYNC_FETCH_FAILED_MESSAGE, path, detail)
}

/// Builds the error of a failed checkout preparation.
fn build_prepare_error(path: &Path, detail: &str) -> GitSyncError {
    build_path_detail_error(keys::GIT_SYNC_PREPARE_FAILED_MESSAGE, path, detail)
}

/// Builds one path-and-detail git sync error from its template.
fn build_path_detail_error(template: &str, path: &Path, detail: &str) -> GitSyncError {
    GitSyncError::new(build_templated_text(
        template,
        &[
            (keys::PATH_PLACEHOLDER, &path.display().to_string()),
            (keys::DETAIL_PLACEHOLDER, detail),
        ],
    ))
}

/// Builds the error of a failed reference resolution.
fn build_resolve_error(reference: &str, detail: &str) -> GitSyncError {
    build_reference_detail_error(keys::GIT_SYNC_RESOLVE_FAILED_MESSAGE, reference, detail)
}

/// Builds the error of a failed reference checkout.
fn build_checkout_error(reference: &str, detail: &str) -> GitSyncError {
    build_reference_detail_error(keys::GIT_SYNC_CHECKOUT_FAILED_MESSAGE, reference, detail)
}

/// Builds one reference-and-detail git sync error from its template.
fn build_reference_detail_error(template: &str, reference: &str, detail: &str) -> GitSyncError {
    GitSyncError::new(build_templated_text(
        template,
        &[
            (keys::REFERENCE_PLACEHOLDER, reference),
            (keys::DETAIL_PLACEHOLDER, detail),
        ],
    ))
}
