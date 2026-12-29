//! Git synchronization through the public API, fake and real repositories.

use crate::common;
use crate::common::constant as test_keys;
use otti_infra::constant as keys;
use otti_infra::error::GitSyncError;
use otti_infra::git_sync::GitSync;
use otti_infra::ssh_transport::{ProcessOutput, SystemProcessRunner};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Builds one synchronizer over a fake runner holding the given outputs.
fn build_fake_sync(
    directory: &Path,
    outputs: Vec<Result<ProcessOutput, String>>,
) -> (GitSync, Arc<Mutex<common::FakeProcessState>>) {
    let (runner, state) = common::build_fake_process_runner(outputs);
    let sync = GitSync::new(
        Box::new(runner),
        directory.to_path_buf(),
        test_keys::GIT_SYNC_TEST_REMOTE_URL.to_string(),
    );
    (sync, state)
}

/// Builds one synchronizer over fake outputs, dropping the recorder.
fn build_sync_with_outputs(
    directory: &Path,
    outputs: Vec<Result<ProcessOutput, String>>,
) -> GitSync {
    let (sync, _state) = build_fake_sync(directory, outputs);
    sync
}

/// Asserts one git sync error names its summary and its detail.
fn assert_error_names(error: &GitSyncError, summary: &str, detail: &str) {
    assert!(error.0.contains(summary), "summary reported: {}", error.0);
    assert!(error.0.contains(detail), "detail named: {}", error.0);
}

/// Builds one successful fake git output.
fn build_ok_output() -> Result<ProcessOutput, String> {
    Ok(common::build_process_output(0, b"", b""))
}

/// Builds one failed fake git output with the given stderr text.
fn build_failed_output(stderr: &[u8]) -> Result<ProcessOutput, String> {
    Ok(common::build_process_output(1, b"", stderr))
}

/// Asserts one recorded command's arguments and timeout.
fn assert_command(
    state: &common::FakeProcessState,
    index: usize,
    expected_arguments: &[String],
    timeout_seconds: u64,
) {
    let command = &state.commands[index];
    assert_eq!(command.argv, expected_arguments);
    assert_eq!(command.timeout_seconds, Some(timeout_seconds));
}

/// Builds the repository arguments of one git invocation in a directory.
fn build_expected_arguments(directory: &Path, tail: &[&str]) -> Vec<String> {
    let mut arguments = vec![
        keys::GIT_PROGRAM.to_string(),
        keys::GIT_CWD_ARG.to_string(),
        directory.display().to_string(),
    ];
    arguments.extend(tail.iter().map(|argument| argument.to_string()));
    arguments
}

/// Builds one fake git output carrying the test commit id.
fn build_commit_output() -> Result<ProcessOutput, String> {
    Ok(common::build_process_output(
        0,
        format!("{}\n", test_keys::GIT_SYNC_TEST_COMMIT_ID).as_bytes(),
        b"",
    ))
}

/// Ensures a fake repository and returns its recorded state.
fn ensure_repository_with_fake(
    directory: &Path,
    outputs: Vec<Result<ProcessOutput, String>>,
) -> Arc<Mutex<common::FakeProcessState>> {
    let (sync, state) = build_fake_sync(directory, outputs);
    sync.ensure_repository().expect("repository ensures");
    state
}

/// Builds one fake checkout scenario: source, destination and sync.
fn build_checkout_fixture(
    outputs: Vec<Result<ProcessOutput, String>>,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    PathBuf,
    GitSync,
    Arc<Mutex<common::FakeProcessState>>,
) {
    let directory = tempfile::tempdir().expect("tempdir");
    let destination_root = tempfile::tempdir().expect("tempdir");
    let destination = destination_root
        .path()
        .join(test_keys::GIT_SYNC_TEST_CHECKOUT_NAME);
    let (sync, state) = build_fake_sync(directory.path(), outputs);
    (directory, destination_root, destination, sync, state)
}

