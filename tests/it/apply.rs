//! Apply and diff orchestration through the public API, against Python oracle scripts.

use crate::common;
use crate::common::constant as test_keys;
use otti_infra::apply::{
    ApplyArguments, apply_target, build_change_intent, collect_changed_paths, diff_target,
    get_git_short_sha, read_otti_token, resolve_actor, resolve_otti_server_url, run_apply,
    run_diff,
};
use otti_infra::bundle::Bundle;
use otti_infra::constant::BUNDLE_FILE_MODE;
use otti_infra::error::{OttiError, TransportError};
use otti_infra::otti_client::{HttpRequest, HttpResponse, OttiClient};
use otti_infra::render_workloads::ManifestValue;
use otti_infra::ssh_transport::{
    ProcessCommand, ProcessOutput, ProcessRunner, RemoteResult, RemoteTransport,
};
use otti_infra::topology::Target;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

/// One call recorded on the fake transport.
#[derive(Debug)]
enum RecordedCall {
    /// A remote script was run.
    Script(String),
    /// A bundle was staged.
    Stage {
        /// Remote bundle root argument.
        remote_dir: String,
        /// Target kind argument.
        kind: String,
        /// Target name argument.
        name: String,
    },
    /// A remote file was read.
    Read(String),
    /// A remote file was written.
    Write {
        /// Remote path argument.
        path: String,
        /// Content argument as text.
        content: String,
        /// Mode argument.
        mode: String,
    },
    /// Redaction values were registered.
    Redactions(Vec<String>),
    /// Current remote files were fetched.
    Current {
        /// Remote bundle root argument.
        remote_dir: String,
        /// Target kind argument.
        kind: String,
        /// Target name argument.
        name: String,
    },
}

/// A fake `RemoteTransport` replaying the Python oracle's recorded calls.
struct FakeTransport {
    force_sudo: Cell<bool>,
    calls: RefCell<Vec<RecordedCall>>,
    host_env: Option<String>,
    current_files: BTreeMap<String, Vec<u8>>,
    ps_output: String,
    script_error: Option<String>,
    current_error: Option<String>,
}

impl FakeTransport {
    /// Builds a fake transport with one host env text and no current files.
    fn new(host_env: Option<&str>) -> Self {
        Self {
            force_sudo: Cell::new(false),
            calls: RefCell::new(Vec::new()),
            host_env: host_env.map(str::to_string),
            current_files: BTreeMap::new(),
            ps_output: read_apply_ps_fixture(test_keys::APPLY_PS_HEALTHY_FILE),
            script_error: None,
            current_error: None,
        }
    }

    /// Builds a fake transport reporting one compose ps fixture file.
    fn new_with_ps_fixture(host_env: Option<&str>, ps_fixture: &str) -> Self {
        Self {
            ps_output: read_apply_ps_fixture(ps_fixture),
            ..Self::new(host_env)
        }
    }

    /// Builds a fake transport whose remote scripts fail with one message.
    fn new_failing(host_env: Option<&str>, message: &str) -> Self {
        Self {
            script_error: Some(message.to_string()),
            ..Self::new(host_env)
        }
    }

    /// Builds a fake transport whose current-files fetch fails with one message.
    fn new_with_current_error(message: &str) -> Self {
        Self {
            current_error: Some(message.to_string()),
            ..Self::new(None)
        }
    }

    /// Builds a fake transport serving one set of current remote files.
    fn with_current_files(current_files: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            current_files,
            ..Self::new(None)
        }
    }
}

/// Reads one compose ps fixture of the apply cases.
fn read_apply_ps_fixture(file_name: &str) -> String {
    let path = common::constant::fixture_directory(test_keys::APPLY_CASES_NAME).join(file_name);
    std::fs::read_to_string(&path).expect("compose ps fixture reads")
}

impl RemoteTransport for FakeTransport {
    fn get_force_sudo(&self) -> bool {
        self.force_sudo.get()
    }

    fn set_force_sudo(&self, force_sudo: bool) {
        self.force_sudo.set(force_sudo);
    }

    fn add_redactions(&self, values: &[&str]) {
        let recorded: Vec<String> = values.iter().map(|value| value.to_string()).collect();
        self.calls
            .borrow_mut()
            .push(RecordedCall::Redactions(recorded));
    }

    fn run_script(
        &self,
        script: &str,
        _stdin_bytes: Option<&[u8]>,
        _check: bool,
        _redact_values: &[&str],
    ) -> Result<RemoteResult, TransportError> {
        self.calls
            .borrow_mut()
            .push(RecordedCall::Script(script.to_string()));
        if let Some(message) = &self.script_error {
            return Err(TransportError::new(message.clone()));
        }
        Ok(RemoteResult {
            returncode: 0,
            stdout: self.ps_output.clone(),
            stderr: String::new(),
        })
    }

