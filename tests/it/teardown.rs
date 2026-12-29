//! Teardown through the public API: refusals, disposition, scripts, Otti lifecycle.

use crate::common;
use crate::common::constant as test_keys;
use crate::common::{FakeTransport, RecordedCall};
use otti_infra::error::ApplyError;
use otti_infra::ssh_transport::RemoteTransport;
use otti_infra::teardown::{
    DataDisposition, TeardownArguments, build_teardown_script,
    build_teardown_script_with_data_root, resolve_teardown_targets, run_teardown, teardown_target,
};
use otti_infra::topology::{Target, TargetSelection, resolve_targets};
use std::cell::Cell;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

/// Builds one fabricated target on the demo target's host.
fn build_fabricated_target(kind: &str, name: &str) -> Target {
    Target {
        kind: kind.to_string(),
        name: name.to_string(),
        host_id: common::build_demo_target().host_id,
        host_alias: None,
        group: None,
        mode: otti_infra::constant::WORKLOAD_MODE_PIPELINE.to_string(),
    }
}

/// Builds teardown arguments for the demo project with one disposition.
fn build_teardown_arguments(disposition: Option<DataDisposition>) -> TeardownArguments {
    TeardownArguments {
        projects: vec![test_keys::DEMO_PROJECT.to_string()],
        data_disposition: disposition,
        no_otti: true,
        ..TeardownArguments::default()
    }
}

/// Builds teardown arguments for one named project with one disposition.
fn build_named_teardown_arguments(
    project: &str,
    disposition: Option<DataDisposition>,
) -> TeardownArguments {
    TeardownArguments {
        projects: vec![project.to_string()],
        data_disposition: disposition,
        no_otti: true,
        ..TeardownArguments::default()
    }
}

/// Runs one refusing teardown and returns its error with the factory call count.
fn run_refusing_teardown(disposition: DataDisposition, target: Target) -> (ApplyError, usize) {
    let config = common::load_bundle_config();
    let arguments = build_teardown_arguments(Some(disposition));
    let targets = vec![target];
    let factory_calls = Rc::new(Cell::new(0));
    let factory_counter = Rc::clone(&factory_calls);
    let mut transport_factory = |_host: &serde_json::Value| {
        factory_counter.set(factory_counter.get() + 1);
        let transport = FakeTransport::new(None);
        Ok(Box::new(transport) as Box<dyn RemoteTransport>)
    };
    let error = run_teardown(&config, &targets, &arguments, &mut transport_factory, None)
        .expect_err("teardown refused");
    (error, factory_calls.get())
}

/// Builds the demo target's teardown script for one disposition.
fn build_demo_teardown_script(disposition: &DataDisposition) -> String {
    let transport = FakeTransport::new(None);
    build_teardown_script(
        &transport,
        otti_infra::constant::DEFAULT_REMOTE_DIR,
        &common::build_demo_target(),
        disposition,
    )
}

/// Asserts one teardown script contains one expected fragment.
fn assert_script_contains(script: &str, expected: &str) {
    assert!(
        script.contains(expected),
        "script lacks {}: {}",
        expected,
        script
    );
}

/// Resolves the demo project for teardown like the topology selection.
#[test]
fn resolves_demo_teardown_target() {
    let config = common::load_bundle_config();
    let arguments = build_teardown_arguments(Some(DataDisposition::Retain));
    let targets =
        resolve_teardown_targets(&config, &arguments).expect("demo teardown target resolves");
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].kind, otti_infra::constant::TARGET_KIND_WORKLOAD);
    assert_eq!(targets[0].name, test_keys::DEMO_PROJECT);
}

/// Scaffolding a workload keeps it teardownable (decommission step one).
#[test]
fn resolves_scaffold_teardown_target() {
    let mut config = common::load_bundle_config();
    config
        .workloads
        .get_mut(test_keys::DEMO_PROJECT)
        .expect("demo workload")
        .as_object_mut()
        .expect("demo object")
        .insert(
            otti_infra::constant::MODE_KEY.to_string(),
            serde_json::Value::String(otti_infra::constant::WORKLOAD_MODE_SCAFFOLD.to_string()),
        );
    let arguments =
        build_named_teardown_arguments(test_keys::DEMO_PROJECT, Some(DataDisposition::Retain));
    let targets =
        resolve_teardown_targets(&config, &arguments).expect("scaffold teardown resolves");
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].name, test_keys::DEMO_PROJECT);
    // Apply resolution still rejects the same scaffold workload.
    let selection = TargetSelection {
        projects: vec![test_keys::DEMO_PROJECT.to_string()],
        ..TargetSelection::default()
    };
    let error = resolve_targets(&config, &selection).expect_err("apply rejects scaffold");
    assert!(
        error
            .0
            .contains(otti_infra::constant::WORKLOAD_MODE_SCAFFOLD),
        "{}",
        error.0
    );
}