#[test]
fn ensure_clones_a_missing_repository_then_fetches() {
    let directory = tempfile::tempdir().expect("tempdir");
    let state =
        ensure_repository_with_fake(directory.path(), vec![build_ok_output(), build_ok_output()]);

    let recorded = common::lock_fake_state(&state);
    assert_eq!(recorded.commands.len(), 2);
    assert_command(
        &recorded,
        0,
        &[
            keys::GIT_PROGRAM.to_string(),
            keys::GIT_CLONE_ARG.to_string(),
            test_keys::GIT_SYNC_TEST_REMOTE_URL.to_string(),
            directory.path().display().to_string(),
        ],
        keys::GIT_CLONE_TIMEOUT_SECONDS,
    );
    assert_command(
        &recorded,
        1,
        &build_expected_arguments(
            directory.path(),
            &[
                keys::GIT_FETCH_ARG,
                keys::GIT_PRUNE_FLAG,
                keys::GIT_DEFAULT_REMOTE,
            ],
        ),
        keys::GIT_SYNC_TIMEOUT_SECONDS,
    );
}

#[test]
fn ensure_fetches_an_existing_repository_without_cloning() {
    let directory = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(directory.path().join(keys::GIT_REPOSITORY_MARKER))
        .expect("repository marker creates");
    let state = ensure_repository_with_fake(directory.path(), vec![build_ok_output()]);

    let recorded = common::lock_fake_state(&state);
    assert_eq!(recorded.commands.len(), 1);
    assert_eq!(recorded.commands[0].argv[3], keys::GIT_FETCH_ARG);
}

#[test]
fn ensure_reports_a_clone_failure() {
    let directory = tempfile::tempdir().expect("tempdir");
    let sync = build_sync_with_outputs(
        directory.path(),
        vec![build_failed_output(b"fatal: repository not found\n")],
    );

    let error = sync
        .ensure_repository()
        .expect_err("clone failure reported");
    assert_error_names(
        &error,
        "cannot clone repository",
        "fatal: repository not found",
    );
}

#[test]
fn fetch_reports_a_failure() {
    let directory = tempfile::tempdir().expect("tempdir");
    let sync = build_sync_with_outputs(
        directory.path(),
        vec![build_failed_output(b"fatal: could not read from remote\n")],
    );

    let error = sync.fetch().expect_err("fetch failure reported");
    assert_error_names(
        &error,
        "cannot fetch repository",
        "fatal: could not read from remote",
    );
}

#[test]
fn resolve_reference_trims_the_commit_id() {
    let directory = tempfile::tempdir().expect("tempdir");
    let output = common::build_process_output(
        0,
        format!(" {}\n", test_keys::GIT_SYNC_TEST_COMMIT_ID).as_bytes(),
        b"",
    );
    let (sync, state) = build_fake_sync(directory.path(), vec![Ok(output)]);

    let resolved = sync
        .resolve_reference(test_keys::OP_LOG_TEST_REFERENCE)
        .expect("reference resolves");

    assert_eq!(resolved, test_keys::GIT_SYNC_TEST_COMMIT_ID);
    let target = format!(
        "{}{}{}{}",
        keys::GIT_DEFAULT_REMOTE,
        keys::PATH_SEPARATOR,
        test_keys::OP_LOG_TEST_REFERENCE,
        keys::GIT_COMMIT_SUFFIX
    );
    assert_command(
        &common::lock_fake_state(&state),
        0,
        &build_expected_arguments(
            directory.path(),
            &[keys::GIT_REV_PARSE_ARG, keys::GIT_VERIFY_FLAG, &target],
        ),
        keys::GIT_SYNC_TIMEOUT_SECONDS,
    );
}

#[test]
fn resolve_reference_rejects_an_option_like_reference_without_running() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (sync, state) = build_fake_sync(directory.path(), vec![]);
    let reference = format!(
        "{}{}",
        keys::NEGATIVE_SIGN,
        test_keys::GIT_SYNC_TEST_UNKNOWN_REFERENCE
    );

    let error = sync
        .resolve_reference(&reference)
        .expect_err("option-like reference rejected");

    assert!(
        error.0.contains("invalid git reference"),
        "invalid reference reported: {}",
        error.0
    );
    assert!(
        common::lock_fake_state(&state).commands.is_empty(),
        "git never runs"
    );
}