    fn stage_bundle(
        &self,
        remote_dir: &str,
        target: &Target,
        _bundle: &Bundle,
    ) -> Result<(), TransportError> {
        self.calls.borrow_mut().push(RecordedCall::Stage {
            remote_dir: remote_dir.to_string(),
            kind: target.kind.clone(),
            name: target.name.clone(),
        });
        Ok(())
    }

    fn get_current_files(
        &self,
        remote_dir: &str,
        target: &Target,
    ) -> Result<BTreeMap<String, Vec<u8>>, TransportError> {
        self.calls.borrow_mut().push(RecordedCall::Current {
            remote_dir: remote_dir.to_string(),
            kind: target.kind.clone(),
            name: target.name.clone(),
        });
        if let Some(message) = &self.current_error {
            return Err(TransportError::new(message.clone()));
        }
        Ok(self.current_files.clone())
    }

    fn read_remote_file(&self, path: &str) -> Result<Option<String>, TransportError> {
        self.calls
            .borrow_mut()
            .push(RecordedCall::Read(path.to_string()));
        Ok(self.host_env.clone())
    }

    fn write_remote_file(
        &self,
        path: &str,
        content: &[u8],
        mode: &str,
        _redact_values: &[&str],
    ) -> Result<(), TransportError> {
        self.calls.borrow_mut().push(RecordedCall::Write {
            path: path.to_string(),
            content: String::from_utf8_lossy(content).into_owned(),
            mode: mode.to_string(),
        });
        Ok(())
    }
}

/// Builds one fake-target bundle with a typed service document and text files.
fn build_fake_bundle(
    kind: &str,
    name: &str,
    service: Vec<(&str, ManifestValue)>,
    files: &[(&str, &str)],
) -> Bundle {
    let target = Target {
        kind: kind.to_string(),
        name: name.to_string(),
        host_id: test_keys::APPLY_HOST_ID.to_string(),
        host_alias: None,
        group: None,
        mode: otti_infra::constant::WORKLOAD_MODE_PIPELINE.to_string(),
    };
    let mut bundle = Bundle::new(target);
    bundle.service = ManifestValue::Map(
        service
            .into_iter()
            .map(|(key, value)| (ManifestValue::Str(key.to_string()), value))
            .collect(),
    );
    for (path, content) in files {
        bundle
            .add_file(path, content.as_bytes(), BUNDLE_FILE_MODE)
            .expect("fixture file adds");
    }
    bundle
}

/// Builds one string manifest value.
fn build_text_value(text: &str) -> ManifestValue {
    ManifestValue::Str(text.to_string())
}

/// Builds one integer manifest value.
fn build_int_value(number: i64) -> ManifestValue {
    ManifestValue::Int(number.to_string())
}

/// Builds one mappings-only manifest document from key/value pairs.
fn build_map_value(pairs: Vec<(&str, ManifestValue)>) -> ManifestValue {
    ManifestValue::Map(
        pairs
            .into_iter()
            .map(|(key, value)| (ManifestValue::Str(key.to_string()), value))
            .collect(),
    )
}

/// Reads one recorded Python oracle apply case.
fn read_apply_case(name: &str) -> serde_json::Value {
    let path = common::constant::fixture_directory(test_keys::APPLY_CASES_NAME).join(format!(
        "{}{}",
        name,
        test_keys::BUNDLE_SERVICE_CASE_EXTENSION
    ));
    let text = std::fs::read_to_string(&path).expect("apply case reads");
    serde_json::from_str(&text).expect("apply case parses")
}

/// Panics with the first differing position when two scripts differ.
fn assert_script_equal(actual: &str, expected: &str) {
    if actual == expected {
        return;
    }
    let actual_bytes = actual.as_bytes();
    let expected_bytes = expected.as_bytes();
    let mut index = 0;
    while index < actual_bytes.len()
        && index < expected_bytes.len()
        && actual_bytes[index] == expected_bytes[index]
    {
        index += 1;
    }
    let start = index.saturating_sub(40);
    let actual_end = (index + 80).min(actual_bytes.len());
    let expected_end = (index + 80).min(expected_bytes.len());
    panic!(
        "scripts differ at byte {index}: actual {:?} expected {:?}",
        String::from_utf8_lossy(&actual_bytes[start..actual_end]),
        String::from_utf8_lossy(&expected_bytes[start..expected_end])
    );
}