/// A manual workload is teardownable without `--include-manual`.
#[test]
fn resolves_manual_teardown_target() {
    let config = common::load_bundle_config();
    let arguments = build_named_teardown_arguments(
        test_keys::WORKER_AGENT_PROJECT,
        Some(DataDisposition::Retain),
    );
    let targets = resolve_teardown_targets(&config, &arguments).expect("manual teardown resolves");
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].name, test_keys::WORKER_AGENT_PROJECT);
}

/// Refuses to tear down an ingress component before touching any host.
#[test]
fn refuses_ingress_teardown_target() {
    let (error, factory_calls) = run_refusing_teardown(
        DataDisposition::Retain,
        build_fabricated_target(
            otti_infra::constant::TARGET_KIND_INGRESS,
            otti_infra::constant::INGRESS_CADDY_COMPONENT,
        ),
    );
    assert_eq!(
        error.0,
        format!(
            "refusing to tear down ingress component `{}`",
            otti_infra::constant::INGRESS_CADDY_COMPONENT
        )
    );
    assert_eq!(factory_calls, 0);
}

/// Refuses to tear down the protected `gitea` workload before touching any host.
#[test]
fn refuses_gitea_teardown_target() {
    let (error, factory_calls) = run_refusing_teardown(
        DataDisposition::Purge,
        build_fabricated_target(
            otti_infra::constant::TARGET_KIND_WORKLOAD,
            otti_infra::constant::GITEA_PROJECT,
        ),
    );
    assert_eq!(
        error.0,
        format!(
            "refusing to tear down protected workload `{}`",
            otti_infra::constant::GITEA_PROJECT
        )
    );
    assert_eq!(factory_calls, 0);
}

/// Builds a retain teardown script with guarded compose down and removal.
#[test]
fn builds_retain_teardown_script() {
    let script = build_demo_teardown_script(&DataDisposition::Retain);
    assert_script_contains(&script, "dir=/opt/homelab/workloads/demo");
    assert_script_contains(&script, "data=/data/demo");
    assert_script_contains(&script, "root=/opt/homelab");
    assert_script_contains(&script, "workloads_root=/opt/homelab/workloads");
    assert_script_contains(&script, "refusing symlink workloads directory");
    assert_script_contains(
        &script,
        &format!(
            "{} {}",
            test_keys::COMPOSE_DOWN_COMMAND,
            otti_infra::constant::COMPOSE_REMOVE_ORPHANS_FLAG
        ),
    );
    assert_script_contains(&script, "$PRIV rm -rf -- \"$dir\"");
    assert_script_contains(&script, otti_infra::constant::TEARDOWN_DATA_RETAIN_COMMAND);
    assert!(
        !script.contains(otti_infra::constant::TEARDOWN_DATA_PURGE_COMMAND),
        "data not purged: {script}"
    );
}

/// Builds a purge teardown script deleting the data directory too.
#[test]
fn builds_purge_teardown_script() {
    let script = build_demo_teardown_script(&DataDisposition::Purge);
    assert_script_contains(&script, otti_infra::constant::TEARDOWN_DATA_PURGE_COMMAND);
    assert!(
        !script.contains(otti_infra::constant::TEARDOWN_DATA_RETAIN_COMMAND),
        "data not retained: {script}"
    );
}

/// Refuses one teardown without an explicit data disposition.
#[test]
fn teardown_target_requires_data_disposition() {
    let transport = FakeTransport::new(None);
    let arguments = build_teardown_arguments(None);
    let error = teardown_target(&transport, &arguments, &common::build_demo_target())
        .expect_err("missing disposition rejected");
    assert_eq!(
        error.0,
        otti_infra::constant::TEARDOWN_DISPOSITION_REQUIRED_MESSAGE
    );
    assert!(transport.calls.borrow().is_empty());
}

