//! Workload render emitters against the Python engine's example outputs.

use otti_infra::config::Config;
use otti_infra::constant as keys;
use otti_infra::render_workloads;
use serde_json::Value;

use crate::common;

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

/// Renders the demo workload env and compares it with one fixture directory.
fn assert_demo_env(fixture_name: &str, config: &Config) {
    let rendered = render_workloads::render_workload_env(
        config,
        &common::repository_root(),
        common::constant::DEMO_PROJECT,
    )
    .expect("workload env renders");
    assert_eq!(
        rendered,
        common::read_expected_output(fixture_name, &demo_env_path())
    );
}

/// Renders the demo workload env byte-identically to the Python engine.
#[test]
fn renders_workload_env() {
    let (_directory, config) = common::load_example_config(None);
    assert_demo_env(common::constant::RENDERED_EXAMPLE_NAME, &config);
}

/// Resolves every template reference kind byte-identically to the Python engine.
#[test]
fn renders_workload_env_with_template_references() {
    let (_directory, config) =
        common::load_example_config(Some(common::constant::WORKLOAD_TEMPLATE_ENV_VARIANT));
    assert_demo_env(
        common::constant::RENDERED_WORKLOAD_TEMPLATE_ENV_NAME,
        &config,
    );
}

/// Renders the demo Compose override byte-identically to the Python engine.
#[test]
fn renders_workload_override() {
    let (_directory, config) = common::load_example_config(None);
    let rendered =
        render_workloads::build_workload_override_dict(&config, common::constant::DEMO_PROJECT)
            .expect("workload override renders")
            .expect("demo override exists");
    assert_eq!(
        render_workloads::yaml_document_text(&rendered).expect("override yaml renders"),
        common::read_expected_output(
            common::constant::RENDERED_EXAMPLE_NAME,
            &demo_override_path()
        )
    );
}

/// Renders the public Alloy config byte-identically to the Python engine.
#[test]
fn renders_public_alloy() {
    let (_directory, config) = common::load_example_config(None);
    let rendered = render_workloads::render_public_alloy(&config, &common::repository_root())
        .expect("alloy renders");
    assert_eq!(
        rendered,
        common::read_expected_output(
            common::constant::RENDERED_EXAMPLE_NAME,
            keys::OUTPUT_AGENT_PUBLIC_ALLOY
        )
    );
}

/// Renders every workload output byte-identically to the Python engine.
#[test]
fn renders_workload_outputs() {
    let (_directory, config) = common::load_example_config(None);
    let outputs = render_workloads::render_workload_outputs(&config, &common::repository_root())
        .expect("outputs render");
    assert_eq!(outputs.len(), 3, "three workload artifacts render");
    for (relative_path, text) in &outputs {
        assert_eq!(
            text,
            &common::read_expected_output(common::constant::RENDERED_EXAMPLE_NAME, relative_path),
            "output {}",
            relative_path
        );
    }
}

/// Renders the Prometheus config byte-identically to the Python engine.
#[test]
fn renders_observability_prometheus() {
    let (_directory, mut config) = common::load_example_config(None);
    let demo = config.workloads[common::constant::DEMO_PROJECT].clone();
    config
        .workloads
        .insert(keys::OBSERVABILITY_PROJECT.to_string(), demo);
    let rendered =
        render_workloads::render_observability_prometheus(&config).expect("prometheus renders");
    assert_eq!(
        rendered,
        common::read_expected_output(
            common::constant::RENDERED_EXAMPLE_NAME,
            keys::OUTPUT_OBSERVABILITY_PROMETHEUS
        )
    );
}

/// Returns the expected `service.yaml` path of one blueprint fixture.
fn blueprint_manifest_path(project: &str) -> String {
    common::repository_root()
        .join(keys::PLATFORM_BLUEPRINTS_PATH)
        .join(project)
        .join(keys::SERVICE_MANIFEST_FILENAME)
        .display()
        .to_string()
}

/// Asserts a blueprint env manifest fails with the given message suffix.
fn assert_blueprint_env_error(project: &str, suffix: &str) {
    let (_directory, config) = common::load_example_config(None);
    let error =
        render_workloads::blueprint_env_values(&config, &common::repository_root(), project)
            .expect_err("blueprint env fails");
    assert_eq!(
        error.to_string(),
        format!("{}: {suffix}", blueprint_manifest_path(project))
    );
}

/// Rejects an integer blueprint env key via `YamlValue::convert_to_json`.
#[test]
fn rejects_numeric_blueprint_env_key() {
    assert_blueprint_env_error(
        common::constant::NUMERIC_ENV_KEY_BLUEPRINT,
        "cannot read service manifest: mapping key is not a string: Number(123)",
    );
}

/// Rejects a flow-style integer blueprint env key via `YamlValue::convert_to_json`.
#[test]
fn rejects_flow_numeric_blueprint_env_key() {
    assert_blueprint_env_error(
        common::constant::FLOW_NUMERIC_ENV_KEY_BLUEPRINT,
        "cannot read service manifest: mapping key is not a string: Number(123)",
    );
}

