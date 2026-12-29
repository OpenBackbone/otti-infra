//! SSH transport through the public API, against Python oracle fixtures.

use otti_infra::bundle::Bundle;
use otti_infra::constant::{BUNDLE_FILE_MODE, TARGET_KIND_INGRESS, TARGET_KIND_WORKLOAD};
use otti_infra::process::{ProcessCommand, ProcessOutput, ProcessRunner, SystemProcessRunner};
use otti_infra::ssh_transport::{
    RemoteTransport, SshTransport, build_remote_preamble, build_ssh_command, get_env_redact_values,
    get_target_directory, parse_manifest, quote_shell_value, resolve_ssh_endpoint,
};
use otti_infra::topology::Target;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::common;
use crate::common::constant as test_keys;

/// Builds a transport over a fake runner holding the given outputs.
fn build_fake_transport(
    host: &Value,
    force_sudo: bool,
    outputs: Vec<Result<ProcessOutput, String>>,
) -> (SshTransport, Arc<Mutex<crate::common::FakeProcessState>>) {
    let (runner, state) = crate::common::build_fake_process_runner(outputs);
    let transport =
        SshTransport::with_process_runner(host, None, &[], force_sudo, Box::new(runner))
            .expect("transport builds");
    (transport, state)
}

/// Builds a fake transport holding one empty successful output.
fn build_fake_transport_with_empty_output(
    host: &Value,
) -> (SshTransport, Arc<Mutex<crate::common::FakeProcessState>>) {
    build_fake_transport(
        host,
        false,
        vec![Ok(crate::common::build_process_output(0, b"", b""))],
    )
}

/// Builds a fake transport answering with one tar case archive.
fn build_tar_case_transport(host: &Value, case_name: &str) -> SshTransport {
    let (transport, _state) = build_fake_transport(
        host,
        false,
        vec![Ok(crate::common::build_process_output(
            0,
            &read_tar_case(case_name),
            b"",
        ))],
    );
    transport
}

/// Builds the one-file Traefik bundle used by the staging fixtures.
fn build_traefik_bundle() -> Bundle {
    let mut bundle = Bundle::new(build_traefik_target());
    bundle
        .add_file("compose.yaml", b"services: {}\n", BUNDLE_FILE_MODE)
        .expect("adds file");
    bundle
}

/// Returns the script argument of the last recorded fake command.
fn get_last_command_script(state: &Arc<Mutex<crate::common::FakeProcessState>>) -> String {
    let recorded = common::lock_fake_state(state);
    let command = &recorded.commands[recorded.commands.len() - 1];
    command.argv[command.argv.len() - 1].clone()
}

/// Builds the ingress Traefik target used by the script fixtures.
fn build_traefik_target() -> Target {
    Target {
        kind: TARGET_KIND_INGRESS.to_string(),
        name: "traefik".to_string(),
        host_id: "control-01".to_string(),
        host_alias: None,
        group: Some("routing".to_string()),
        mode: "pipeline".to_string(),
    }
}

/// Builds the demo workload target.
fn build_demo_target() -> Target {
    Target {
        kind: TARGET_KIND_WORKLOAD.to_string(),
        name: "demo".to_string(),
        host_id: "worker-01".to_string(),
        host_alias: None,
        group: None,
        mode: "pipeline".to_string(),
    }
}

/// Reads one host document fixture by file name.
fn read_host_fixture(file_name: &str) -> Value {
    let path = common::constant::fixture_directory(test_keys::SSH_TRANSPORT_CASES_NAME)
        .join(test_keys::SSH_TRANSPORT_HOSTS_NAME)
        .join(file_name);
    let text = std::fs::read_to_string(&path).expect("host fixture reads");
    serde_json::from_str(&text).expect("host fixture parses")
}

/// Reads one SSH transport case fixture by file name as text.
fn read_case_text(file_name: &str) -> String {
    let path =
        common::constant::fixture_directory(test_keys::SSH_TRANSPORT_CASES_NAME).join(file_name);
    std::fs::read_to_string(&path).expect("transport case reads")
}

/// Reads one SSH transport case fixture by file name as bytes.
fn read_case_bytes(file_name: &str) -> Vec<u8> {
    let path =
        common::constant::fixture_directory(test_keys::SSH_TRANSPORT_CASES_NAME).join(file_name);
    std::fs::read(&path).expect("transport case reads")
}

