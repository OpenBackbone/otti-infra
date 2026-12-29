//! Workload render emitters against the Python engine's example outputs.

use otti_infra::config::{Config, load_config};
use otti_infra::constant as keys;
use otti_infra::render_workloads;
use serde_json::Value;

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

/// Returns the fake repository root holding the Alloy template fixture.
fn repository_root() -> std::path::PathBuf {
    common::constant::fixture_directory(common::constant::REPOSITORY_EXAMPLE_NAME)
}

/// Builds the demo workload's expected env output path.
fn demo_env_path() -> String {
    format!(
        "{}{}{}{}",
        keys::OUTPUT_WORKLOAD_PREFIX,
        common::constant::DEMO_PROJECT,
        keys::PATH_SEPARATOR,
        keys::OUTPUT_WORKLOAD_ENV_FILENAME
    )
}

/// Builds the demo workload's expected override output path.
fn demo_override_path() -> String {
    format!(
        "{}{}{}{}",
        keys::OUTPUT_WORKLOAD_PREFIX,
        common::constant::DEMO_PROJECT,
        keys::PATH_SEPARATOR,
        keys::OUTPUT_WORKLOAD_OVERRIDE_FILENAME
    )
}

/// Renders the demo workload env byte-identically to the Python engine.
#[test]
fn renders_workload_env() {
    let (_directory, config) = load_example_config();
    let rendered = render_workloads::render_workload_env(
        &config,
        &repository_root(),
        common::constant::DEMO_PROJECT,
    )
    .expect("workload env renders");
    assert_eq!(rendered, read_expected_output(&demo_env_path()));
}

/// Renders the demo Compose override byte-identically to the Python engine.
#[test]
fn renders_workload_override() {
    let (_directory, config) = load_example_config();
    let rendered =
        render_workloads::build_workload_override_dict(&config, common::constant::DEMO_PROJECT)
            .expect("workload override renders")
            .expect("demo override exists");
    assert_eq!(
        render_workloads::yaml_document_text(&rendered).expect("override yaml renders"),
        read_expected_output(&demo_override_path())
    );
}

/// Renders the public Alloy config byte-identically to the Python engine.
#[test]
fn renders_public_alloy() {
    let (_directory, config) = load_example_config();
    let rendered =
        render_workloads::render_public_alloy(&config, &repository_root()).expect("alloy renders");
    assert_eq!(
        rendered,
        read_expected_output(keys::OUTPUT_AGENT_PUBLIC_ALLOY)
    );
}

/// Renders every workload output byte-identically to the Python engine.
#[test]
fn renders_workload_outputs() {
    let (_directory, config) = load_example_config();
    let outputs = render_workloads::render_workload_outputs(&config, &repository_root())
        .expect("outputs render");
    assert_eq!(outputs.len(), 3, "three workload artifacts render");
    for (relative_path, text) in &outputs {
        assert_eq!(
            text,
            &read_expected_output(relative_path),
            "output {}",
            relative_path
        );
    }
}

/// Renders the Prometheus config byte-identically to the Python engine.
#[test]
fn renders_observability_prometheus() {
    let (_directory, mut config) = load_example_config();
    let demo = config.workloads[common::constant::DEMO_PROJECT].clone();
    config
        .workloads
        .insert(keys::OBSERVABILITY_PROJECT.to_string(), demo);
    let rendered =
        render_workloads::render_observability_prometheus(&config).expect("prometheus renders");
    assert_eq!(
        rendered,
        read_expected_output(keys::OUTPUT_OBSERVABILITY_PROMETHEUS)
    );
}

/// Returns the expected `service.yaml` path of one blueprint fixture.
fn blueprint_manifest_path(project: &str) -> String {
    repository_root()
        .join(keys::PLATFORM_BLUEPRINTS_PATH)
        .join(project)
        .join(keys::SERVICE_MANIFEST_FILENAME)
        .display()
        .to_string()
}

/// Fails with the Python message on an integer blueprint env key.
#[test]
fn rejects_numeric_blueprint_env_key() {
    let (_directory, config) = load_example_config();
    let project = common::constant::NUMERIC_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("numeric env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `123`",
            blueprint_manifest_path(project)
        )
    );
}

/// Fails with the Python message on a flow-style integer blueprint env key.
#[test]
fn rejects_flow_numeric_blueprint_env_key() {
    let (_directory, config) = load_example_config();
    let project = common::constant::FLOW_NUMERIC_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("flow numeric env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `123`",
            blueprint_manifest_path(project)
        )
    );
}

/// Fails with the Python message on a plain `yes` blueprint env value.
#[test]
fn rejects_boolean_blueprint_env_value() {
    let (_directory, config) = load_example_config();
    let project = common::constant::BOOLEAN_ENV_VALUE_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("boolean env value fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: env `{}` must be a string",
            blueprint_manifest_path(project),
            common::constant::SAMPLE_ENV_KEY
        )
    );
}

/// Accepts a quoted `yes` blueprint env value as a string.
#[test]
fn accepts_quoted_blueprint_env_value() {
    let (_directory, config) = load_example_config();
    let values = render_workloads::blueprint_env_values(
        &config,
        &repository_root(),
        common::constant::QUOTED_ENV_VALUE_BLUEPRINT,
    )
    .expect("quoted env value loads");
    assert_eq!(
        values
            .get(common::constant::SAMPLE_ENV_KEY)
            .and_then(Value::as_str),
        Some("yes")
    );
}

/// Decodes a `!!binary` env key padded before its data like Python.
#[test]
fn decodes_binary_env_key_with_leading_padding() {
    let (_directory, config) = load_example_config();
    let project = common::constant::MISPLACED_PADDING_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("leading-padding binary env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `b'a'`",
            blueprint_manifest_path(project)
        )
    );
}

