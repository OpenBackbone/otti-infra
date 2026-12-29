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
    run_cli_in_env(directory, arguments, stdin_text, &[])
}

/// Runs the binary with the named environment variables removed.
fn run_cli_in_env(
    directory: Option<&std::path::Path>,
    arguments: &[&str],
    stdin_text: Option<&str>,
    removed_environment_names: &[&str],
) -> (bool, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_otti-infra"));
    for name in removed_environment_names {
        command.env_remove(name);
    }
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
fn get_target_names(stdout: &str) -> Vec<String> {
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

/// Returns the ingress component names, in deterministic order.
fn get_ingress_component_names() -> Vec<String> {
    otti_infra::constant::INGRESS_COMPONENTS
        .iter()
        .map(|component| component.to_string())
        .collect()
}

/// Returns the demo target name plus the ingress component names.
fn get_demo_and_ingress_names() -> Vec<String> {
    let mut names = vec![common::constant::DEMO_PROJECT.to_string()];
    names.extend(get_ingress_component_names());
    names
}

/// Builds one example instance as `<root>/config` in a fresh temp directory.
///
/// Returns the guard directory, the canonical root and the config directory.
fn build_instance_repo() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let instance_root = tempfile::tempdir().expect("tempdir");
    let root_path = instance_root.path().canonicalize().expect("canonical root");
    let config_directory = root_path.join(otti_infra::constant::SERVE_CONFIG_DIRECTORY_NAME);
    std::fs::create_dir(&config_directory).expect("create config dir");
    common::copy_directory(
        &common::constant::fixture_directory(common::constant::EXAMPLE_CONFIG_NAME),
        &config_directory,
    );
    (instance_root, root_path, config_directory)
}

/// Returns the absolute changed path of the example demo workload document.
fn get_absolute_demo_workload_path(config_directory: &std::path::Path) -> String {
    config_directory
        .join(otti_infra::constant::WORKLOADS_DIRECTORY)
        .join(common::constant::DEMO_WORKLOAD_FILE)
        .display()
        .to_string()
}

/// Rejects an unknown `--ingress` value instead of selecting targets.
#[test]
fn rejects_unknown_ingress_group() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::INGRESS_ARGUMENT,
            common::constant::INVALID_SELECTION_VALUE,
        ],
        None,
    );
    assert!(!success);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains(common::constant::INVALID_SELECTION_VALUE),
        "{stderr}"
    );
}

/// Rejects an unknown `--scope` value instead of skipping the filter.
#[test]
fn rejects_unknown_scope() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::ALL_WORKLOADS_ARGUMENT,
            common::constant::SCOPE_ARGUMENT,
            common::constant::INVALID_SELECTION_VALUE,
        ],
        None,
    );
    assert!(!success);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains(common::constant::INVALID_SELECTION_VALUE),
        "{stderr}"
    );
}

/// Accepts several project names after one `--project`.
#[test]
fn accepts_multiple_project_values() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::PROJECT_ARGUMENT,
            common::constant::DEMO_PROJECT,
            common::constant::WORKER_AGENT_PROJECT,
            common::constant::INCLUDE_MANUAL_ARGUMENT,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(
        get_target_names(&stdout),
        [
            common::constant::DEMO_PROJECT.to_string(),
            common::constant::WORKER_AGENT_PROJECT.to_string()
        ]
    );
}

/// Accepts several paths after one `--changed-file`.
#[test]
fn accepts_multiple_changed_file_values() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::CHANGED_FILE_ARGUMENT,
            common::constant::CHANGED_DEMO_PATH,
            otti_infra::constant::CHANGED_ROUTES_PATH,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(get_target_names(&stdout), get_demo_and_ingress_names());
}

/// Reads changed paths from stdin with `--changed-files-from-stdin`.
#[test]
fn reads_changed_files_from_stdin() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::CHANGED_FILES_FROM_STDIN_ARGUMENT,
        ],
        Some(&format!(
            "{}{}{}",
            common::constant::CHANGED_DEMO_PATH,
            otti_infra::constant::CHANGED_PATH_LINE_BREAKS[0],
            otti_infra::constant::CHANGED_PATH_LINE_BREAKS[0]
        )),
    );
    assert!(success, "{stderr}");
    assert_eq!(
        get_target_names(&stdout),
        [common::constant::DEMO_PROJECT.to_string()]
    );
}

