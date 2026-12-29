//! Core render emitters against the Python engine's example outputs.

use otti_infra::config::{Config, load_config};
use otti_infra::constant as keys;
use otti_infra::render_emitters;

use crate::common;

/// Reads one expected rendered artifact of the example config.
fn read_expected_output(relative_path: &str) -> String {
    let path = common::constant::fixture_directory(common::constant::RENDERED_EXAMPLE_NAME)
        .join(relative_path);
    std::fs::read_to_string(&path).expect("expected rendered output exists")
}

/// Loads the synthetic example config.
fn load_example_config() -> (tempfile::TempDir, Config) {
    let (directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    (directory, config)
}

/// Renders the SSH config byte-identically to the Python engine.
#[test]
fn renders_ssh_config() {
    let (_directory, config) = load_example_config();
    let rendered = render_emitters::render_ssh_config(&config).expect("ssh config renders");
    assert_eq!(rendered, read_expected_output(keys::OUTPUT_SSH_CONFIG));
}

/// Renders the deploy hosts JSON byte-identically to the Python engine.
#[test]
fn renders_deploy_hosts_json() {
    let (_directory, config) = load_example_config();
    let rendered = render_emitters::render_deploy_hosts_json(&config).expect("deploy hosts render");
    assert_eq!(rendered, read_expected_output(keys::OUTPUT_HOSTS_JSON));
}

/// Renders the deploy sync hosts TSV byte-identically to the Python engine.
#[test]
fn renders_deploy_sync_hosts_tsv() {
    let (_directory, config) = load_example_config();
    let rendered =
        render_emitters::render_deploy_sync_hosts_tsv(&config).expect("sync hosts render");
    assert_eq!(rendered, read_expected_output(keys::OUTPUT_SYNC_HOSTS_TSV));
}

/// Renders the ingress hosts TSV byte-identically to the Python engine.
#[test]
fn renders_ingress_hosts_tsv() {
    let (_directory, config) = load_example_config();
    let rendered =
        render_emitters::render_ingress_hosts_tsv(&config).expect("ingress hosts render");
    assert_eq!(
        rendered,
        read_expected_output(keys::OUTPUT_INGRESS_HOSTS_TSV)
    );
}

/// Renders the routes JSON byte-identically to the Python engine.
#[test]
fn renders_routes_json() {
    let (_directory, config) = load_example_config();
    let rendered = render_emitters::render_routes_json(&config).expect("routes render");
    assert_eq!(rendered, read_expected_output(keys::OUTPUT_ROUTES_JSON));
}

/// Renders the Prometheus targets byte-identically to the Python engine.
#[test]
fn renders_targets_yaml() {
    let (_directory, config) = load_example_config();
    let rendered = render_emitters::render_targets_yaml(&config).expect("targets render");
    assert_eq!(rendered, read_expected_output(keys::OUTPUT_TARGETS_YML));
}

/// Renders YAML scalars via `serde_yaml` directly.
#[test]
fn renders_yaml_ambiguous_scalars_like_python() {
    let document = serde_json::json!({
        "plain_yes": "yes",
        "on_word": "on",
        "numeric": "123",
        "underscored": "1_000",
        "date": "2024-01-02",
        "colon": "x: y",
        "bool_key": "no",
        "items": ["no", "off", "1:30"],
        "yes": "value",
    });
    let rendered = render_emitters::yaml_document_text(&document).expect("yaml document renders");
    assert_eq!(
        rendered,
        "# Rendered from config/; do not edit.\nplain_yes: yes\non_word: on\nnumeric: '123'\nunderscored: 1_000\ndate: 2024-01-02\ncolon: 'x: y'\nbool_key: no\nitems:\n- no\n- off\n- 1:30\nyes: value\n"
    );
}

/// Renders near-miss numeric strings via `serde_yaml` directly.
#[test]
fn renders_yaml_near_miss_scalars_like_python() {
    let document = serde_json::json!({
        "mac": "02:00:00:00:00:31",
        "octal_plain": "08",
        "octal": "07",
        "sexagesimal": "1:30",
        "leading_zero_sex": "0:30",
        "datetime": "2024-01-02 10:00",
        "datetime_full": "2024-01-02T10:00:00",
        "float_plain_exp": "1.0e3",
        "float_exp": "1.0e+3",
    });
    let rendered = render_emitters::yaml_document_text(&document).expect("yaml document renders");
    assert_eq!(
        rendered,
        "# Rendered from config/; do not edit.\nmac: 02:00:00:00:00:31\noctal_plain: '08'\noctal: '07'\nsexagesimal: 1:30\nleading_zero_sex: 0:30\ndatetime: 2024-01-02 10:00\ndatetime_full: 2024-01-02T10:00:00\nfloat_plain_exp: '1.0e3'\nfloat_exp: '1.0e+3'\n"
    );
}

/// Renders actual booleans and nulls plain, and their string forms quoted.
#[test]
fn renders_yaml_non_string_scalars_plain() {
    let document = serde_json::json!({
        "flag": true,
        "off_flag": false,
        "empty": null,
        "string_true": "true",
        "string_null": "null",
        "word": "yes",
    });
    let rendered = render_emitters::yaml_document_text(&document).expect("yaml document renders");
    assert_eq!(
        rendered,
        "# Rendered from config/; do not edit.\nflag: true\noff_flag: false\nempty: null\nstring_true: 'true'\nstring_null: 'null'\nword: yes\n"
    );
}

/// Formats Prometheus scalars with YAML 1.1 word quoting and `serde_yaml` resolution.
#[test]
fn formats_yaml_scalars_like_python() {
    let cases = [
        ("on", "\"on\""),
        ("yes", "\"yes\""),
        ("08", "08"),
        ("1:30", "1:30"),
        ("07", "07"),
        ("app", "app"),
        ("1.0e3", "\"1.0e3\""),
        ("true", "\"true\""),
        ("2024-01-02", "2024-01-02"),
        ("a b", "\"a b\""),
        ("1_000", "1_000"),
        ("~", "\"~\""),
        ("null", "\"null\""),
        (".inf", "\".inf\""),
        ("-", "\"-\""),
        ("?", "\"?\""),
        (":", "\":\""),
        ("---", "\"---\""),
        ("...", "\"...\""),
        ("..", ".."),
        ("-foo", "-foo"),
        ("@foo", "\"@foo\""),
        ("%foo", "\"%foo\""),
        ("&foo", "\"&foo\""),
        ("foo:", "\"foo:\""),
        ("a@b", "a@b"),
        ("a&b", "a&b"),
        ("a:b", "a:b"),
    ];
    for (value, expected) in cases {
        assert_eq!(
            render_emitters::format_yaml_scalar(value),
            expected,
            "scalar {value:?}"
        );
    }
}

/// Renders multiline strings as YAML literal block scalars via `serde_yaml`.
#[test]
fn renders_yaml_multiline_scalars_like_python() {
    let document = serde_json::json!({
        "k": "a\nb",
        "nested": {"list": ["a\n\nb", "trailing\n", "x\ny\n\n"]},
    });
    let rendered = render_emitters::yaml_document_text(&document).expect("yaml document renders");
    assert_eq!(
        rendered,
        "# Rendered from config/; do not edit.\nk: |-\n  a\n  b\nnested:\n  list:\n  - |-\n    a\n\n    b\n  - |\n    trailing\n  - |+\n    x\n    y\n\n"
    );
}

/// Asserts a rendered artifact matches its golden fixture (semantically for YAML line-wrapping).
fn assert_rendered_matches(relative_path: &str, actual: &str) {
    let expected = read_expected_output(relative_path);
    if relative_path.ends_with(".yaml") || relative_path.ends_with(".yml") {
        let actual_value: serde_yaml::Value =
            serde_yaml::from_str(actual).expect("actual YAML parses");
        let expected_value: serde_yaml::Value =
            serde_yaml::from_str(&expected).expect("expected YAML parses");
        assert_eq!(actual_value, expected_value, "output {relative_path}");
    } else {
        assert_eq!(actual, expected, "output {relative_path}");
    }
}

/// Renders the Otti agent outputs matching the example fixtures.
#[test]
fn renders_otti_agent_outputs() {
    let (_directory, config) = load_example_config();
    let outputs =
        render_emitters::render_otti_agent_outputs(&config).expect("agent outputs render");
    for (relative_path, text) in &outputs {
        assert_rendered_matches(relative_path, text);
    }
    assert_eq!(
        outputs.len(),
        3,
        "two agent hosts plus the inventory render"
    );
}

/// Renders the whole example config matching the golden fixtures.
#[test]
fn renders_all_example_outputs_byte_identically() {
    let (_directory, config) = load_example_config();
    let outputs =
        render_emitters::render_all(&config, &common::repository_root()).expect("example renders");
    assert_eq!(outputs.len(), 18);
    for (relative_path, text) in &outputs {
        assert_rendered_matches(relative_path, text);
    }
}

/// Builds one small rendered-output set for `write_outputs` tests.
fn small_outputs() -> render_emitters::RenderedOutputs {
    let mut outputs = render_emitters::RenderedOutputs::new();
    outputs.insert("a/b.txt".to_string(), "nested\n".to_string());
    outputs.insert("c.txt".to_string(), "top\n".to_string());
    outputs
}

/// Writes outputs into a fresh nested directory, sorted by path.
#[test]
fn writes_outputs_into_new_directory() {
    let directory = tempfile::tempdir().expect("tempdir");
    let out_directory = directory.path().join("out");
    let written =
        render_emitters::write_outputs(&small_outputs(), &out_directory).expect("outputs write");
    assert_eq!(written, ["a/b.txt", "c.txt"]);
    assert_eq!(
        std::fs::read_to_string(out_directory.join("a/b.txt")).expect("nested output"),
        "nested\n"
    );
    assert_eq!(
        std::fs::read_to_string(out_directory.join("c.txt")).expect("top output"),
        "top\n"
    );
}

/// Refuses to write into a non-empty output directory.
#[test]
fn refuses_non_empty_output_directory() {
    let directory = tempfile::tempdir().expect("tempdir");
    std::fs::write(directory.path().join("existing.txt"), "old").expect("seed file");
    let error = render_emitters::write_outputs(&small_outputs(), directory.path())
        .expect_err("non-empty directory refused");
    assert!(
        error.to_string().contains("output directory is not empty"),
        "{error}"
    );
}

/// Refuses a symlinked output directory.
#[test]
fn refuses_symlinked_output_directory() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("real");
    std::fs::create_dir(&target).expect("create target dir");
    let link = directory.path().join("link");
    std::os::unix::fs::symlink(&target, &link).expect("create dir symlink");
    let error = render_emitters::write_outputs(&small_outputs(), &link)
        .expect_err("symlinked directory refused");
    assert!(
        error.to_string().contains("output path is a symlink"),
        "{error}"
    );
}