/// Refuses a direct teardown of the protected `gitea` workload.
#[test]
fn teardown_target_refuses_gitea_directly() {
    let transport = FakeTransport::new(None);
    let arguments = build_teardown_arguments(Some(DataDisposition::Purge));
    let target = build_fabricated_target(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        otti_infra::constant::GITEA_PROJECT,
    );
    let error = teardown_target(&transport, &arguments, &target)
        .expect_err("direct gitea teardown refused");
    assert_eq!(
        error.0,
        format!(
            "refusing to tear down protected workload `{}`",
            otti_infra::constant::GITEA_PROJECT
        )
    );
    assert!(transport.calls.borrow().is_empty());
}

/// Refuses a direct teardown with an unsafe project name.
#[test]
fn teardown_target_refuses_unsafe_name_directly() {
    let transport = FakeTransport::new(None);
    let arguments = build_teardown_arguments(Some(DataDisposition::Retain));
    let target = build_fabricated_target(otti_infra::constant::TARGET_KIND_WORKLOAD, "../escape");
    let error = teardown_target(&transport, &arguments, &target).expect_err("unsafe name refused");
    assert_eq!(
        error.0,
        "refusing to tear down target with invalid project name `../escape`"
    );
    assert!(transport.calls.borrow().is_empty());
}

/// Refuses a direct teardown with an unknown target kind.
#[test]
fn teardown_target_refuses_unknown_kind_directly() {
    let transport = FakeTransport::new(None);
    let arguments = build_teardown_arguments(Some(DataDisposition::Retain));
    let target = build_fabricated_target("bogus", test_keys::DEMO_PROJECT);
    let error = teardown_target(&transport, &arguments, &target).expect_err("unknown kind refused");
    assert_eq!(
        error.0,
        format!(
            "refusing to tear down target `{}` with unknown kind `bogus`",
            test_keys::DEMO_PROJECT
        )
    );
    assert!(transport.calls.borrow().is_empty());
}

/// Tears down one target with the retain script and forced sudo.
#[test]
fn tears_down_target_with_retain_script() {
    let transport = FakeTransport::new(None);
    let mut arguments = build_teardown_arguments(Some(DataDisposition::Retain));
    arguments.sudo = true;
    teardown_target(&transport, &arguments, &common::build_demo_target())
        .expect("teardown succeeds");
    assert!(transport.get_force_sudo());
    let recorded = transport.calls.borrow();
    assert_eq!(recorded.len(), 1);
    match &recorded[0] {
        RecordedCall::Script(script) => {
            assert!(
                script.contains("down --remove-orphans"),
                "compose down: {script}"
            );
            assert!(
                script.contains(otti_infra::constant::TEARDOWN_DATA_RETAIN_COMMAND),
                "data retained: {script}"
            );
        }
        other => panic!("expected teardown script, got {other:?}"),
    }
}

/// Wraps a transport failure with the target label in a full teardown run.
#[test]
fn wraps_teardown_transport_failure_with_label() {
    let config = common::load_bundle_config();
    let arguments = build_teardown_arguments(Some(DataDisposition::Retain));
    let targets = vec![common::build_demo_target()];
    let mut transport_factory = |_host: &serde_json::Value| {
        let transport = FakeTransport::new_failing(None, "remote boom");
        Ok(Box::new(transport) as Box<dyn RemoteTransport>)
    };
    let error = run_teardown(&config, &targets, &arguments, &mut transport_factory, None)
        .expect_err("transport failure wrapped");
    assert_eq!(error.0, "teardown failed for workload:demo: remote boom");
}

/// Runs one teardown against fake transports and a scripted Otti server.
fn run_teardown_with_otti(
    close_on_error: bool,
    failing: bool,
    fixture_files: &[&str],
) -> (Result<(), ApplyError>, common::ScriptedOttiRequests) {
    let directory = tempfile::tempdir().expect("tempdir");
    let token_path = common::write_scripted_token_file(directory.path());
    let config = common::load_bundle_config();
    let targets = vec![common::build_demo_target()];
    let arguments = TeardownArguments {
        otti_token_file: Some(token_path),
        otti_server: Some(test_keys::SCRIPTED_OTTI_SERVER_URL.to_string()),
        otti_actor: Some("alice".to_string()),
        data_disposition: Some(DataDisposition::Retain),
        close_on_error,
        ..TeardownArguments::default()
    };
    let (requests, mut otti_factory) = common::build_scripted_otti_factory(fixture_files);
    let mut transport_factory = |_host: &serde_json::Value| {
        let transport = match failing {
            true => FakeTransport::new_failing(None, "remote boom"),
            false => FakeTransport::new(None),
        };
        Ok(Box::new(transport) as Box<dyn RemoteTransport>)
    };
    let outcome = run_teardown(
        &config,
        &targets,
        &arguments,
        &mut transport_factory,
        Some(&mut *otti_factory),
    );
    (outcome, requests)
}