/// Reports an invalid IPv4 `lan` with the Python schema message.
#[test]
fn reports_invalid_ipv4_lan_like_the_python_engine() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::INVALID_IPV4_LAN_VARIANT));
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::VALIDATE_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
        ],
        None,
    );
    assert!(!success);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr.trim(),
        format!(
            "{} {}",
            otti_infra::constant::ERROR_PREFIX,
            common::get_hosts_document_error(
                &config_directory,
                common::constant::INVALID_IPV4_LAN_MESSAGE
            )
        )
    );
}

/// Reports a missing host `id` with the Python required-property message.
#[test]
fn reports_missing_host_id_like_the_python_engine() {
    let (_directory, config_directory) =
        common::build_example_config(Some(common::constant::MISSING_HOST_ID_VARIANT));
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::VALIDATE_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
        ],
        None,
    );
    assert!(!success);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr.trim(),
        format!(
            "{} {}",
            otti_infra::constant::ERROR_PREFIX,
            common::get_hosts_document_error(
                &config_directory,
                common::constant::MISSING_HOST_ID_MESSAGE
            )
        )
    );
}

/// Resolves an absolute changed path when `--config` is relative.
#[test]
fn resolves_changed_file_with_relative_config() {
    let (_instance_root, _root_path, config_directory) = build_instance_repo();
    let changed_text = get_absolute_demo_workload_path(&config_directory);
    let (success, stdout, stderr) = run_cli_in(
        Some(&config_directory),
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            common::constant::PARENT_CONFIG_ARGUMENT,
            common::constant::CHANGED_FILE_ARGUMENT,
            &changed_text,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(
        get_target_names(&stdout),
        [common::constant::DEMO_PROJECT.to_string()]
    );
}

/// Keeps the last value of a repeated `--ingress` and `--scope`, as argparse does.
#[test]
fn retains_last_repeated_ingress_and_scope() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::INGRESS_ARGUMENT,
            otti_infra::constant::INGRESS_GROUP_EDGE,
            common::constant::INGRESS_ARGUMENT,
            otti_infra::constant::INGRESS_GROUP_ROUTING,
            common::constant::SCOPE_ARGUMENT,
            otti_infra::constant::SCOPE_WORKLOADS,
            common::constant::SCOPE_ARGUMENT,
            otti_infra::constant::SCOPE_INGRESS,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(
        get_target_names(&stdout),
        [otti_infra::constant::INGRESS_COMPONENTS[0].to_string()]
    );
}

/// Splits changed paths read from stdin on a bare carriage return.
#[test]
fn reads_changed_paths_from_stdin_on_carriage_returns() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let stdin_text = format!(
        "{}{}{}",
        common::constant::CHANGED_DEMO_PATH,
        otti_infra::constant::CHANGED_PATH_LINE_BREAKS[1],
        otti_infra::constant::CHANGED_ROUTES_PATH
    );
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::CHANGED_FILES_FROM_STDIN_ARGUMENT,
        ],
        Some(&stdin_text),
    );
    assert!(success, "{stderr}");
    assert_eq!(get_target_names(&stdout), get_demo_and_ingress_names());
}