/// Reads one tar case fixture by case name.
fn read_tar_case(case_name: &str) -> Vec<u8> {
    let path = common::constant::fixture_directory(test_keys::SSH_TRANSPORT_CASES_NAME)
        .join(test_keys::SSH_TRANSPORT_TAR_CASES_NAME)
        .join(format!(
            "{}{}",
            case_name,
            test_keys::SSH_TRANSPORT_TAR_CASE_EXTENSION
        ));
    std::fs::read(&path).expect("tar case reads")
}

/// Builds the ssh argv exactly like the Python engine.
#[test]
fn builds_ssh_command_like_python() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let options = vec!["ProxyJump=bastion".to_string()];
    let command =
        build_ssh_command(&host, "true", Some("/keys/test"), &options).expect("command builds");
    assert_eq!(
        command,
        [
            "ssh",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=15",
            "-o",
            "StrictHostKeyChecking=accept-new",
            "-i",
            "/keys/test",
            "-o",
            "ProxyJump=bastion",
            "deploy@192.0.2.10",
            "true"
        ]
    );
    let host_command = build_ssh_command(&host, "true", None, &[]).expect("command builds");
    let identity_index = host_command
        .iter()
        .position(|argument| argument == "-i")
        .expect("identity flag present");
    assert!(
        host_command[identity_index + 1].ends_with("/.ssh/id_test"),
        "identity path expands home: {}",
        host_command[identity_index + 1]
    );
    let ssh_only = read_host_fixture(test_keys::HOST_SSH_ONLY_FIXTURE_FILE);
    let command = build_ssh_command(&ssh_only, "true", None, &[]).expect("command builds");
    assert_eq!(command[command.len() - 3], "/keys/edge");
    assert_eq!(command[command.len() - 2], "ops@192.0.2.20");
}

/// Reports endpoint resolution failures like the Python engine.
#[test]
fn reports_endpoint_errors() {
    let missing_config = read_host_fixture(test_keys::HOST_NO_CONFIG_FIXTURE_FILE);
    assert_eq!(
        resolve_ssh_endpoint(&missing_config)
            .expect_err("no config fails")
            .to_string(),
        "host `bare-01` has neither deploy nor ssh config"
    );
    let missing_address = read_host_fixture(test_keys::HOST_MISSING_ADDRESS_FIXTURE_FILE);
    assert_eq!(
        resolve_ssh_endpoint(&missing_address)
            .expect_err("missing address fails")
            .to_string(),
        "host `bare-02` has no `wan` address"
    );
    let no_user = read_host_fixture(test_keys::HOST_NO_USER_FIXTURE_FILE);
    assert_eq!(
        resolve_ssh_endpoint(&no_user)
            .expect_err("no user fails")
            .to_string(),
        "host `bare-03` has no user in deploy or ssh config"
    );
    assert!(SshTransport::new(&missing_config, None, &[], false).is_err());
}

/// Builds remote preambles byte-identical to the Python oracle.
#[test]
fn builds_preambles_matching_python() {
    assert_eq!(
        build_remote_preamble(false),
        read_case_text(test_keys::SSH_TRANSPORT_PREAMBLE_PLAIN_FILE)
    );
    assert_eq!(
        build_remote_preamble(true),
        read_case_text(test_keys::SSH_TRANSPORT_PREAMBLE_SUDO_FILE)
    );
}

/// Quotes shell values like Python `shlex.quote`.
#[test]
fn quotes_shell_values_like_shlex() {
    assert_eq!(quote_shell_value("abc-1.txt"), "abc-1.txt");
    assert_eq!(quote_shell_value(""), "''");
    assert_eq!(quote_shell_value("a b"), "'a b'");
    assert_eq!(quote_shell_value("a'b"), "'a'\"'\"'b'");
    assert_eq!(quote_shell_value("a$b"), "'a$b'");
}

/// Computes target directories like the Python engine.
#[test]
fn computes_target_directories() {
    assert_eq!(
        get_target_directory("/opt/homelab", &build_demo_target()),
        "/opt/homelab/workloads/demo"
    );
    assert_eq!(
        get_target_directory("/opt/homelab/", &build_traefik_target()),
        "/opt/homelab/ingress/traefik"
    );
}