/// Asserts recorded calls equal one Python oracle case, script bytes included.
fn assert_apply_case(name: &str, bundle: &Bundle, host_env: Option<&str>) {
    let transport = FakeTransport::new(host_env);
    apply_target(&transport, &ApplyArguments::default(), bundle).expect("apply target succeeds");
    let expected = read_apply_case(name);
    let expected_calls = expected
        .get("calls")
        .and_then(serde_json::Value::as_array)
        .expect("case calls");
    let recorded = transport.calls.borrow();
    assert_eq!(
        recorded.len(),
        expected_calls.len(),
        "call count for {name}"
    );
    for (call, expected_call) in recorded.iter().zip(expected_calls.iter()) {
        let call_type = expected_call
            .get("type")
            .and_then(serde_json::Value::as_str);
        match (call, call_type) {
            (RecordedCall::Script(script), Some("script")) => {
                assert_script_equal(
                    script,
                    expected_call
                        .get("script")
                        .and_then(serde_json::Value::as_str)
                        .expect("script text"),
                );
            }
            (
                RecordedCall::Stage {
                    remote_dir,
                    kind,
                    name,
                },
                Some("stage"),
            ) => {
                assert_eq!(
                    remote_dir,
                    expected_call
                        .get("remote_dir")
                        .and_then(serde_json::Value::as_str)
                        .expect("stage remote dir")
                );
                assert_eq!(
                    kind,
                    expected_call
                        .get("kind")
                        .and_then(serde_json::Value::as_str)
                        .expect("stage kind")
                );
                assert_eq!(
                    name,
                    expected_call
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .expect("stage name")
                );
            }
            (RecordedCall::Read(path), Some("read")) => {
                assert_eq!(
                    path,
                    expected_call
                        .get("path")
                        .and_then(serde_json::Value::as_str)
                        .expect("read path")
                );
            }
            (
                RecordedCall::Write {
                    path,
                    content,
                    mode,
                },
                Some("write"),
            ) => {
                assert_eq!(
                    path,
                    expected_call
                        .get("path")
                        .and_then(serde_json::Value::as_str)
                        .expect("write path")
                );
                assert_eq!(
                    content,
                    expected_call
                        .get("content")
                        .and_then(serde_json::Value::as_str)
                        .expect("write content")
                );
                assert_eq!(
                    mode,
                    expected_call
                        .get("mode")
                        .and_then(serde_json::Value::as_str)
                        .expect("write mode")
                );
            }
            (RecordedCall::Redactions(values), Some("redactions")) => {
                let expected_values: Vec<&str> = expected_call
                    .get("values")
                    .and_then(serde_json::Value::as_array)
                    .expect("redaction values")
                    .iter()
                    .map(|value| value.as_str().expect("redaction text"))
                    .collect();
                let recorded_refs: Vec<&str> = values.iter().map(String::as_str).collect();
                assert_eq!(recorded_refs, expected_values);
            }
            (other, other_type) => {
                panic!("unexpected call {other:?} for oracle type {other_type:?}");
            }
        }
    }
}

/// Applies a plain workload bundle exactly like the Python engine.
#[test]
fn applies_basic_workload_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![],
        &[
            (
                otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
                "services: {}\n",
            ),
            (
                otti_infra::constant::ENV_RENDERED_FILENAME,
                "A=1\nB=rendered\n",
            ),
        ],
    );
    assert_apply_case("workload_basic", &bundle, Some("B=host\nSECRET_HOST=shh\n"));
}

/// Applies a full-featured workload bundle exactly like the Python engine.
#[test]
fn applies_full_workload_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![
            ("wait", build_int_value(30)),
            (otti_infra::constant::PULL_FLAG, build_text_value("never")),
            (otti_infra::constant::SUDO_FLAG, ManifestValue::Bool(true)),
            (
                otti_infra::constant::SERVICE_DATA_KEY,
                ManifestValue::Seq(vec![
                    build_map_value(vec![
                        (
                            otti_infra::constant::PATH_KEY,
                            build_text_value("/data/demo/cache"),
                        ),
                        (otti_infra::constant::MODE_KEY, build_text_value("0750")),
                        (
                            otti_infra::constant::OWNER_KEY,
                            build_text_value("1000:1000"),
                        ),
                    ]),
                    build_map_value(vec![(
                        otti_infra::constant::PATH_KEY,
                        build_text_value("/data/demo/logs"),
                    )]),
                ]),
            ),
            (
                otti_infra::constant::SERVICE_REQUIRE_KEY,
                build_map_value(vec![(
                    otti_infra::constant::SERVICE_PATHS_KEY,
                    ManifestValue::Seq(vec![build_text_value("/srv/needed")]),
                )]),
            ),
            (
                otti_infra::constant::ENV_KEYS_KEY,
                ManifestValue::Seq(vec![build_text_value("A")]),
            ),
            (
                otti_infra::constant::HOOKS_KEY,
                build_map_value(vec![
                    (
                        otti_infra::constant::PRE_HOOK_PHASE,
                        build_text_value("hooks/pre.sh"),
                    ),
                    (
                        otti_infra::constant::POST_HOOK_PHASE,
                        build_text_value("hooks/post.sh"),
                    ),
                ]),
            ),
        ],
        &[
            (
                otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
                "services: {}\n",
            ),
            (otti_infra::constant::ENV_RENDERED_FILENAME, "A=1\n"),
            ("hooks/pre.sh", "echo pre\n"),
            ("hooks/post.sh", "echo post\n"),
        ],
    );
    assert_apply_case("workload_full", &bundle, None);
}