/// Resolves an absolute changed path when `--config` names a bare relative directory.
#[test]
fn resolves_changed_file_with_bare_relative_config() {
    let (_instance_root, root_path, config_directory) = build_instance_repo();
    let changed_text = get_absolute_demo_workload_path(&config_directory);
    let (success, stdout, stderr) = run_cli_in(
        Some(&root_path),
        &[
            otti_infra::constant::LIST_TARGETS_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            otti_infra::constant::SERVE_CONFIG_DIRECTORY_NAME,
            common::constant::CHANGED_FILE_ARGUMENT,
            &changed_text,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(
        get_target_names(&stdout),
        [common::constant::DEMO_PROJECT.to_string()]
    );
}

/// Copies the fake repository platform tree next to the instance config.
fn copy_platform_fixture(root_path: &std::path::Path) {
    let source = common::constant::fixture_directory(common::constant::REPOSITORY_EXAMPLE_NAME)
        .join(otti_infra::constant::PLATFORM_BLUEPRINTS_PATH)
        .parent()
        .expect("platform directory")
        .to_path_buf();
    common::copy_directory(&source, &root_path.join("platform"));
}

/// Validates only, writing nothing, when `render --validate` has no `--out`.
#[test]
fn render_validate_only_writes_nothing() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::RENDER_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::VALIDATE_ARGUMENT,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(stdout, ["ok: validated ", config, "\n"].concat());
}

/// Renders in memory without output when neither flag is given.
#[test]
fn render_without_out_prints_nothing() {
    let (_instance_root, root_path, config_directory) = build_instance_repo();
    copy_platform_fixture(&root_path);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::RENDER_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
}

/// Writes every rendered artifact and reports each written path.
#[test]
fn render_writes_outputs_and_reports_paths() {
    let (_instance_root, root_path, config_directory) = build_instance_repo();
    copy_platform_fixture(&root_path);
    let config = config_directory.to_str().expect("config path");
    let out_directory = root_path.join("out");
    let out_text = out_directory.to_str().expect("out path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::RENDER_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::OUT_ARGUMENT,
            out_text,
            common::constant::VALIDATE_ARGUMENT,
        ],
        None,
    );
    assert!(success, "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 18);
    assert!(
        lines.iter().all(|line| line.starts_with("wrote: ")),
        "{stdout}"
    );
    let expected_ssh =
        std::fs::read_to_string(out_directory.join(otti_infra::constant::OUTPUT_SSH_CONFIG))
            .expect("written ssh config");
    let fixture_ssh = std::fs::read_to_string(
        common::constant::fixture_directory(common::constant::RENDERED_EXAMPLE_NAME)
            .join(otti_infra::constant::OUTPUT_SSH_CONFIG),
    )
    .expect("fixture ssh config");
    assert_eq!(expected_ssh, fixture_ssh);
}

/// Prints a relative validate path without its `./` prefix, like Python.
#[test]
fn render_validate_prints_normalized_relative_config() {
    let (_instance_root, root_path, _config_directory) = build_instance_repo();
    copy_platform_fixture(&root_path);
    let dotted_config = [
        otti_infra::constant::CURRENT_DIRECTORY_PREFIX,
        otti_infra::constant::SERVE_CONFIG_DIRECTORY_NAME,
    ]
    .concat();
    let (success, stdout, stderr) = run_cli_in(
        Some(&root_path),
        &[
            otti_infra::constant::RENDER_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            &dotted_config,
            common::constant::VALIDATE_ARGUMENT,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(
        stdout,
        [
            "ok: validated ",
            otti_infra::constant::SERVE_CONFIG_DIRECTORY_NAME,
            "\n"
        ]
        .concat()
    );
}

/// Prints relative `wrote:` paths without the `./` prefix, like Python.
#[test]
fn render_wrote_lines_normalize_relative_out() {
    let (_instance_root, root_path, _config_directory) = build_instance_repo();
    copy_platform_fixture(&root_path);
    let dotted_config = [
        otti_infra::constant::CURRENT_DIRECTORY_PREFIX,
        otti_infra::constant::SERVE_CONFIG_DIRECTORY_NAME,
    ]
    .concat();
    let dotted_out = [otti_infra::constant::CURRENT_DIRECTORY_PREFIX, "out"].concat();
    let (success, stdout, stderr) = run_cli_in(
        Some(&root_path),
        &[
            otti_infra::constant::RENDER_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            &dotted_config,
            common::constant::OUT_ARGUMENT,
            &dotted_out,
        ],
        None,
    );
    assert!(success, "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 18);
    assert!(
        lines.iter().all(|line| line.starts_with("wrote: out/")),
        "{stdout}"
    );
}

/// Prints resolved targets as JSON for `apply --list-targets`.
#[test]
fn apply_list_targets_prints_json() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::APPLY_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::PROJECT_ARGUMENT,
            common::constant::DEMO_PROJECT,
            common::constant::SCOPE_ARGUMENT,
            otti_infra::constant::SCOPE_WORKLOADS,
            common::constant::LIST_TARGETS_ARGUMENT,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(get_target_names(&stdout), [common::constant::DEMO_PROJECT]);
}

/// Prints `ok: no targets` for an apply selecting nothing.
#[test]
fn apply_without_targets_prints_ok() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, stdout, stderr) = run_cli(
        &[
            otti_infra::constant::APPLY_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::PROJECT_ARGUMENT,
            common::constant::DEMO_PROJECT,
            common::constant::SCOPE_ARGUMENT,
            otti_infra::constant::SCOPE_INGRESS,
            common::constant::NO_OTTI_ARGUMENT,
        ],
        None,
    );
    assert!(success, "{stderr}");
    assert_eq!(stdout.trim(), otti_infra::constant::OK_NO_TARGETS_MESSAGE);
}

/// Rejects `--diff` together with `--dry-run`.
#[test]
fn apply_rejects_diff_with_dry_run() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, _stdout, stderr) = run_cli(
        &[
            otti_infra::constant::APPLY_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::DIFF_ARGUMENT,
            common::constant::DRY_RUN_ARGUMENT,
        ],
        None,
    );
    assert!(!success);
    assert!(
        stderr.contains(common::constant::DRY_RUN_ARGUMENT),
        "{stderr}"
    );
}