/// Keeps the construction-time preamble after force-sudo changes.
#[test]
fn captures_preamble_at_construction() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let (transport, state) = build_fake_transport_with_empty_output(&host);
    transport.set_force_sudo(true);
    assert!(transport.get_force_sudo());
    let bundle = build_traefik_bundle();
    transport
        .stage_bundle("/opt/homelab", &build_traefik_target(), &bundle)
        .expect("stages");
    let script = get_last_command_script(&state);
    let prefix = read_case_text(test_keys::SSH_TRANSPORT_PREAMBLE_PLAIN_FILE);
    assert!(script.starts_with(&prefix));
}

/// Stages a bundle with the oracle script and tar bytes.
#[test]
fn stages_bundle_with_oracle_script() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let (transport, state) = build_fake_transport_with_empty_output(&host);
    let bundle = build_traefik_bundle();
    let expected_tar = bundle.build_tar_bytes();
    transport
        .stage_bundle("/opt/homelab", &build_traefik_target(), &bundle)
        .expect("stages");
    {
        let commands = common::lock_fake_state(&state);
        let command = &commands.commands[0];
        assert_eq!(command.argv[0], "ssh");
        assert_eq!(command.argv[command.argv.len() - 2], "deploy@192.0.2.10");
        assert_eq!(
            command.argv[command.argv.len() - 1],
            read_case_text(test_keys::SSH_TRANSPORT_STAGE_BUNDLE_SCRIPT_FILE)
        );
        assert_eq!(
            command.stdin_bytes.as_deref(),
            Some(expected_tar.as_slice())
        );
    }
    let (failing, _state) = build_fake_transport(
        &host,
        false,
        vec![Ok(crate::common::build_process_output(
            2,
            b"",
            b"refusing symlink target directory\n",
        ))],
    );
    assert_eq!(
        failing
            .stage_bundle("/opt/homelab", &build_traefik_target(), &bundle)
            .expect_err("staging fails")
            .to_string(),
        "bundle staging failed on host `control-01` (exit 2): refusing symlink target directory"
    );
}

/// Reads current files from the oracle tar archive.
#[test]
fn reads_current_files_from_oracle_tar() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let tar_bytes = read_case_bytes(test_keys::SSH_TRANSPORT_REMOTE_FILES_TAR_FILE);
    let (transport, state) = build_fake_transport(
        &host,
        false,
        vec![Ok(crate::common::build_process_output(0, &tar_bytes, b""))],
    );
    let files = transport
        .get_current_files("/opt/homelab", &build_traefik_target())
        .expect("files read");
    assert_eq!(
        files,
        BTreeMap::from([
            (".managed-files".to_string(), b"a.txt\n".to_vec()),
            ("UPPER.TXT".to_string(), b"up\n".to_vec()),
            ("a.txt".to_string(), b"alpha\n".to_vec()),
            ("sub/b.txt".to_string(), b"beta\n".to_vec()),
        ])
    );
    let commands = common::lock_fake_state(&state);
    assert_eq!(
        commands.commands[0].argv[commands.commands[0].argv.len() - 1],
        read_case_text(test_keys::SSH_TRANSPORT_READ_CURRENT_FILES_SCRIPT_FILE)
    );
    drop(commands);
    let (empty, _state) = build_fake_transport_with_empty_output(&host);
    assert_eq!(
        empty
            .get_current_files("/opt/homelab", &build_traefik_target())
            .expect("empty reads empty"),
        BTreeMap::new()
    );
    let (failing, _state) = build_fake_transport(
        &host,
        false,
        vec![Ok(crate::common::build_process_output(1, b"", b"boom\n"))],
    );
    assert_eq!(
        failing
            .get_current_files("/opt/homelab", &build_traefik_target())
            .expect_err("collection fails")
            .to_string(),
        "remote file collection failed on host `control-01` (exit 1): boom"
    );
}