#[test]
fn resolve_reference_reports_an_unknown_reference() {
    let directory = tempfile::tempdir().expect("tempdir");
    let failed = build_failed_output(b"fatal: ambiguous argument\n");
    let sync = build_sync_with_outputs(directory.path(), vec![failed.clone(), failed]);

    let error = sync
        .resolve_reference(test_keys::GIT_SYNC_TEST_UNKNOWN_REFERENCE)
        .expect_err("unknown reference reported");
    assert_error_names(
        &error,
        "cannot resolve reference",
        test_keys::GIT_SYNC_TEST_UNKNOWN_REFERENCE,
    );
}

#[test]
fn checkout_reference_adds_a_detached_worktree() {
    let (_directory, _destination_root, destination, sync, state) =
        build_checkout_fixture(vec![build_commit_output(), build_ok_output()]);

    let checked_out = sync
        .checkout_reference(test_keys::OP_LOG_TEST_REFERENCE, &destination)
        .expect("reference checks out");

    assert_eq!(checked_out, test_keys::GIT_SYNC_TEST_COMMIT_ID);
    let recorded = common::lock_fake_state(&state);
    assert_eq!(recorded.commands.len(), 2);
    assert_command(
        &recorded,
        1,
        &build_expected_arguments(
            sync.repository_directory.as_path(),
            &[
                keys::GIT_WORKTREE_ARG,
                keys::GIT_ADD_ARG,
                keys::GIT_DETACH_FLAG,
                &destination.display().to_string(),
                test_keys::GIT_SYNC_TEST_COMMIT_ID,
            ],
        ),
        keys::GIT_SYNC_TIMEOUT_SECONDS,
    );
}

#[test]
fn checkout_reference_replaces_an_existing_destination() {
    let (_directory, _destination_root, destination, sync, state) = build_checkout_fixture(vec![
        build_commit_output(),
        build_ok_output(),
        build_ok_output(),
        build_ok_output(),
    ]);
    std::fs::create_dir(&destination).expect("destination creates");
    let stale = destination.join(test_keys::GIT_SYNC_TEST_STALE_NAME);
    std::fs::write(&stale, b"stale").expect("stale file writes");

    sync.checkout_reference(test_keys::OP_LOG_TEST_REFERENCE, &destination)
        .expect("reference checks out");

    assert!(!stale.exists(), "stale destination removed");
    let recorded = common::lock_fake_state(&state);
    assert_eq!(recorded.commands.len(), 4);
    assert_eq!(recorded.commands[1].argv[4], keys::GIT_REMOVE_ARG);
    assert_eq!(recorded.commands[2].argv[4], keys::GIT_PRUNE_ARG);
    assert_eq!(recorded.commands[3].argv[4], keys::GIT_ADD_ARG);
}

#[test]
fn prune_checkouts_removes_only_stale_commit_directories() {
    let directory = tempfile::tempdir().expect("tempdir");
    let checkouts = directory.path().join(keys::SERVE_CHECKOUTS_DIRECTORY_NAME);
    std::fs::create_dir(&checkouts).expect("checkouts directory creates");
    let stale = checkouts.join(test_keys::GIT_SYNC_TEST_STALE_COMMIT_ID);
    let kept = checkouts.join(test_keys::GIT_SYNC_TEST_KEPT_COMMIT_ID);
    let commit_named_file = checkouts.join(test_keys::GIT_SYNC_TEST_FILE_COMMIT_ID);
    let unrelated_file = checkouts.join(test_keys::GIT_SYNC_TEST_UNRELATED_FILE_NAME);
    let unrelated_directory = checkouts.join(test_keys::GIT_SYNC_TEST_UNRELATED_DIRECTORY_NAME);
    let nested_file = unrelated_directory.join(test_keys::GIT_SYNC_TEST_UNRELATED_FILE_NAME);
    std::fs::create_dir(&stale).expect("stale checkout creates");
    std::fs::write(
        stale.join(test_keys::GIT_SYNC_TEST_UNRELATED_FILE_NAME),
        test_keys::GIT_SYNC_TEST_UNRELATED_CONTENT,
    )
    .expect("stale file writes");
    std::fs::create_dir(&kept).expect("kept checkout creates");
    std::fs::write(
        &commit_named_file,
        test_keys::GIT_SYNC_TEST_UNRELATED_CONTENT,
    )
    .expect("commit-named file writes");
    std::fs::write(&unrelated_file, test_keys::GIT_SYNC_TEST_UNRELATED_CONTENT)
        .expect("unrelated file writes");
    std::fs::create_dir(&unrelated_directory).expect("unrelated directory creates");
    std::fs::write(&nested_file, test_keys::GIT_SYNC_TEST_UNRELATED_CONTENT)
        .expect("nested file writes");

    let (sync, state) =
        build_fake_sync(directory.path(), vec![build_ok_output(), build_ok_output()]);
    let keep_names = [test_keys::GIT_SYNC_TEST_KEPT_COMMIT_ID.to_string()];
    sync.prune_checkouts(&checkouts, &keep_names)
        .expect("checkouts prune");

    assert!(!stale.exists(), "stale checkout removed");
    assert!(kept.exists(), "kept checkout retained");
    assert!(
        commit_named_file.exists(),
        "commit-named file survives prune"
    );
    assert!(unrelated_file.exists(), "unrelated file survives prune");
    assert!(nested_file.exists(), "unrelated directory survives prune");
    let recorded = common::lock_fake_state(&state);
    assert_eq!(recorded.commands.len(), 2);
    assert_eq!(recorded.commands[0].argv[4], keys::GIT_REMOVE_ARG);
    assert_eq!(recorded.commands[1].argv[4], keys::GIT_PRUNE_ARG);
}

