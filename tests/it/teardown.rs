//! Teardown through the public API: refusals, disposition, scripts, Otti lifecycle.

use crate::common;
use crate::common::constant as test_keys;
use crate::common::{FakeTransport, RecordedCall};
use otti_infra::error::ApplyError;
use otti_infra::otti_client::HttpRequest;
use otti_infra::ssh_transport::RemoteTransport;
use otti_infra::teardown::{
    DataDisposition, TeardownArguments, build_teardown_script, resolve_teardown_targets,
    run_teardown, teardown_target,
};
use otti_infra::topology::Target;
use std::cell::Cell;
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
    assert_script_contains(
        &script,
        &format!(
            "{} {}",
            otti_infra::constant::COMPOSE_DOWN_COMMAND,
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
) -> (
    Result<(), ApplyError>,
    Rc<std::cell::RefCell<Vec<HttpRequest>>>,
) {
    let directory = tempfile::tempdir().expect("tempdir");
    let token_path = directory.path().join("token.txt");
    std::fs::write(&token_path, " secret-token \n").expect("token writes");
    let config = common::load_bundle_config();
    let targets = vec![common::build_demo_target()];
    let arguments = TeardownArguments {
        otti_token_file: Some(token_path),
        otti_server: Some("http://otti.example:9000".to_string()),
        otti_actor: Some("alice".to_string()),
        data_disposition: Some(DataDisposition::Retain),
        close_on_error,
        ..TeardownArguments::default()
    };
    let requests = Rc::new(std::cell::RefCell::new(Vec::new()));
    let outcomes = common::build_otti_outcomes(fixture_files);
    let mut otti_factory = common::build_fake_otti_factory(Rc::clone(&requests), outcomes);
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
        Some(&mut otti_factory),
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
    let recorded = requests.borrow();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].token, "secret-token");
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
    assert_eq!(requests.borrow().len(), 2);
}

/// Leaves the Otti change open after a failed teardown without `--close-on-error`.
#[test]
fn leaves_otti_change_open_after_teardown_failure_without_close_on_error() {
    let (outcome, requests) = run_teardown_with_otti(false, true, &[test_keys::OTTI_OPEN_ID_FILE]);
    let error = outcome.expect_err("failing teardown surfaces");
    assert_eq!(error.0, "teardown failed for workload:demo: remote boom");
    assert_eq!(requests.borrow().len(), 1);
}