/// Parses hand-built tar cases with CPython tarfile semantics.
#[test]
fn parses_tar_cases_like_cpython() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let sparse_text = b"abc\x00\x00\x00\x00\x00\x00\x00def".to_vec();
    let ok_cases: Vec<(&str, BTreeMap<String, Vec<u8>>)> = vec![
        (
            "pax-path",
            BTreeMap::from([("renamed.txt".to_string(), b"hi\n".to_vec())]),
        ),
        (
            "pax-size-override",
            BTreeMap::from([("a.txt".to_string(), b"hello".to_vec())]),
        ),
        (
            "pax-size-invalid",
            BTreeMap::from([("a.txt".to_string(), Vec::new())]),
        ),
        (
            "global-path",
            BTreeMap::from([("global.txt".to_string(), b"yo\n".to_vec())]),
        ),
        (
            "gnu-longname",
            BTreeMap::from([("longname.txt".to_string(), b"hi\n".to_vec())]),
        ),
        (
            "ustar-prefix",
            BTreeMap::from([("sub/b.txt".to_string(), b"hi\n".to_vec())]),
        ),
        (
            "v7-prefix",
            BTreeMap::from([("sub/b.txt".to_string(), b"hi\n".to_vec())]),
        ),
        (
            "contiguous",
            BTreeMap::from([("a.txt".to_string(), b"alpha\n".to_vec())]),
        ),
        ("legacy-dir-slash", BTreeMap::new()),
        (
            "reg-slash-name",
            BTreeMap::from([("a.txt/".to_string(), b"hi\n".to_vec())]),
        ),
        (
            "signed-checksum",
            BTreeMap::from([("caf\u{e9}.txt".to_string(), b"hi\n".to_vec())]),
        ),
        (
            "dup-name",
            BTreeMap::from([("a.txt".to_string(), b"two\n".to_vec())]),
        ),
        (
            "solaris-x-path",
            BTreeMap::from([("renamed.txt".to_string(), b"hi\n".to_vec())]),
        ),
        (
            "sparse-old-gnu",
            BTreeMap::from([("sparse.bin".to_string(), sparse_text.clone())]),
        ),
        (
            "pax-sparse-map",
            BTreeMap::from([("sparse.bin".to_string(), sparse_text)]),
        ),
        (
            "pax-sparse-huge",
            BTreeMap::from([("sparse.bin".to_string(), Vec::new())]),
        ),
        (
            "pax-sparse-over-limit",
            BTreeMap::from([("sparse.bin".to_string(), Vec::new())]),
        ),
        ("newline-name", BTreeMap::new()),
        (
            "empty-file-member",
            BTreeMap::from([("empty".to_string(), Vec::new())]),
        ),
        (
            "good-then-bad-checksum",
            BTreeMap::from([("a.txt".to_string(), b"one\n".to_vec())]),
        ),
        (
            "partial-after-good",
            BTreeMap::from([("a.txt".to_string(), b"hi\n".to_vec())]),
        ),
    ];
    for (case_name, expected) in ok_cases {
        let transport = build_tar_case_transport(&host, case_name);
        let files = transport
            .get_current_files("/opt/homelab", &build_traefik_target())
            .expect("tar case parses");
        assert_eq!(files, expected, "case {case_name}");
    }
    let error_cases: Vec<(&str, &str)> = vec![
        (
            "bad-checksum-first",
            "cannot read remote file archive from host `control-01`: bad checksum",
        ),
        (
            "truncated-data",
            "cannot read remote file archive from host `control-01`: unexpected end of data",
        ),
        (
            "partial-header-first",
            "cannot read remote file archive from host `control-01`: truncated header",
        ),
        (
            "partial-zero-first",
            "cannot read remote file archive from host `control-01`: truncated header",
        ),
        (
            "bad-size-field",
            "cannot read remote file archive from host `control-01`: invalid header",
        ),
        (
            "mode-bad-octal",
            "cannot read remote file archive from host `control-01`: invalid header",
        ),
        (
            "pax-malformed",
            "cannot read remote file archive from host `control-01`: invalid header",
        ),
        (
            "pax-good-then-bad-next",
            "cannot read remote file archive from host `control-01`: invalid header",
        ),
        (
            "gnu-longname-bad-next",
            "cannot read remote file archive from host `control-01`: invalid header",
        ),
    ];
    for (case_name, expected_message) in error_cases {
        let transport = build_tar_case_transport(&host, case_name);
        assert_eq!(
            transport
                .get_current_files("/opt/homelab", &build_traefik_target())
                .expect_err("tar case fails")
                .to_string(),
            expected_message,
            "case {case_name}"
        );
    }
}

/// Stops extracting sparse members once the aggregate budget is spent.
#[test]
fn enforces_aggregate_sparse_extraction_budget() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let transport = build_tar_case_transport(&host, "pax-sparse-aggregate");
    let files = transport
        .get_current_files("/opt/homelab", &build_traefik_target())
        .expect("archive parses");
    assert_eq!(files["one.bin"].len(), 209_715_200);
    assert_eq!(files["one.bin"][..3], *b"abc");
    assert!(files["two.bin"].is_empty());
}