/// Refuses a symlinked component inside an empty output directory.
#[test]
fn refuses_symlinked_output_component() {
    let directory = tempfile::tempdir().expect("tempdir");
    let elsewhere = directory.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).expect("create elsewhere dir");
    let out_directory = directory.path().join("out");
    std::fs::create_dir(&out_directory).expect("create out dir");
    std::os::unix::fs::symlink(&elsewhere, out_directory.join("a"))
        .expect("create component symlink");
    let error = render_emitters::write_outputs(&small_outputs(), &out_directory)
        .expect_err("symlinked component refused");
    assert!(
        error.to_string().contains("output path is a symlink"),
        "{error}"
    );
}

/// Refuses an output path escaping the output directory.
#[test]
fn refuses_escaping_output_path() {
    let directory = tempfile::tempdir().expect("tempdir");
    let mut outputs = render_emitters::RenderedOutputs::new();
    outputs.insert("../escape.txt".to_string(), "bad\n".to_string());
    let error = render_emitters::write_outputs(&outputs, &directory.path().join("out"))
        .expect_err("escaping path refused");
    assert!(error.to_string().contains("invalid output path"), "{error}");
}

/// Refuses a symlinked output directory spelled with a trailing slash.
#[test]
fn refuses_symlinked_output_directory_with_trailing_slash() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("real");
    std::fs::create_dir(&target).expect("create target dir");
    let link = directory.path().join("link");
    std::os::unix::fs::symlink(&target, &link).expect("create dir symlink");
    let mut slashed = link.clone();
    slashed.push("");
    let error = render_emitters::write_outputs(&small_outputs(), &slashed)
        .expect_err("trailing-slash symlink refused");
    assert!(
        error.to_string().contains("output path is a symlink"),
        "{error}"
    );
    assert!(
        !target.join("a/b.txt").exists(),
        "symlink target stays untouched"
    );
}

/// Refuses the `.` output path like Python's empty-parts check.
#[test]
fn refuses_dot_output_path() {
    let directory = tempfile::tempdir().expect("tempdir");
    let mut outputs = render_emitters::RenderedOutputs::new();
    outputs.insert(".".to_string(), "bad\n".to_string());
    let error = render_emitters::write_outputs(&outputs, &directory.path().join("out"))
        .expect_err("dot output path refused");
    assert!(error.to_string().contains("invalid output path"), "{error}");
}

/// Writes a file path spelled with a trailing separator like Python.
#[test]
fn writes_output_path_with_trailing_separator() {
    let directory = tempfile::tempdir().expect("tempdir");
    let out_directory = directory.path().join("out");
    let mut outputs = render_emitters::RenderedOutputs::new();
    outputs.insert("a.txt/".to_string(), "slash\n".to_string());
    let written = render_emitters::write_outputs(&outputs, &out_directory)
        .expect("trailing-separator path writes");
    assert_eq!(written, ["a.txt/"]);
    assert_eq!(
        std::fs::read_to_string(out_directory.join("a.txt")).expect("written file"),
        "slash\n"
    );
}