/// Asserts a blueprint env manifest loads `SAMPLE_ENV_KEY` with the expected string value.
fn assert_blueprint_env_value(project: &str, expected: &str) {
    let (_directory, config) = common::load_example_config(None);
    let values =
        render_workloads::blueprint_env_values(&config, &common::repository_root(), project)
            .expect("blueprint env value loads");
    assert_eq!(
        values
            .get(common::constant::SAMPLE_ENV_KEY)
            .and_then(Value::as_str),
        Some(expected)
    );
}

/// Under YAML 1.2 (`serde_yaml`), a plain `yes` env value is a string.
#[test]
fn accepts_yaml_11_yes_blueprint_env_value_as_string() {
    assert_blueprint_env_value(common::constant::BOOLEAN_ENV_VALUE_BLUEPRINT, "yes");
}

/// Accepts a quoted `yes` blueprint env value as a string.
#[test]
fn accepts_quoted_blueprint_env_value() {
    assert_blueprint_env_value(common::constant::QUOTED_ENV_VALUE_BLUEPRINT, "yes");
}

/// Rejects a `!!binary` env key with leading padding as an invalid env key.
#[test]
fn decodes_binary_env_key_with_leading_padding() {
    assert_blueprint_env_error(
        common::constant::MISPLACED_PADDING_ENV_KEY_BLUEPRINT,
        "invalid env key `=YQ==`",
    );
}

/// Rejects a `!!binary` env key with inner padding as an invalid env key.
#[test]
fn decodes_binary_env_key_with_inner_padding() {
    assert_blueprint_env_error(
        common::constant::INNER_PADDING_ENV_KEY_BLUEPRINT,
        "invalid env key `Y=Q==`",
    );
}

/// Rejects a `!!binary` env key carrying quote bytes as an invalid env key.
#[test]
fn escapes_quote_bytes_in_binary_env_key() {
    assert_blueprint_env_error(
        common::constant::QUOTE_BYTES_ENV_KEY_BLUEPRINT,
        "invalid env key `JyI=`",
    );
}

/// Rejects a `!!binary` env key with a pending pad as an invalid env key.
#[test]
fn decodes_binary_env_key_after_pending_pad() {
    assert_blueprint_env_error(
        common::constant::PENDING_PAD_ENV_KEY_BLUEPRINT,
        "invalid env key `YQ=A=`",
    );
}

/// Rejects a `!!binary` env key with trailing data after a pad as an invalid env key.
#[test]
fn decodes_binary_env_key_after_pending_pad_more() {
    assert_blueprint_env_error(
        common::constant::PENDING_PAD_MORE_ENV_KEY_BLUEPRINT,
        "invalid env key `YQ=BC`",
    );
}

/// Under `serde_yaml`, `!!binary` env values deserialize as their raw string text.
#[test]
fn rejects_binary_blueprint_env_value() {
    assert_blueprint_env_value(common::constant::BINARY_ENV_VALUE_BLUEPRINT, "YQ==");
}

/// Rejects a `!!binary` blueprint env key as an invalid env key.
#[test]
fn rejects_binary_blueprint_env_key() {
    assert_blueprint_env_error(
        common::constant::BINARY_ENV_KEY_BLUEPRINT,
        "invalid env key `YQ==`",
    );
}

/// Under `serde_yaml`, malformed `!!binary` env values deserialize as raw strings.
#[test]
fn rejects_malformed_binary_blueprint_env_value() {
    assert_blueprint_env_value(common::constant::MALFORMED_BINARY_ENV_VALUE_BLUEPRINT, "YQ");
}

/// Rejects a `!!bool` blueprint env value carrying a YAML 1.1 word.
#[test]
fn rejects_tagged_boolean_blueprint_env_value() {
    assert_blueprint_env_error(
        common::constant::TAGGED_BOOLEAN_ENV_VALUE_BLUEPRINT,
        "cannot read service manifest: env.FLAG: invalid value: string \"yes\", expected a boolean at line 2 column 9",
    );
}

/// Fails with the Python message on a `!!int` blueprint env value.
#[test]
fn rejects_tagged_integer_blueprint_env_value() {
    let (_directory, config) = common::load_example_config(None);
    let project = common::constant::TAGGED_INTEGER_ENV_VALUE_BLUEPRINT;
    let error =
        render_workloads::blueprint_env_values(&config, &common::repository_root(), project)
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
    assert_blueprint_env_value(common::constant::TAGGED_STRING_ENV_VALUE_BLUEPRINT, "yes");
}

/// Rejects a `!!int` blueprint env key via `YamlValue::convert_to_json`.
#[test]
fn rejects_tagged_integer_blueprint_env_key() {
    assert_blueprint_env_error(
        common::constant::TAGGED_INTEGER_ENV_KEY_BLUEPRINT,
        "cannot read service manifest: mapping key is not a string: Number(123)",
    );
}

/// Fails when a workload env value names an unknown template reference.
#[test]
fn rejects_unknown_template_reference() {
    let (_directory, mut config) = common::load_example_config(None);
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
        &common::repository_root(),
        common::constant::DEMO_PROJECT,
    )
    .expect_err("unknown template reference fails");
    assert_eq!(
        error.to_string(),
        "workload `demo` env `TEMPLATE_TEST` reference `{bogus}`: unknown reference"
    );
}