/// Reads remote files with the exit-3 missing convention.
#[test]
fn reads_remote_files() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let (transport, state) = build_fake_transport(
        &host,
        false,
        vec![
            Ok(crate::common::build_process_output(0, b"hello\n", b"")),
            Ok(crate::common::build_process_output(3, b"", b"")),
            Ok(crate::common::build_process_output(1, b"", b"denied\n")),
            Ok(crate::common::build_process_output(0, &[0xff, 0xfe], b"")),
        ],
    );
    let path = "/opt/homelab/workloads/demo/.env";
    assert_eq!(
        transport.read_remote_file(path).expect("reads"),
        Some("hello\n".to_string())
    );
    let commands = common::lock_fake_state(&state);
    assert_eq!(
        commands.commands[0].argv[commands.commands[0].argv.len() - 1],
        read_case_text(test_keys::SSH_TRANSPORT_READ_REMOTE_FILE_SCRIPT_FILE)
    );
    drop(commands);
    assert_eq!(transport.read_remote_file(path).expect("missing"), None);
    assert_eq!(
        transport
            .read_remote_file(path)
            .expect_err("read fails")
            .to_string(),
        "remote file read failed on host `control-01` (exit 1): denied"
    );
    assert_eq!(
        transport
            .read_remote_file(path)
            .expect_err("non-UTF8 fails")
            .to_string(),
        "remote file `/opt/homelab/workloads/demo/.env` on host `control-01` is not UTF-8"
    );
}

/// Writes remote files and scrubs secrets from failures.
#[test]
fn writes_remote_files_redacting_secrets() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let content = b"TOKEN=secretvalue\nPLAIN=visible\n";
    let (transport, state) = build_fake_transport(
        &host,
        false,
        vec![
            Ok(crate::common::build_process_output(
                2,
                b"",
                b"boom secretvalue Authorization: Bearer abc123 TOKEN=secretvalue end\n",
            )),
            Ok(crate::common::build_process_output(
                1,
                b"",
                b"again secretvalue\n",
            )),
        ],
    );
    assert_eq!(
        transport
            .write_remote_file("/data/demo/.env", content, "0600", &[])
            .expect_err("write fails")
            .to_string(),
        "remote file write failed on host `control-01` (exit 2): boom [REDACTED] Authorization: Bearer [REDACTED] TOKEN=[REDACTED] end"
    );
    {
        let commands = common::lock_fake_state(&state);
        let command = &commands.commands[0];
        assert_eq!(
            command.argv[command.argv.len() - 1],
            read_case_text(test_keys::SSH_TRANSPORT_WRITE_REMOTE_FILE_SCRIPT_FILE)
        );
        assert_eq!(command.stdin_bytes.as_deref(), Some(content.as_slice()));
    }
    assert_eq!(
        transport
            .run_script("true", None, true, &[])
            .expect_err("later failure redacts")
            .to_string(),
        "remote command failed on host `control-01` (exit 1): again [REDACTED]"
    );
    let (fresh, fresh_state) = build_fake_transport_with_empty_output(&host);
    assert_eq!(
        fresh
            .write_remote_file("/data/demo/.env", content, "888", &[])
            .expect_err("bad mode fails")
            .to_string(),
        "invalid remote file mode `888`"
    );
    assert!(
        fresh_state
            .lock()
            .expect("fake state locks")
            .commands
            .is_empty()
    );
    fresh
        .write_remote_file("/data/demo/.env", content, "060", &[])
        .expect("short mode writes");
    let commands = common::lock_fake_state(&fresh_state);
    assert!(
        commands.commands[0].argv[commands.commands[0].argv.len() - 1].contains("chmod 060 --")
    );
}

/// Runs scripts with checked and unchecked failures and truncation.
#[test]
fn runs_scripts() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let (transport, _state) = build_fake_transport(
        &host,
        false,
        vec![
            Ok(crate::common::build_process_output(7, b"out", b"err")),
            Ok(crate::common::build_process_output(
                7,
                b"",
                b"x".repeat(2500).as_slice(),
            )),
            Ok(crate::common::build_process_output(0, &[0xff], b"")),
        ],
    );
    let unchecked = transport
        .run_script("true", None, false, &[])
        .expect("unchecked passes");
    assert_eq!(unchecked.returncode, 7);
    assert_eq!(unchecked.stderr, "err");
    let failure = transport
        .run_script("true", None, true, &[])
        .expect_err("checked fails")
        .to_string();
    let expected = format!(
        "remote command failed on host `control-01` (exit 7): {}...",
        "x".repeat(2000)
    );
    assert_eq!(failure, expected);
    let decoded = transport
        .run_script("true", None, true, &[])
        .expect("decodes");
    assert_eq!(decoded.stdout, "\u{fffd}");
}