/// Rejects `teardown` without the required `--data-disposition`.
#[test]
fn teardown_requires_data_disposition() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, _stdout, stderr) = run_cli(
        &[
            otti_infra::constant::TEARDOWN_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::PROJECT_ARGUMENT,
            common::constant::DEMO_PROJECT,
        ],
        None,
    );
    assert!(!success);
    assert!(
        stderr.contains(&format!(
            "--{}",
            otti_infra::constant::DATA_DISPOSITION_FLAG
        )),
        "{stderr}"
    );
}

/// Rejects an unknown `--data-disposition` value.
#[test]
fn teardown_rejects_unknown_data_disposition() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = config_directory.to_str().expect("config path");
    let (success, _stdout, stderr) = run_cli(
        &[
            otti_infra::constant::TEARDOWN_COMMAND,
            common::constant::CONFIG_ARGUMENT,
            config,
            common::constant::PROJECT_ARGUMENT,
            common::constant::DEMO_PROJECT,
            &format!("--{}", otti_infra::constant::DATA_DISPOSITION_FLAG),
            "bogus",
        ],
        None,
    );
    assert!(!success);
    assert!(stderr.contains("bogus"), "{stderr}");
}

/// Builds a `serve` flag spelling from its constant name.
fn build_serve_flag(name: &str) -> String {
    format!("--{}", name)
}

/// Runs `serve` over one directory with extra flag arguments.
fn run_serve_cli(directory_text: &str, extra_arguments: &[String]) -> (bool, String, String) {
    let mut arguments = vec![
        otti_infra::constant::SERVE_COMMAND.to_string(),
        build_serve_flag(otti_infra::constant::SERVE_STATE_DIRECTORY_FLAG),
        directory_text.to_string(),
        build_serve_flag(otti_infra::constant::SERVE_REPOSITORY_DIRECTORY_FLAG),
        directory_text.to_string(),
        build_serve_flag(otti_infra::constant::SERVE_REMOTE_URL_FLAG),
        directory_text.to_string(),
    ];
    arguments.extend(extra_arguments.iter().cloned());
    let references: Vec<&str> = arguments.iter().map(String::as_str).collect();
    run_cli_in_env(
        None,
        &references,
        None,
        &[
            otti_infra::constant::SERVE_WRITE_TOKEN_ENV,
            otti_infra::constant::SERVE_WORKFLOW_TOKEN_ENV,
        ],
    )
}

/// Rejects `serve` without a write token before any repository work.
#[test]
fn serve_requires_a_write_token() {
    let directory = tempfile::tempdir().expect("tempdir");
    let directory_text = directory.path().to_string_lossy().into_owned();
    let (success, stdout, stderr) = run_serve_cli(&directory_text, &[]);
    assert!(!success);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains(otti_infra::constant::SERVE_WRITE_TOKEN_REQUIRED_MESSAGE),
        "{}",
        stderr
    );
}

/// Rejects a configured `serve` workflow missing its dispatcher settings.
#[test]
fn serve_workflow_requires_dispatcher_settings() {
    let directory = tempfile::tempdir().expect("tempdir");
    let directory_text = directory.path().to_string_lossy().into_owned();
    let extra_arguments = vec![
        build_serve_flag(otti_infra::constant::SERVE_WORKFLOW_FLAG),
        directory_text.clone(),
        build_serve_flag(otti_infra::constant::SERVE_WRITE_TOKEN_FLAG),
        common::constant::SERVE_TEST_WRITE_TOKEN.to_string(),
    ];
    let (success, stdout, stderr) = run_serve_cli(&directory_text, &extra_arguments);
    assert!(!success);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains(otti_infra::constant::SERVE_WORKFLOW_CONFIGURATION_MESSAGE),
        "{}",
        stderr
    );
}
