//! The compiled binary's argument and exit-code behavior.

use std::io::Write;
use std::process::{Command, Stdio};

use crate::common;

/// Runs the binary with arguments and optional stdin text.
fn run_cli(arguments: &[&str], stdin_text: Option<&str>) -> (bool, String, String) {
    run_cli_in(None, arguments, stdin_text)
}

/// Runs the binary in one working directory with arguments and stdin text.
fn run_cli_in(
    directory: Option<&std::path::Path>,
    arguments: &[&str],
    stdin_text: Option<&str>,
) -> (bool, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_otti-infra"));
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let mut child = command
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn otti-infra");
    if let Some(text) = stdin_text {
        child
            .stdin
            .as_mut()
            .expect("child stdin")
            .write_all(text.as_bytes())
            .expect("write stdin");
    }
    let output = child.wait_with_output().expect("wait for otti-infra");
    (
        output.status.success(),
        String::from_utf8(output.stdout).expect("stdout is utf8"),
        String::from_utf8(output.stderr).expect("stderr is utf8"),
    )
}

/// Parses the `name` fields of a `list-targets` JSON document.
fn target_names(stdout: &str) -> Vec<String> {
    let document: serde_json::Value = serde_json::from_str(stdout).expect("stdout is JSON");
    document
        .as_array()
        .expect("target list")
        .iter()
        .map(|target| {
            target
                .get(otti_infra::constant::NAME_KEY)
                .and_then(serde_json::Value::as_str)
                .expect("target name")
                .to_string()
        })
        .collect()
}

/// Rejects an unknown `--ingress` value instead of selecting targets.
#[test]
fn rejects_unknown_ingress_group() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &["list-targets", "--config", config, "--ingress", "typo"],
        None,
    );
    assert!(!success);
    assert!(stdout.is_empty());
    assert!(stderr.contains("typo"), "{stderr}");
}

/// Rejects an unknown `--scope` value instead of skipping the filter.
#[test]
fn rejects_unknown_scope() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            "list-targets",
            "--config",
            config,
            "--all-workloads",
            "--scope",
            "typo",
        ],
        None,
    );
    assert!(!success);
    assert!(stdout.is_empty());
    assert!(stderr.contains("typo"), "{stderr}");
}

/// Accepts several project names after one `--project`.
#[test]
fn accepts_multiple_project_values() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            "list-targets",
            "--config",
            config,
            "--project",
            "demo",
            "worker-agent",
            "--include-manual",
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(
        target_names(&stdout),
        ["demo".to_string(), "worker-agent".to_string()]
    );
}

/// Accepts several paths after one `--changed-file`.
#[test]
fn accepts_multiple_changed_file_values() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            "list-targets",
            "--config",
            config,
            "--changed-file",
            "config/workloads/demo.yaml",
            "config/routes.yaml",
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(
        target_names(&stdout),
        [
            "demo".to_string(),
            "traefik".to_string(),
            "caddy".to_string(),
            "authelia".to_string()
        ]
    );
}

/// Reads changed paths from stdin with `--changed-files-from-stdin`.
#[test]
fn reads_changed_files_from_stdin() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            "list-targets",
            "--config",
            config,
            "--changed-files-from-stdin",
        ],
        Some("config/workloads/demo.yaml\n\n"),
    );
    assert!(success, "{stderr}");
    assert_eq!(target_names(&stdout), ["demo".to_string()]);
}

/// Reports an invalid IPv4 `lan` with the Python schema message.
#[test]
fn reports_invalid_ipv4_lan_like_the_python_engine() {
    let (_directory, config_directory) = common::build_example_config(Some("invalid-ipv4-lan"));
    let config = config_directory.to_str().expect("config path");
    let hosts_path = config_directory.join("hosts.yaml");
    let (success, stdout, stderr) = run_cli(&["validate", "--config", config], None);
    assert!(!success);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr.trim(),
        format!(
            "ERROR: {}: $.hosts[1].lan: '999.1.1.1' is not a 'ipv4'",
            hosts_path.display()
        )
    );
}

/// Reports a missing host `id` with the Python required-property message.
#[test]
fn reports_missing_host_id_like_the_python_engine() {
    let (_directory, config_directory) = common::build_example_config(Some("missing-host-id"));
    let config = config_directory.to_str().expect("config path");
    let hosts_path = config_directory.join("hosts.yaml");
    let (success, stdout, stderr) = run_cli(&["validate", "--config", config], None);
    assert!(!success);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr.trim(),
        format!(
            "ERROR: {}: $.hosts[0]: 'id' is a required property",
            hosts_path.display()
        )
    );
}

/// Resolves an absolute changed path when `--config` is relative.
#[test]
fn resolves_changed_file_with_relative_config() {
    let instance_root = tempfile::tempdir().expect("tempdir");
    let root_path = instance_root.path().canonicalize().expect("canonical root");
    let config_directory = root_path.join("config");
    std::fs::create_dir(&config_directory).expect("create config dir");
    common::copy_directory(
        &common::constant::fixture_directory(common::constant::EXAMPLE_CONFIG_NAME),
        &config_directory,
    );
    let changed_absolute = config_directory
        .join(otti_infra::constant::WORKLOADS_DIRECTORY)
        .join("demo.yaml");
    let changed_text = changed_absolute.display().to_string();
    let (success, stdout, stderr) = run_cli_in(
        Some(&config_directory),
        &[
            "list-targets",
            "--config",
            "../config",
            "--changed-file",
            &changed_text,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(target_names(&stdout), ["demo".to_string()]);
}