/// Redacts every credential occurrence in failure text, not only the first.
#[test]
fn redacts_every_credential_in_error_text() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let (transport, _state) = build_fake_transport(
        &host,
        false,
        vec![Ok(crate::common::build_process_output(
            1,
            b"",
            b"Authorization: Bearer aaa111 Authorization: Bearer bbb222 TOKEN=ccc333 PASSWORD=ddd444 end\n",
        ))],
    );
    assert_eq!(
        transport
            .run_script("true", None, true, &[])
            .expect_err("checked fails")
            .to_string(),
        "remote command failed on host `control-01` (exit 1): Authorization: Bearer [REDACTED] Authorization: Bearer [REDACTED] TOKEN=[REDACTED] PASSWORD=[REDACTED] end"
    );
}

/// Keeps placeholder text in inserted paths literal while filling the template.
#[test]
fn keeps_placeholder_text_in_paths_literal() {
    let host = read_host_fixture(test_keys::HOST_FIXTURE_FILE);
    let (transport, state) = build_fake_transport_with_empty_output(&host);
    transport
        .write_remote_file("/tmp/{mode}/file.txt", b"data\n", "0600", &[])
        .expect("writes");
    let script = get_last_command_script(&state);
    assert!(
        script.contains("path='/tmp/{mode}/file.txt'"),
        "path stays literal: {script}"
    );
    assert!(
        script.contains("parent='/tmp/{mode}'"),
        "parent stays literal: {script}"
    );
    assert!(script.contains("chmod 0600 --"), "mode fills: {script}");
}

/// Collects env redact values like the Python engine.
#[test]
fn collects_env_redact_values() {
    assert_eq!(
        get_env_redact_values(b"TOKEN=abc\nPLAIN=visible\nPASSWORD=\n", false),
        ["abc"]
    );
    assert_eq!(
        get_env_redact_values(b"TOKEN=abc\nPLAIN=visible\n", true),
        ["abc", "visible"]
    );
    assert_eq!(
        get_env_redact_values(b"TOKEN=\"abc def\"\n", false),
        ["\"abc def\"", "abc def"]
    );
    assert_eq!(
        get_env_redact_values(b"TOKEN=abc\nBADLINE\nPASSWORD=xyz\n", false),
        ["abc", "xyz"]
    );
}

/// Parses managed manifests and rejects unsafe paths.
#[test]
fn parses_manifests() {
    assert_eq!(
        parse_manifest(b"a.txt\nsub/b.txt\n").expect("manifest parses"),
        ["a.txt", "sub/b.txt"]
    );
    assert_eq!(
        parse_manifest(b"\n\na.txt\n").expect("blank lines skip"),
        ["a.txt"]
    );
    for unsafe_path in ["/abs", "../evil", "a/../b", "a\\b"] {
        let content = format!("{}\n", unsafe_path);
        assert_eq!(
            parse_manifest(content.as_bytes())
                .expect_err("unsafe fails")
                .to_string(),
            format!("unsafe managed manifest path `{}`", unsafe_path)
        );
    }
    let invalid = parse_manifest(&[0xff])
        .expect_err("non-UTF8 fails")
        .to_string();
    assert!(invalid.starts_with("managed manifest is not valid UTF-8: invalid utf-8"));
}