/// Opens and closes one Otti change around a successful teardown.
#[test]
fn opens_and_closes_otti_change_on_teardown_success() {
    let (outcome, requests) = run_teardown_with_otti(
        false,
        false,
        &[test_keys::OTTI_OPEN_ID_FILE, test_keys::OTTI_CLOSE_OK_FILE],
    );
    outcome.expect("teardown with otti succeeds");
    let recorded = common::read_recorded_http_requests(&requests);
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].token, test_keys::SCRIPTED_OTTI_TOKEN);
    let open_body = String::from_utf8_lossy(&recorded[0].body);
    assert!(
        open_body.contains("homelab teardown workloads=demo"),
        "open body carries intent: {open_body}"
    );
    assert!(
        recorded[1]
            .url
            .ends_with(otti_infra::constant::OTTI_CHANGE_CLOSE_SUFFIX),
        "close url: {}",
        recorded[1].url
    );
}

/// Closes the open Otti change after a failed teardown with `--close-on-error`.
#[test]
fn closes_otti_change_after_teardown_failure_with_close_on_error() {
    let (outcome, requests) = run_teardown_with_otti(
        true,
        true,
        &[test_keys::OTTI_OPEN_ID_FILE, test_keys::OTTI_CLOSE_OK_FILE],
    );
    let error = outcome.expect_err("failing teardown surfaces");
    assert_eq!(error.0, "teardown failed for workload:demo: remote boom");
    assert_eq!(common::read_recorded_http_requests(&requests).len(), 2);
}

/// Leaves the Otti change open after a failed teardown without `--close-on-error`.
#[test]
fn leaves_otti_change_open_after_teardown_failure_without_close_on_error() {
    let (outcome, requests) = run_teardown_with_otti(false, true, &[test_keys::OTTI_OPEN_ID_FILE]);
    let error = outcome.expect_err("failing teardown surfaces");
    assert_eq!(error.0, "teardown failed for workload:demo: remote boom");
    assert_eq!(common::read_recorded_http_requests(&requests).len(), 1);
}

/// Copies one stub program fixture into the bin directory, executable.
fn copy_stub_program(bin: &std::path::Path, source_name: &str, target_name: &str) {
    let source = test_keys::fixture_directory(test_keys::TEARDOWN_STUBS_NAME).join(source_name);
    let target = bin.join(target_name);
    std::fs::copy(&source, &target).expect("stub copies");
    std::fs::set_permissions(
        &target,
        std::fs::Permissions::from_mode(otti_infra::constant::BUNDLE_EXECUTABLE_MODE),
    )
    .expect("stub executable");
}

/// Builds the stub bin directory for script execution, with chosen stubs.
fn build_stub_bin(
    directory: &std::path::Path,
    sudo_source: &str,
    find_source: &str,
) -> std::path::PathBuf {
    let bin = directory.join("fake-bin");
    std::fs::create_dir_all(&bin).expect("stub bin creates");
    for name in test_keys::TEARDOWN_STUB_NAMES {
        let source_name = match name {
            test_keys::TEARDOWN_SUDO_STUB_NAME => sudo_source,
            test_keys::TEARDOWN_FIND_STUB_NAME => find_source,
            other => other,
        };
        copy_stub_program(&bin, source_name, name);
    }
    bin
}