/// Converts a string `wait` timeout like Python `int()`.
#[test]
fn applies_string_wait_workload_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![(
            otti_infra::constant::SERVICE_WAIT_KEY,
            build_text_value("45"),
        )],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "services: {}\n",
        )],
    );
    assert_apply_case("workload_wait_string", &bundle, None);
}

/// Syncs Traefik dynamic files exactly like the Python engine.
#[test]
fn applies_traefik_ingress_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_INGRESS,
        otti_infra::constant::VIA_TRAEFIK,
        vec![],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "services: {}\n",
        )],
    );
    assert_apply_case("ingress_traefik", &bundle, None);
}

/// Installs and reloads the Caddyfile exactly like the Python engine.
#[test]
fn applies_caddy_ingress_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_INGRESS,
        otti_infra::constant::INGRESS_CADDY_COMPONENT,
        vec![],
        &[
            (
                otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
                "services: {}\n",
            ),
            (otti_infra::constant::CADDYFILE_FILENAME, "example.com {}\n"),
        ],
    );
    assert_apply_case("ingress_caddy", &bundle, Some("X=1\n"));
}

/// Renders the Authelia configuration exactly like the Python engine.
#[test]
fn applies_authelia_ingress_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_INGRESS,
        otti_infra::constant::INGRESS_AUTHELIA_COMPONENT,
        vec![],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "services: {}\n",
        )],
    );
    assert_apply_case("ingress_authelia", &bundle, None);
}

/// Reports a changed diff with the Python header and unified hunks.
#[test]
fn diffs_changed_target() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "new\n",
        )],
    );
    let mut current = BTreeMap::new();
    current.insert(
        otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0].to_string(),
        b"old\n".to_vec(),
    );
    let transport = FakeTransport::with_current_files(current);
    let (header, diffs, changed) =
        diff_target(&transport, &ApplyArguments::default(), &bundle).expect("diff target");

    match &transport.calls.borrow()[0] {
        RecordedCall::Current {
            remote_dir,
            kind,
            name,
        } => {
            assert_eq!(remote_dir, otti_infra::constant::DEFAULT_REMOTE_DIR);
            assert_eq!(kind, otti_infra::constant::TARGET_KIND_WORKLOAD);
            assert_eq!(name, test_keys::DEMO_PROJECT);
        }
        other => panic!("expected current-files call, got {other:?}"),
    }
    assert!(changed);
    assert_eq!(
        header,
        "=== workload:demo on h1:/opt/homelab/workloads/demo\n"
    );
    assert!(diffs.contains("-old"), "diff shows old line: {diffs}");
    assert!(diffs.contains("+new"), "diff shows new line: {diffs}");
}

/// Reports an unchanged diff with the Python `ok` line.
#[test]
fn diffs_unchanged_target() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "same\n",
        )],
    );
    let mut current = BTreeMap::new();
    current.insert(
        otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0].to_string(),
        b"same\n".to_vec(),
    );
    let transport = FakeTransport::with_current_files(current);
    let (header, diffs, changed) =
        diff_target(&transport, &ApplyArguments::default(), &bundle).expect("diff target");

    match &transport.calls.borrow()[0] {
        RecordedCall::Current {
            remote_dir,
            kind,
            name,
        } => {
            assert_eq!(remote_dir, otti_infra::constant::DEFAULT_REMOTE_DIR);
            assert_eq!(kind, otti_infra::constant::TARGET_KIND_WORKLOAD);
            assert_eq!(name, test_keys::DEMO_PROJECT);
        }
        other => panic!("expected current-files call, got {other:?}"),
    }
    assert!(!changed);
    assert_eq!(
        header,
        "ok: workload:demo on h1:/opt/homelab/workloads/demo (no changes)\n"
    );
    assert!(diffs.is_empty());
}

/// Builds the Python change intent from sorted workload and ingress names.
#[test]
fn builds_change_intent_like_python() {
    let mut targets = vec![common::build_demo_target()];
    targets.push(Target {
        kind: otti_infra::constant::TARGET_KIND_INGRESS.to_string(),
        name: otti_infra::constant::INGRESS_CADDY_COMPONENT.to_string(),
        host_id: test_keys::APPLY_HOST_ID.to_string(),
        host_alias: None,
        group: Some("edge".to_string()),
        mode: otti_infra::constant::WORKLOAD_MODE_PIPELINE.to_string(),
    });
    assert_eq!(
        build_change_intent(&targets, Some("abc1234")),
        "homelab apply workloads=demo ingress=caddy (abc1234)"
    );
    assert_eq!(
        build_change_intent(&targets, None),
        "homelab apply workloads=demo ingress=caddy"
    );
    assert_eq!(build_change_intent(&[], None), "homelab apply");
}