/// Runs real local processes through the system runner.
#[test]
fn runs_system_processes() {
    let runner = SystemProcessRunner;
    let cat = runner
        .run_command(&ProcessCommand {
            argv: vec!["cat".to_string()],
            stdin_bytes: Some(b"hello".to_vec()),
            working_directory: None,
            timeout_seconds: None,
        })
        .expect("cat runs");
    assert_eq!(cat.returncode, 0);
    assert_eq!(cat.stdout, b"hello");
    let timeout = runner
        .run_command(&ProcessCommand {
            argv: vec!["sleep".to_string(), "2".to_string()],
            stdin_bytes: None,
            working_directory: None,
            timeout_seconds: Some(1),
        })
        .expect_err("sleep times out")
        .to_string();
    assert_eq!(timeout, "process `sleep` timed out after 1 seconds");
    let missing = runner
        .run_command(&ProcessCommand {
            argv: vec!["/nonexistent/otti-test-program".to_string()],
            stdin_bytes: None,
            working_directory: None,
            timeout_seconds: None,
        })
        .expect_err("missing program fails")
        .to_string();
    assert!(missing.starts_with("cannot run process `/nonexistent/otti-test-program`:"));
    let directory = tempfile::tempdir().expect("tempdir");
    let pwd = runner
        .run_command(&ProcessCommand {
            argv: vec!["pwd".to_string()],
            stdin_bytes: None,
            working_directory: Some(directory.path().to_path_buf()),
            timeout_seconds: None,
        })
        .expect("pwd runs");
    let reported = String::from_utf8_lossy(&pwd.stdout).trim().to_string();
    let canonical: PathBuf = directory
        .path()
        .canonicalize()
        .expect("tempdir canonicalizes");
    assert_eq!(reported, canonical.display().to_string());
}

/// Transfers many chunks in both directions through one process.
#[test]
fn transfers_multiple_chunks_in_both_directions() {
    let runner = SystemProcessRunner;
    let input: Vec<u8> = (0..100_000u32).map(|index| (index % 251) as u8).collect();
    let cat = runner
        .run_command(&ProcessCommand {
            argv: vec!["cat".to_string()],
            stdin_bytes: Some(input.clone()),
            working_directory: None,
            timeout_seconds: Some(10),
        })
        .expect("cat transfers");
    assert_eq!(cat.returncode, 0);
    assert_eq!(cat.stdout, input);
    let seq = runner
        .run_command(&ProcessCommand {
            argv: vec!["seq".to_string(), "20000".to_string()],
            stdin_bytes: None,
            working_directory: None,
            timeout_seconds: Some(10),
        })
        .expect("seq transfers");
    assert_eq!(seq.returncode, 0);
    let text = String::from_utf8(seq.stdout).expect("seq output is text");
    assert!(text.len() > 100_000, "seq output spans many chunks");
    assert!(text.ends_with("20000\n"), "seq output completes");
}

/// Times out even when a descendant keeps an output pipe open after the child exits.
#[cfg(unix)]
#[test]
fn times_out_when_descendant_holds_output_pipe() {
    let runner = SystemProcessRunner;
    let outcome = runner.run_command(&ProcessCommand {
        argv: vec!["sh".to_string(), "-c".to_string(), "sleep 3 &".to_string()],
        stdin_bytes: None,
        working_directory: None,
        timeout_seconds: Some(1),
    });
    assert_eq!(
        outcome.expect_err("descendant pipe times out").to_string(),
        "process `sh` timed out after 1 seconds"
    );
}

/// Times out promptly and closes the pipe when a descendant keeps writing.
#[cfg(unix)]
#[test]
fn times_out_when_descendant_keeps_writing() {
    let runner = SystemProcessRunner;
    let directory = tempfile::tempdir().expect("tempdir");
    let marker = directory.path().join("pipe-lost");
    let script = format!(
        "i=0; while [ $i -lt 50 ]; do /usr/bin/printf x || touch {}; sleep 0.1; i=$((i+1)); done &",
        marker.display()
    );
    let started = std::time::Instant::now();
    let outcome = runner.run_command(&ProcessCommand {
        argv: vec!["sh".to_string(), "-c".to_string(), script],
        stdin_bytes: None,
        working_directory: None,
        timeout_seconds: Some(1),
    });
    assert_eq!(
        outcome
            .expect_err("writing descendant times out")
            .to_string(),
        "process `sh` timed out after 1 seconds"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_millis(3500),
        "timeout returns promptly instead of waiting for the descendant: {:?}",
        started.elapsed()
    );
    let waited = std::time::Instant::now();
    while !marker.exists() && waited.elapsed() < std::time::Duration::from_secs(3) {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(
        marker.exists(),
        "descendant loses its output pipe after cancellation"
    );
}

/// Reports signal termination as a negative return code.
#[cfg(unix)]
#[test]
fn reports_signal_returncodes() {
    let runner = SystemProcessRunner;
    let output = runner
        .run_command(&ProcessCommand {
            argv: vec![
                "sh".to_string(),
                "-c".to_string(),
                "kill -TERM $$".to_string(),
            ],
            stdin_bytes: None,
            working_directory: None,
            timeout_seconds: None,
        })
        .expect("shell runs");
    assert_eq!(output.returncode, -15);
}