/// Executes one real teardown script under sh with stubbed id/sudo/docker.
///
/// Both roots are fixture directories under one tempdir, so retain and purge
/// execution only ever touches disposable files.
/// Executes one teardown script with one chosen sudo stub fixture.
fn run_teardown_script(
    directory: &std::path::Path,
    remote_root: &std::path::Path,
    data_root: &std::path::Path,
    disposition: &DataDisposition,
    docker_exit: &str,
    sudo_source: &str,
    find_source: &str,
) -> (bool, String, String, String) {
    let transport = FakeTransport::new(None);
    let target = build_fabricated_target(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
    );
    let script = build_teardown_script_with_data_root(
        &transport,
        remote_root.to_str().expect("remote root text"),
        data_root.to_str().expect("data root text"),
        &target,
        disposition,
    );
    let script_path = directory.join("teardown.sh");
    std::fs::write(&script_path, &script).expect("script writes");
    let bin = build_stub_bin(directory, sudo_source, find_source);
    let log_path = directory.join("docker.log");
    let parent_path = std::env::var("PATH").unwrap_or_default();
    let output = std::process::Command::new("/bin/sh")
        .arg(&script_path)
        .env("PATH", format!("{}:{}", bin.display(), parent_path))
        .env("FAKE_DOCKER_EXIT", docker_exit)
        .env("FAKE_DOCKER_LOG", &log_path)
        .output()
        .expect("teardown script runs");
    let docker_log = std::fs::read_to_string(&log_path).unwrap_or_default();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        docker_log,
    )
}

/// Executes a retain teardown script for one pair of fixture roots.
fn run_retain_teardown_script(
    directory: &std::path::Path,
    remote_root: &std::path::Path,
    data_root: &std::path::Path,
    docker_exit: &str,
) -> (bool, String, String, String) {
    run_teardown_script(
        directory,
        remote_root,
        data_root,
        &DataDisposition::Retain,
        docker_exit,
        test_keys::TEARDOWN_SUDO_STUB_NAME,
        test_keys::TEARDOWN_FIND_STUB_NAME,
    )
}

/// Creates one bundle directory under a remote root with a compose file.
fn create_bundle(remote_root: &std::path::Path) -> std::path::PathBuf {
    let bundle = remote_root
        .join(otti_infra::constant::WORKLOAD_REMOTE_KIND)
        .join(test_keys::DEMO_PROJECT);
    std::fs::create_dir_all(&bundle).expect("bundle creates");
    std::fs::write(
        bundle.join(otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0]),
        "services: {}\n",
    )
    .expect("compose writes");
    bundle
}

/// Creates the demo data directory under one data root with one file.
fn create_data_directory(data_root: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let data_directory = data_root.join(test_keys::DEMO_PROJECT);
    std::fs::create_dir_all(&data_directory).expect("data directory creates");
    let data_file = data_directory.join("keep.txt");
    std::fs::write(&data_file, "fixture-data\n").expect("data file writes");
    (data_directory, data_file)
}

/// One isolated script-execution fixture: tempdir, roots, bundle and data.
struct BehaviorFixture {
    /// Fixture tempdir keeping every path alive.
    directory: tempfile::TempDir,
    /// Remote bundle root under the tempdir.
    remote_root: std::path::PathBuf,
    /// Bundle directory with a compose file.
    bundle: std::path::PathBuf,
    /// Data root under the tempdir.
    data_root: std::path::PathBuf,
    /// Demo data file inside the fixture data directory.
    data_file: std::path::PathBuf,
}

/// Creates one behavior fixture with bundle and data directories.
fn build_behavior_fixture() -> BehaviorFixture {
    let directory = tempfile::tempdir().expect("tempdir");
    let remote_root = directory.path().join("opt").join("homelab");
    let bundle = create_bundle(&remote_root);
    let data_root = directory.path().join("data");
    let (_data_directory, data_file) = create_data_directory(&data_root);
    BehaviorFixture {
        directory,
        remote_root,
        bundle,
        data_root,
        data_file,
    }
}

/// Executes a retain teardown script against one behavior fixture.
fn run_fixture_retain_teardown(
    fixture: &BehaviorFixture,
    docker_exit: &str,
) -> (bool, String, String, String) {
    run_retain_teardown_script(
        fixture.directory.path(),
        &fixture.remote_root,
        &fixture.data_root,
        docker_exit,
    )
}

/// Executes a retain teardown script with a fresh fixture data directory.
fn run_retain_with_fresh_data(
    directory: &std::path::Path,
    remote_root: &std::path::Path,
) -> (bool, String, String, String) {
    let data_root = directory.join("data");
    create_data_directory(&data_root);
    run_retain_teardown_script(directory, remote_root, &data_root, "0")
}