/// Normalizes changed paths from flags and stdin like the Python engine.
#[test]
fn collects_changed_paths_like_python() {
    let arguments = ApplyArguments {
        changed_files: vec![
            "./platform/a.py".to_string(),
            "platform\\b.py".to_string(),
            "  ".to_string(),
            "/repo/platform/c.py".to_string(),
        ],
        changed_files_from_stdin: true,
        ..ApplyArguments::default()
    };
    let collected = collect_changed_paths(
        &arguments,
        Some("platform/d.py\n./platform/e.py\n"),
        Some(Path::new("/repo")),
    );
    assert_eq!(
        collected,
        [
            "platform/a.py",
            "platform/b.py",
            "platform/c.py",
            "platform/d.py",
            "platform/e.py"
        ]
    );
}

/// A scripted process runner returning one canned git result.
struct FakeProcessRunner {
    result: Result<ProcessOutput, TransportError>,
}

impl ProcessRunner for FakeProcessRunner {
    fn run_command(&self, command: &ProcessCommand) -> Result<ProcessOutput, TransportError> {
        assert_eq!(
            command.argv,
            vec![
                otti_infra::constant::GIT_PROGRAM.to_string(),
                otti_infra::constant::GIT_REV_PARSE_ARG.to_string(),
                otti_infra::constant::GIT_SHORT_ARG.to_string(),
                otti_infra::constant::GIT_HEAD_ARG.to_string(),
            ]
        );
        assert_eq!(
            command.timeout_seconds,
            Some(otti_infra::constant::GIT_SHORT_SHA_TIMEOUT_SECONDS)
        );
        match &self.result {
            Ok(output) => Ok(output.clone()),
            Err(error) => Err(TransportError::new(error.0.clone())),
        }
    }
}

/// Returns the short git revision through the process runner, like Python.
#[test]
fn reads_git_short_sha_like_python() {
    let runner = FakeProcessRunner {
        result: Ok(ProcessOutput {
            returncode: 0,
            stdout: b" abc1234\n".to_vec(),
            stderr: Vec::new(),
        }),
    };
    assert_eq!(
        get_git_short_sha(&runner, Path::new("/repo")),
        Some("abc1234".to_string())
    );
    let failing = FakeProcessRunner {
        result: Ok(ProcessOutput {
            returncode: 128,
            stdout: Vec::new(),
            stderr: b"fatal\n".to_vec(),
        }),
    };
    assert_eq!(get_git_short_sha(&failing, Path::new("/repo")), None);
    let broken = FakeProcessRunner {
        result: Err(TransportError::new("spawn failed")),
    };
    assert_eq!(get_git_short_sha(&broken, Path::new("/repo")), None);
}

/// Reads a stripped token from a token file like the Python engine.
#[test]
fn reads_otti_token_file_like_python() {
    let directory = tempfile::tempdir().expect("tempdir");
    let token_path = directory.path().join("token.txt");
    std::fs::write(&token_path, " secret-token \n").expect("token writes");
    let mut arguments = ApplyArguments {
        otti_token_file: Some(token_path.clone()),
        ..ApplyArguments::default()
    };
    assert_eq!(
        read_otti_token(&arguments).expect("token reads"),
        Some("secret-token".to_string())
    );

    let empty_path = directory.path().join("empty.txt");
    std::fs::write(&empty_path, "  \n").expect("empty token writes");
    arguments.otti_token_file = Some(empty_path.clone());
    let error = read_otti_token(&arguments).expect_err("empty token rejected");
    assert_eq!(
        error.0,
        format!("Otti token file `{}` is empty", empty_path.display())
    );

    let missing_path = directory.path().join("missing.txt");
    arguments.otti_token_file = Some(missing_path.clone());
    let error = read_otti_token(&arguments).expect_err("missing token rejected");
    assert!(
        error.0.starts_with(&format!(
            "cannot read Otti token file `{}`: ",
            missing_path.display()
        )),
        "missing token message: {}",
        error.0
    );
    assert!(
        !error.0.contains("(os error"),
        "message drops the Rust os-error suffix: {}",
        error.0
    );
}