/// Commits the tracked file with one content in the origin repository.
fn commit_tracked_file(origin: &Path, content: &str) {
    std::fs::write(origin.join(test_keys::GIT_SYNC_TEST_FILE_NAME), content)
        .expect("tracked file writes");
    common::commit_all_changes(origin, content);
}

#[test]
fn syncs_and_checks_out_real_repositories() {
    let origin_root = tempfile::tempdir().expect("tempdir");
    let origin = origin_root.path();
    common::run_git_command(origin, &[test_keys::GIT_INIT_ARG.to_string()]);
    commit_tracked_file(origin, test_keys::GIT_SYNC_TEST_FIRST_CONTENT);

    let clone_root = tempfile::tempdir().expect("tempdir");
    let clone_directory: PathBuf = clone_root.path().to_path_buf();
    let tracked = clone_directory.join(test_keys::GIT_SYNC_TEST_FILE_NAME);
    let sync = GitSync::new(
        Box::new(SystemProcessRunner),
        clone_directory.clone(),
        origin.display().to_string(),
    );
    sync.ensure_repository().expect("repository clones");
    assert_eq!(
        std::fs::read_to_string(&tracked).expect("tracked file reads"),
        test_keys::GIT_SYNC_TEST_FIRST_CONTENT
    );
    let first = sync
        .resolve_reference(keys::GIT_HEAD_ARG)
        .expect("first reference resolves");

    commit_tracked_file(origin, test_keys::GIT_SYNC_TEST_SECOND_CONTENT);
    sync.fetch().expect("repository fetches");
    let second = sync
        .resolve_reference(keys::GIT_HEAD_ARG)
        .expect("second reference resolves");
    assert_ne!(first, second);

    let checkout_root = tempfile::tempdir().expect("tempdir");
    let second_destination = checkout_root
        .path()
        .join(test_keys::GIT_SYNC_TEST_FIRST_CONTENT);
    let checked_out = sync
        .checkout_reference(keys::GIT_HEAD_ARG, &second_destination)
        .expect("second reference checks out");
    assert_eq!(checked_out, second);
    assert_eq!(
        std::fs::read_to_string(second_destination.join(test_keys::GIT_SYNC_TEST_FILE_NAME))
            .expect("checked out file reads"),
        test_keys::GIT_SYNC_TEST_SECOND_CONTENT
    );

    let stale = second_destination.join(test_keys::GIT_SYNC_TEST_STALE_NAME);
    std::fs::write(&stale, b"stale").expect("stale file writes");
    sync.checkout_reference(&first, &second_destination)
        .expect("first commit checks out into the same destination");
    assert!(
        !stale.exists(),
        "planted stale file removed by repeat checkout"
    );
    assert_eq!(
        std::fs::read_to_string(second_destination.join(test_keys::GIT_SYNC_TEST_FILE_NAME))
            .expect("checked out file reads"),
        test_keys::GIT_SYNC_TEST_FIRST_CONTENT
    );
}
