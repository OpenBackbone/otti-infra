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

/// Renders YAML 1.1-ambiguous strings single-quoted, like PyYAML.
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
        "# Rendered from config/; do not edit.\nplain_yes: 'yes'\non_word: 'on'\nnumeric: '123'\nunderscored: '1_000'\ndate: '2024-01-02'\ncolon: 'x: y'\nbool_key: 'no'\nitems:\n- 'no'\n- 'off'\n- '1:30'\n'yes': value\n"
    );
}

/// Renders near-miss numeric strings plain, exactly where PyYAML does.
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
        "# Rendered from config/; do not edit.\nmac: 02:00:00:00:00:31\noctal_plain: 08\noctal: '07'\nsexagesimal: '1:30'\nleading_zero_sex: 0:30\ndatetime: 2024-01-02 10:00\ndatetime_full: '2024-01-02T10:00:00'\nfloat_plain_exp: 1.0e3\nfloat_exp: '1.0e+3'\n"
    );
}

/// Renders multiline strings single-quoted folded, like PyYAML.
#[test]
fn renders_yaml_multiline_scalars_like_python() {
    let document = serde_json::json!({
        "k": "a\nb",
        "nested": {"list": ["a\n\nb", "trailing\n", "x\ny\n\n"]},
    });
    let rendered = render_emitters::yaml_document_text(&document).expect("yaml document renders");
    assert_eq!(
        rendered,
        "# Rendered from config/; do not edit.\nk: 'a\n\n  b'\nnested:\n  list:\n  - 'a\n\n\n    b'\n  - 'trailing\n\n    '\n  - 'x\n\n    y\n\n\n    '\n"
    );
}

/// Renders the Otti agent outputs byte-identically to the Python engine.
#[test]
fn renders_otti_agent_outputs() {
    let (_directory, config) = load_example_config();
    let outputs =
        render_emitters::render_otti_agent_outputs(&config).expect("agent outputs render");
    for (relative_path, text) in &outputs {
        assert_eq!(
            text,
            &read_expected_output(relative_path),
            "output {relative_path}"
        );
    }
    assert_eq!(
        outputs.len(),
        3,
        "two agent hosts plus the inventory render"
    );
}