/// Resolves the Otti server URL from flags and from the role host.
#[test]
fn resolves_otti_server_url_like_python() {
    let config = otti_infra::config::load_config(&common::constant::fixture_directory(
        common::constant::EXAMPLE_CONFIG_NAME,
    ))
    .expect("example config loads");
    let mut arguments = ApplyArguments {
        otti_server: Some(" http://otti.example:9000/ ".to_string()),
        ..ApplyArguments::default()
    };
    assert_eq!(
        resolve_otti_server_url(&arguments, &config).expect("flag url resolves"),
        "http://otti.example:9000"
    );
    arguments.otti_server = None;
    // The test environment leaves OTTI_SERVER unset.
    assert_eq!(
        resolve_otti_server_url(&arguments, &config).expect("role url resolves"),
        "http://192.0.2.10:8787"
    );
}

/// Prefers an explicit actor flag over the default actor.
#[test]
fn resolves_actor_flag_first() {
    let arguments = ApplyArguments {
        otti_actor: Some("alice".to_string()),
        ..ApplyArguments::default()
    };
    assert_eq!(resolve_actor(&arguments), "alice");
}

/// Runs diff and apply over the example bundle with fake transports.
#[test]
fn runs_diff_and_apply_with_fake_transports() {
    let config = common::load_bundle_config();
    let root = common::get_bundle_root();
    let outputs = common::read_rendered_outputs();
    let targets = vec![common::build_demo_target()];
    let arguments = ApplyArguments {
        no_otti: true,
        ..ApplyArguments::default()
    };

    let mut diff_factory_calls = 0;
    let mut diff_factory = |_host: &serde_json::Value| {
        diff_factory_calls += 1;
        let transport = FakeTransport::new(None);
        Ok(Box::new(transport) as Box<dyn RemoteTransport>)
    };
    run_diff(
        &arguments,
        &config,
        &targets,
        &root,
        &mut diff_factory,
        Some(&outputs),
    )
    .expect("diff run succeeds");
    assert_eq!(diff_factory_calls, 1);

    let mut apply_factory_calls = 0;
    let mut apply_factory = |_host: &serde_json::Value| {
        apply_factory_calls += 1;
        let transport = FakeTransport::new(Some("DEMO_KEY=from-host\n"));
        Ok(Box::new(transport) as Box<dyn RemoteTransport>)
    };
    run_apply(
        &arguments,
        &config,
        &targets,
        &root,
        &mut apply_factory,
        None,
        Some(&outputs),
    )
    .expect("apply run succeeds");
    assert_eq!(apply_factory_calls, 1);
}

/// Builds one plain workload bundle for health and failure tests.
fn build_basic_bundle() -> Bundle {
    build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "services: {}\n",
        )],
    )
}

/// Applies the basic bundle reporting one compose ps fixture.
fn apply_basic_with_ps_fixture(ps_fixture: &str) -> Result<(), otti_infra::error::ApplyError> {
    let bundle = build_basic_bundle();
    let transport = FakeTransport::new_with_ps_fixture(None, ps_fixture);
    apply_target(&transport, &ApplyArguments::default(), &bundle)
}

/// Rejects compose ps output reporting an unhealthy container.
#[test]
fn rejects_unhealthy_compose_output() {
    let error = apply_basic_with_ps_fixture(test_keys::APPLY_PS_UNHEALTHY_FILE)
        .expect_err("unhealthy container rejected");
    assert_eq!(
        error.0,
        "container `demo` is not healthy (health `unhealthy`)"
    );
}

/// Rejects compose ps output reporting a container that is not running.
#[test]
fn rejects_not_running_compose_output() {
    let error = apply_basic_with_ps_fixture(test_keys::APPLY_PS_NOT_RUNNING_FILE)
        .expect_err("exited container rejected");
    assert_eq!(error.0, "container `demo` is not running (state `exited`)");
}

/// Rejects empty compose ps output.
#[test]
fn rejects_empty_compose_output() {
    let error = apply_basic_with_ps_fixture(test_keys::APPLY_PS_EMPTY_FILE)
        .expect_err("empty compose output rejected");
    assert_eq!(error.0, otti_infra::constant::COMPOSE_PS_EMPTY_MESSAGE);
}

/// Rejects malformed compose ps output with the Python parse wording.
#[test]
fn rejects_malformed_compose_output() {
    let error = apply_basic_with_ps_fixture(test_keys::APPLY_PS_MALFORMED_FILE)
        .expect_err("malformed compose output rejected");
    assert!(
        error.0.starts_with("cannot parse docker compose ps JSON: "),
        "parse message: {}",
        error.0
    );
}

/// Accepts NDJSON compose ps output with one object per line.
#[test]
fn accepts_ndjson_compose_output() {
    apply_basic_with_ps_fixture(test_keys::APPLY_PS_NDJSON_FILE).expect("ndjson output accepted");
}