/// Executes a retain teardown script against one fixture with chosen stubs.
fn run_fixture_teardown_with_stubs(
    fixture: &BehaviorFixture,
    sudo_source: &str,
    find_source: &str,
) -> (bool, String, String, String) {
    run_teardown_script(
        fixture.directory.path(),
        &fixture.remote_root,
        &fixture.data_root,
        &DataDisposition::Retain,
        "0",
        sudo_source,
        find_source,
    )
}

/// Asserts one inspection failure left the fixture bundle untouched.
fn assert_inspection_failure_survives(
    result: (bool, String, String, String),
    fixture: &BehaviorFixture,
) {
    assert_script_refused(result, "cannot inspect bundle directory");
    assert!(
        fixture.bundle.exists(),
        "bundle survives inspection failure"
    );
}

/// Creates one tempdir tree whose workloads directory lacks the demo bundle.
fn build_absent_bundle_tree() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let directory = tempfile::tempdir().expect("tempdir");
    let remote_root = directory.path().join("opt").join("homelab");
    let workloads_root = remote_root.join(otti_infra::constant::WORKLOAD_REMOTE_KIND);
    std::fs::create_dir_all(&workloads_root).expect("workloads creates");
    (directory, remote_root, workloads_root)
}

/// Asserts one script execution refused before compose could run.
fn assert_script_refused(result: (bool, String, String, String), expected: &str) {
    let (success, _stdout, stderr, docker_log) = result;
    assert!(!success);
    assert!(stderr.contains(expected), "{stderr}");
    assert!(
        !docker_log
            .split('\n')
            .any(|line| line == test_keys::COMPOSE_DOWN_COMMAND),
        "compose never ran: {docker_log}"
    );
}

/// Refuses execution when the workloads parent is a symlink.
#[test]
fn script_refuses_symlinked_workloads_parent() {
    let directory = tempfile::tempdir().expect("tempdir");
    let remote_root = directory.path().join("opt").join("homelab");
    std::fs::create_dir_all(&remote_root).expect("remote root creates");
    let elsewhere = directory.path().join("elsewhere");
    let bundle = create_bundle(&elsewhere);
    std::os::unix::fs::symlink(
        elsewhere.join(otti_infra::constant::WORKLOAD_REMOTE_KIND),
        remote_root.join(otti_infra::constant::WORKLOAD_REMOTE_KIND),
    )
    .expect("workloads symlink creates");
    let result = run_retain_with_fresh_data(directory.path(), &remote_root);
    assert_script_refused(result, "refusing symlink workloads directory");
    assert!(
        bundle
            .join(otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0])
            .exists(),
        "bundle untouched behind symlink"
    );
}

/// Aborts before removal when the compose shutdown fails.
#[test]
fn script_aborts_before_removal_when_compose_down_fails() {
    let fixture = build_behavior_fixture();
    let (success, _stdout, _stderr, docker_log) = run_fixture_retain_teardown(&fixture, "1");
    assert!(!success);
    assert!(
        docker_log
            .split('\n')
            .any(|line| line == test_keys::COMPOSE_DOWN_COMMAND),
        "compose down attempted: {docker_log}"
    );
    assert!(fixture.bundle.exists(), "bundle survives failed shutdown");
    assert!(fixture.data_file.exists(), "data survives failed shutdown");
}

/// Fails closed when the bundle directory has no compose file.
#[test]
fn script_fails_closed_without_compose_file() {
    let directory = tempfile::tempdir().expect("tempdir");
    let remote_root = directory.path().join("opt").join("homelab");
    let bundle = remote_root
        .join(otti_infra::constant::WORKLOAD_REMOTE_KIND)
        .join(test_keys::DEMO_PROJECT);
    std::fs::create_dir_all(&bundle).expect("bundle creates");
    let data_root = directory.path().join("data");
    create_data_directory(&data_root);
    let (success, _stdout, stderr, _docker_log) =
        run_retain_teardown_script(directory.path(), &remote_root, &data_root, "0");
    assert!(!success);
    assert!(stderr.contains("no compose file"), "{stderr}");
    assert!(bundle.exists(), "bundle survives discovery failure");
}