/// Decodes a `!!binary` env key padded inside its data like Python.
#[test]
fn decodes_binary_env_key_with_inner_padding() {
    let (_directory, config) = load_example_config();
    let project = common::constant::INNER_PADDING_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("inner-padding binary env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `b'a'`",
            blueprint_manifest_path(project)
        )
    );
}

/// Escapes quote bytes with one backslash in a `!!binary` env key.
#[test]
fn escapes_quote_bytes_in_binary_env_key() {
    let (_directory, config) = load_example_config();
    let project = common::constant::QUOTE_BYTES_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("quote-bytes binary env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `b'\\'\"'`",
            blueprint_manifest_path(project)
        )
    );
}

/// Decodes data after a pending pad in a `!!binary` env key like Python.
#[test]
fn decodes_binary_env_key_after_pending_pad() {
    let (_directory, config) = load_example_config();
    let project = common::constant::PENDING_PAD_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("pending-pad binary env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `b'a\\x00'`",
            blueprint_manifest_path(project)
        )
    );
}

/// Decodes two data characters after a pending pad in a `!!binary` env key.
#[test]
fn decodes_binary_env_key_after_pending_pad_more() {
    let (_directory, config) = load_example_config();
    let project = common::constant::PENDING_PAD_MORE_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("pending-pad-more binary env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `b'a\\x00B'`",
            blueprint_manifest_path(project)
        )
    );
}

/// Fails with the Python message on a `!!binary` blueprint env value.
#[test]
fn rejects_binary_blueprint_env_value() {
    let (_directory, config) = load_example_config();
    let project = common::constant::BINARY_ENV_VALUE_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("binary env value fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: env `{}` must be a string",
            blueprint_manifest_path(project),
            common::constant::SAMPLE_ENV_KEY
        )
    );
}

/// Names the decoded bytes of a `!!binary` blueprint env key like Python.
#[test]
fn rejects_binary_blueprint_env_key() {
    let (_directory, config) = load_example_config();
    let project = common::constant::BINARY_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("binary env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `b'a'`",
            blueprint_manifest_path(project)
        )
    );
}

/// Fails the manifest read on malformed `!!binary` padding like Python.
#[test]
fn rejects_malformed_binary_blueprint_env_value() {
    let (_directory, config) = load_example_config();
    let project = common::constant::MALFORMED_BINARY_ENV_VALUE_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("malformed binary env value fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: cannot read service manifest: failed to decode base64 data: Incorrect padding",
            blueprint_manifest_path(project)
        )
    );
}

/// Fails with the Python message on a `!!bool` blueprint env value.
#[test]
fn rejects_tagged_boolean_blueprint_env_value() {
    let (_directory, config) = load_example_config();
    let project = common::constant::TAGGED_BOOLEAN_ENV_VALUE_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("tagged boolean env value fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: env `{}` must be a string",
            blueprint_manifest_path(project),
            common::constant::FLAG_ENV_KEY
        )
    );
}

/// Fails with the Python message on a `!!int` blueprint env value.
#[test]
fn rejects_tagged_integer_blueprint_env_value() {
    let (_directory, config) = load_example_config();
    let project = common::constant::TAGGED_INTEGER_ENV_VALUE_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("tagged integer env value fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: env `{}` must be a string",
            blueprint_manifest_path(project),
            common::constant::SAMPLE_ENV_KEY
        )
    );
}

/// Accepts a `!!str` blueprint env value as a string.
#[test]
fn accepts_tagged_string_blueprint_env_value() {
    let (_directory, config) = load_example_config();
    let values = render_workloads::blueprint_env_values(
        &config,
        &repository_root(),
        common::constant::TAGGED_STRING_ENV_VALUE_BLUEPRINT,
    )
    .expect("tagged string env value loads");
    assert_eq!(
        values
            .get(common::constant::SAMPLE_ENV_KEY)
            .and_then(Value::as_str),
        Some("yes")
    );
}

/// Fails with the Python message on a `!!int` blueprint env key.
#[test]
fn rejects_tagged_integer_blueprint_env_key() {
    let (_directory, config) = load_example_config();
    let project = common::constant::TAGGED_INTEGER_ENV_KEY_BLUEPRINT;
    let error = render_workloads::blueprint_env_values(&config, &repository_root(), project)
        .expect_err("tagged integer env key fails");
    assert_eq!(
        error.to_string(),
        format!(
            "{}: invalid env key `123`",
            blueprint_manifest_path(project)
        )
    );
}

/// Fails when a workload env value names an unknown template reference.
#[test]
fn rejects_unknown_template_reference() {
    let (_directory, mut config) = load_example_config();
    let demo = config
        .workloads
        .get_mut(common::constant::DEMO_PROJECT)
        .expect("demo workload");
    demo.as_object_mut()
        .expect("demo mapping")
        .get_mut(keys::ENV_KEY)
        .and_then(Value::as_object_mut)
        .expect("demo env mapping")
        .insert(
            common::constant::TEMPLATE_TEST_ENV_KEY.to_string(),
            Value::String(common::constant::UNKNOWN_TEMPLATE_REFERENCE.to_string()),
        );
    let error = render_workloads::render_workload_env(
        &config,
        &repository_root(),
        common::constant::DEMO_PROJECT,
    )
    .expect_err("unknown template reference fails");
    assert_eq!(
        error.to_string(),
        "workload `demo` env `TEMPLATE_TEST` reference `{bogus}`: unknown reference"
    );
}