/// Converts a Unicode-decimal `wait` string like Python `int()`.
#[test]
fn applies_unicode_wait_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![(
            otti_infra::constant::SERVICE_WAIT_KEY,
            build_text_value("\u{ff14}\u{ff15}"),
        )],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "services: {}\n",
        )],
    );
    let transport = FakeTransport::new(None);
    apply_target(&transport, &ApplyArguments::default(), &bundle).expect("unicode wait converts");
    let has_wait_timeout = transport.calls.borrow().iter().any(|call| {
        matches!(call, RecordedCall::Script(script) if script.contains("--wait-timeout 45 "))
    });
    assert!(has_wait_timeout, "up script carries the wait timeout 45");
}

/// Rejects a `wait` string Python `int()` rejects at a file separator.
#[test]
fn rejects_file_separator_wait_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![(
            otti_infra::constant::SERVICE_WAIT_KEY,
            build_text_value("\u{1c}12"),
        )],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "services: {}\n",
        )],
    );
    let transport = FakeTransport::new(None);
    let error = apply_target(&transport, &ApplyArguments::default(), &bundle)
        .expect_err("file-separator wait rejected");
    assert_eq!(
        error.0,
        "target `demo` service.yaml wait must be an integer"
    );
}

/// Rejects a bytes `wait` with non-ASCII digits, like Python `int(bytes)`.
#[test]
fn rejects_bytes_wait_with_unicode_digits_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![(
            otti_infra::constant::SERVICE_WAIT_KEY,
            ManifestValue::Bytes("\u{ff14}\u{ff15}".as_bytes().to_vec()),
        )],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "services: {}\n",
        )],
    );
    let transport = FakeTransport::new(None);
    let error = apply_target(&transport, &ApplyArguments::default(), &bundle)
        .expect_err("bytes unicode wait rejected");
    assert_eq!(
        error.0,
        "target `demo` service.yaml wait must be an integer"
    );
}

/// Converts an ASCII bytes `wait` like Python `int(bytes)`.
#[test]
fn accepts_ascii_bytes_wait_like_python() {
    let bundle = build_fake_bundle(
        otti_infra::constant::TARGET_KIND_WORKLOAD,
        test_keys::DEMO_PROJECT,
        vec![(
            otti_infra::constant::SERVICE_WAIT_KEY,
            ManifestValue::Bytes(b"45".to_vec()),
        )],
        &[(
            otti_infra::constant::BLUEPRINT_COMPOSE_FILENAMES[0],
            "services: {}\n",
        )],
    );
    let transport = FakeTransport::new(None);
    apply_target(&transport, &ApplyArguments::default(), &bundle)
        .expect("ascii bytes wait converts");
    let has_wait_timeout = transport.calls.borrow().iter().any(|call| {
        matches!(call, RecordedCall::Script(script) if script.contains("--wait-timeout 45 "))
    });
    assert!(has_wait_timeout, "up script carries the wait timeout 45");
}

/// Surfaces a transport failure unwrapped from one direct apply.
#[test]
fn fails_apply_target_with_raw_transport_error() {
    let bundle = build_basic_bundle();
    let transport = FakeTransport::new_failing(None, "remote boom");
    let error = apply_target(&transport, &ApplyArguments::default(), &bundle)
        .expect_err("transport failure surfaces");
    assert_eq!(error.0, "remote boom");
}

/// Wraps a transport failure with the target label in a full apply run.
#[test]
fn wraps_apply_transport_failure_with_label() {
    let config = common::load_bundle_config();
    let root = common::get_bundle_root();
    let outputs = common::read_rendered_outputs();
    let targets = vec![common::build_demo_target()];
    let arguments = ApplyArguments {
        no_otti: true,
        ..ApplyArguments::default()
    };
    let mut transport_factory = |_host: &serde_json::Value| {
        let transport = FakeTransport::new_failing(Some("DEMO_KEY=from-host\n"), "remote boom");
        Ok(Box::new(transport) as Box<dyn RemoteTransport>)
    };
    let error = run_apply(
        &arguments,
        &config,
        &targets,
        &root,
        &mut transport_factory,
        None,
        Some(&outputs),
    )
    .expect_err("transport failure wrapped");
    assert_eq!(error.0, "apply failed for workload:demo: remote boom");
}

/// Wraps a current-files failure with the target label in a diff run.
#[test]
fn wraps_diff_current_files_failure_with_label() {
    let config = common::load_bundle_config();
    let root = common::get_bundle_root();
    let outputs = common::read_rendered_outputs();
    let targets = vec![common::build_demo_target()];
    let arguments = ApplyArguments::default();
    let mut transport_factory = |_host: &serde_json::Value| {
        let transport = FakeTransport::new_with_current_error("current boom");
        Ok(Box::new(transport) as Box<dyn RemoteTransport>)
    };
    let error = run_diff(
        &arguments,
        &config,
        &targets,
        &root,
        &mut transport_factory,
        Some(&outputs),
    )
    .expect_err("current-files failure wrapped");
    assert_eq!(error.0, "diff failed for workload:demo: current boom");
}