/// Fails closed when privilege inspection itself fails, without deleting.
#[test]
fn script_fails_closed_when_inspection_fails() {
    let fixture = build_behavior_fixture();
    let result = run_fixture_teardown_with_stubs(
        &fixture,
        test_keys::TEARDOWN_FAILING_SUDO_STUB_NAME,
        test_keys::TEARDOWN_FIND_STUB_NAME,
    );
    assert_inspection_failure_survives(result, &fixture);
}

/// Fails closed when a bundle ancestor is a regular file, not a directory.
#[test]
fn script_fails_closed_with_file_ancestor() {
    let directory = tempfile::tempdir().expect("tempdir");
    std::fs::write(directory.path().join("opt"), "not a directory\n").expect("ancestor writes");
    let remote_root = directory.path().join("opt").join("homelab");
    let result = run_retain_with_fresh_data(directory.path(), &remote_root);
    assert_script_refused(result, "cannot inspect bundle directory");
}

/// Fails closed when directory inspection itself fails, without deleting.
#[test]
fn script_fails_closed_when_find_fails() {
    let fixture = build_behavior_fixture();
    let result = run_fixture_teardown_with_stubs(
        &fixture,
        test_keys::TEARDOWN_SUDO_STUB_NAME,
        test_keys::TEARDOWN_FAILING_FIND_STUB_NAME,
    );
    assert_inspection_failure_survives(result, &fixture);
}

/// Does not mistake glob or space entries for the missing bundle directory.
#[test]
fn script_ignores_glob_and_space_entries_when_bundle_absent() {
    let (directory, remote_root, workloads_root) = build_absent_bundle_tree();
    std::fs::write(workloads_root.join("*"), "star\n").expect("star entry writes");
    std::fs::write(workloads_root.join("demo backup"), "space\n").expect("space entry writes");
    let result = run_retain_with_fresh_data(directory.path(), &remote_root);
    assert!(result.0, "absent bundle teardown succeeds: {}", result.2);
    assert!(
        workloads_root.join("*").exists(),
        "unrelated entries untouched"
    );
    assert!(
        workloads_root.join("demo backup").exists(),
        "space entry untouched"
    );
}

/// Does not mistake a newline-bearing entry for the missing bundle directory.
#[test]
fn script_ignores_newline_entry_when_bundle_absent() {
    let (directory, remote_root, workloads_root) = build_absent_bundle_tree();
    let newline_entry = workloads_root.join("backup\ndemo");
    std::fs::write(&newline_entry, "newline\n").expect("newline entry writes");
    let result = run_retain_with_fresh_data(directory.path(), &remote_root);
    assert!(result.0, "absent bundle teardown succeeds: {}", result.2);
    assert!(newline_entry.exists(), "newline entry untouched");
}

/// Removes the bundle once and stays successful on a repeated teardown.
#[test]
fn script_teardown_is_idempotent() {
    let fixture = build_behavior_fixture();
    let (first, _stdout, stderr, _log) = run_fixture_retain_teardown(&fixture, "0");
    assert!(first, "first teardown succeeds: {stderr}");
    assert!(!fixture.bundle.exists(), "bundle removed");
    let (second, _stdout, stderr, _log) = run_fixture_retain_teardown(&fixture, "0");
    assert!(second, "repeated teardown succeeds: {stderr}");
    assert!(fixture.data_file.exists(), "data retained on both runs");
}

/// Retain preserves the fixture data; purge removes the fixture data.
#[test]
fn script_retain_preserves_and_purge_removes_data() {
    let directory = tempfile::tempdir().expect("tempdir");
    let remote_root = directory.path().join("opt").join("homelab");
    std::fs::create_dir_all(&remote_root).expect("remote root creates");
    let data_root = directory.path().join("data");
    let (data_directory, data_file) = create_data_directory(&data_root);
    let (retained, _stdout, stderr, _log) =
        run_retain_teardown_script(directory.path(), &remote_root, &data_root, "0");
    assert!(retained, "retain teardown succeeds: {stderr}");
    assert!(data_file.exists(), "fixture data retained");
    let (purged, _stdout, stderr, _log) = run_teardown_script(
        directory.path(),
        &remote_root,
        &data_root,
        &DataDisposition::Purge,
        "0",
        test_keys::TEARDOWN_SUDO_STUB_NAME,
        test_keys::TEARDOWN_FIND_STUB_NAME,
    );
    assert!(purged, "purge teardown succeeds: {stderr}");
    assert!(!data_directory.exists(), "fixture data purged");
}