/// Builds an Otti client factory recording requests against scripted outcomes.
fn build_fake_otti_factory(
    requests: Rc<RefCell<Vec<HttpRequest>>>,
    outcomes: Rc<RefCell<Vec<Result<HttpResponse, String>>>>,
) -> impl FnMut(&str, &str) -> Result<OttiClient, OttiError> {
    move |server_url: &str, token: &str| {
        let requester = common::FakeHttpRequester {
            requests: Rc::clone(&requests),
            outcomes: Rc::clone(&outcomes),
        };
        OttiClient::with_requester(
            server_url,
            token,
            otti_infra::constant::OTTI_DEFAULT_TIMEOUT_SECONDS,
            Box::new(requester),
        )
    }
}

/// Runs one example apply against fake transports and a scripted Otti server.
fn run_apply_with_otti(
    close_on_error: bool,
    failing: bool,
    fixture_files: &[&str],
) -> (
    Result<(), otti_infra::error::ApplyError>,
    Rc<RefCell<Vec<HttpRequest>>>,
) {
    let directory = tempfile::tempdir().expect("tempdir");
    let token_path = directory.path().join("token.txt");
    std::fs::write(&token_path, " secret-token \n").expect("token writes");
    let config = common::load_bundle_config();
    let root = common::get_bundle_root();
    let outputs = common::read_rendered_outputs();
    let targets = vec![common::build_demo_target()];
    let arguments = ApplyArguments {
        otti_token_file: Some(token_path),
        otti_server: Some("http://otti.example:9000".to_string()),
        otti_actor: Some("alice".to_string()),
        close_on_error,
        ..ApplyArguments::default()
    };
    let requests = Rc::new(RefCell::new(Vec::new()));
    let outcomes = common::build_otti_outcomes(fixture_files);
    let mut otti_factory = build_fake_otti_factory(Rc::clone(&requests), outcomes);
    let mut transport_factory = |_host: &serde_json::Value| {
        let transport = match failing {
            true => FakeTransport::new_failing(Some("DEMO_KEY=from-host\n"), "remote boom"),
            false => FakeTransport::new(Some("DEMO_KEY=from-host\n")),
        };
        Ok(Box::new(transport) as Box<dyn RemoteTransport>)
    };
    let outcome = run_apply(
        &arguments,
        &config,
        &targets,
        &root,
        &mut transport_factory,
        Some(&mut otti_factory),
        Some(&outputs),
    );
    (outcome, requests)
}

/// Opens and closes one Otti change around a successful apply.
#[test]
fn opens_and_closes_otti_change_on_success() {
    let (outcome, requests) = run_apply_with_otti(
        false,
        false,
        &[test_keys::OTTI_OPEN_ID_FILE, test_keys::OTTI_CLOSE_OK_FILE],
    );
    outcome.expect("apply with otti succeeds");
    let recorded = requests.borrow();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].method, otti_infra::constant::HTTP_METHOD_POST);
    assert_eq!(
        recorded[0].url,
        format!(
            "http://otti.example:9000{}",
            otti_infra::constant::OTTI_CHANGES_PATH
        )
    );
    assert_eq!(recorded[0].token, "secret-token");
    let open_body = String::from_utf8_lossy(&recorded[0].body);
    assert!(
        open_body.contains("workloads=demo"),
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

/// Closes the open Otti change after a failed apply with `--close-on-error`.
#[test]
fn closes_otti_change_after_failure_with_close_on_error() {
    let (outcome, requests) = run_apply_with_otti(
        true,
        true,
        &[test_keys::OTTI_OPEN_ID_FILE, test_keys::OTTI_CLOSE_OK_FILE],
    );
    let error = outcome.expect_err("failing apply surfaces");
    assert_eq!(error.0, "apply failed for workload:demo: remote boom");
    let recorded = requests.borrow();
    assert_eq!(recorded.len(), 2);
    assert!(
        recorded[1]
            .url
            .ends_with(otti_infra::constant::OTTI_CHANGE_CLOSE_SUFFIX),
        "close url: {}",
        recorded[1].url
    );
}

/// Leaves the Otti change open after a failed apply without `--close-on-error`.
#[test]
fn leaves_otti_change_open_after_failure_without_close_on_error() {
    let (outcome, requests) = run_apply_with_otti(false, true, &[test_keys::OTTI_OPEN_ID_FILE]);
    let error = outcome.expect_err("failing apply surfaces");
    assert_eq!(error.0, "apply failed for workload:demo: remote boom");
    assert_eq!(requests.borrow().len(), 1);
}
