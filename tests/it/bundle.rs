//! Deployment bundles through the public API, against Python oracle fixtures.

use otti_infra::bundle::{
    Bundle, build_bundle, get_hook_path, merge_env, parse_env, select_compose_file,
    validate_env_keys, validate_relative_path,
};
use otti_infra::config::{Config, load_config};
use otti_infra::constant::{
    BUNDLE_EXECUTABLE_MODE, BUNDLE_FILE_MODE, OUTPUT_WORKLOAD_ENV_FILENAME, OUTPUT_WORKLOAD_PREFIX,
    PATH_SEPARATOR, TARGET_KIND_INGRESS, TARGET_KIND_WORKLOAD, WORKLOAD_MODE_PIPELINE,
};
use otti_infra::render_emitters::RenderedOutputs;
use otti_infra::render_workloads::ManifestValue;
use otti_infra::topology::Target;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::common;
use crate::common::constant as test_keys;

/// Builds the demo workload bundle and matches the Python oracle inventory.
#[test]
fn builds_demo_workload_bundle_matching_python() {
    let config = load_bundle_config();
    let outputs = read_rendered_outputs();
    let bundle = build_bundle(&config, &get_bundle_root(), &build_demo_target(), &outputs)
        .expect("demo bundle builds");
    assert_eq!(
        bundle.get_managed_paths(),
        [
            ".env.rendered",
            "compose.override.yaml",
            "compose.yaml",
            "hooks/pre-deploy.sh",
            "service.yaml"
        ]
    );
    assert_eq!(bundle.modes["hooks/pre-deploy.sh"], BUNDLE_EXECUTABLE_MODE);
    assert_eq!(bundle.modes["compose.yaml"], BUNDLE_FILE_MODE);
    assert_eq!(
        bundle.get_manifest_text(),
        ".env.rendered\ncompose.override.yaml\ncompose.yaml\nhooks/pre-deploy.sh\nservice.yaml\n"
    );
    let rendered_env = read_rendered_text(&build_demo_env_key());
    assert_eq!(
        bundle.get_env_rendered_text().expect("env text reads"),
        Some(rendered_env)
    );
    assert_eq!(
        bundle.get_host_env_path(),
        Some("/data/demo/.env".to_string())
    );
    assert_eq!(
        bundle.get_env_keys().expect("env keys read"),
        ["DEMO_KEY".to_string()]
    );
    assert_eq!(
        select_compose_file(&bundle).expect("compose file selects"),
        "compose.yaml"
    );
    assert_eq!(
        get_hook_path(&bundle, "pre").expect("pre hook resolves"),
        Some("hooks/pre-deploy.sh".to_string())
    );
    assert_eq!(
        get_hook_path(&bundle, "post").expect("post hook resolves"),
        None
    );
    assert_eq!(bundle.build_tar_bytes(), read_tar_case("demo"));
}

/// Builds the Traefik ingress bundle and matches the Python oracle inventory.
#[test]
fn builds_traefik_ingress_bundle_matching_python() {
    let config = load_bundle_config();
    let outputs = read_rendered_outputs();
    let target = Target {
        kind: TARGET_KIND_INGRESS.to_string(),
        name: "traefik".to_string(),
        host_id: "control-01".to_string(),
        host_alias: None,
        group: Some("routing".to_string()),
        mode: WORKLOAD_MODE_PIPELINE.to_string(),
    };
    let bundle = build_bundle(&config, &get_bundle_root(), &target, &outputs)
        .expect("traefik bundle builds");
    assert_eq!(
        bundle.get_managed_paths(),
        [
            ".env.rendered",
            "compose.yaml",
            "dynamic/app.yaml",
            "dynamic/edge.yaml",
            "traefik.yml"
        ]
    );
    assert_eq!(
        bundle.files["dynamic/app.yaml"],
        read_rendered_text("ingress/traefik/app.yaml").into_bytes()
    );
    assert_eq!(bundle.get_host_env_path(), None);
    assert_eq!(bundle.build_tar_bytes(), read_tar_case("traefik"));
}

/// Renders the env of a manual-mode workload from its blueprint when the
/// renderer emitted none.
#[test]
fn renders_manual_workload_env_from_blueprint() {
    let (_directory, config_directory) =
        common::build_example_config(Some(test_keys::MANUAL_DEMO_VARIANT));
    let mut config = load_config(&config_directory).expect("manual config loads");
    config.blueprint_directories = vec![get_bundle_blueprints()];
    let mut outputs = read_rendered_outputs();
    outputs.remove(&build_demo_env_key());
    let bundle = build_bundle(&config, &get_bundle_root(), &build_demo_target(), &outputs)
        .expect("manual demo bundle builds");
    assert_eq!(
        bundle.get_env_rendered_text().expect("env text reads"),
        Some(test_keys::DEMO_MANUAL_ENV_TEXT.to_string())
    );
}

/// Produces tar bytes identical to Python `tarfile.PAX_FORMAT` output.
#[test]
fn tar_bytes_match_python_cases() {
    let mut short = build_test_bundle();
    short
        .add_file("a.txt", b"hello\n", BUNDLE_FILE_MODE)
        .expect("adds");
    assert_eq!(short.build_tar_bytes(), read_tar_case("short"));

    let mut executable = build_test_bundle();
    executable
        .add_file("run.sh", b"#!/bin/sh\necho hi\n", BUNDLE_EXECUTABLE_MODE)
        .expect("adds");
    executable
        .add_file("notes.txt", b"n\n", 0o600)
        .expect("adds");
    assert_eq!(executable.build_tar_bytes(), read_tar_case("executable"));

    let long_name = read_tar_case_name("long-name");
    let mut long = build_test_bundle();
    long.add_file(&long_name, b"x", BUNDLE_FILE_MODE)
        .expect("adds");
    assert_eq!(long.build_tar_bytes(), read_tar_case("long-name"));

    let unicode_name = read_tar_case_name("unicode-name");
    let unicode_content = unicode_name
        .strip_suffix(test_keys::TEXT_FILE_EXTENSION)
        .expect("unicode name has a text extension");
    let mut unicode = build_test_bundle();
    unicode
        .add_file(&unicode_name, unicode_content.as_bytes(), BUNDLE_FILE_MODE)
        .expect("adds");
    assert_eq!(unicode.build_tar_bytes(), read_tar_case("unicode-name"));

    let mut masked = build_test_bundle();
    masked
        .add_file("masked.bin", b"\x00\x01", 0o1777)
        .expect("adds");
    assert_eq!(masked.modes["masked.bin"], 0o777);
    assert_eq!(masked.build_tar_bytes(), read_tar_case("masked-mode"));

    let empty = build_test_bundle();
    assert_eq!(empty.build_tar_bytes(), read_tar_case("empty"));
}

/// Rejects unsafe and duplicate bundle paths with the Python messages.
#[test]
fn rejects_unsafe_and_duplicate_bundle_paths() {
    assert_eq!(
        validate_relative_path("")
            .expect_err("empty path fails")
            .to_string(),
        "bundle path must be a non-empty string"
    );
    for unsafe_path in ["/abs", "a\\b", "a//b", "a/./b", "a/../b", "../x"] {
        assert_eq!(
            validate_relative_path(unsafe_path)
                .expect_err("unsafe path fails")
                .to_string(),
            format!("unsafe bundle path `{}`", unsafe_path)
        );
    }
    assert_eq!(
        validate_relative_path("a\nb")
            .expect_err("line break fails")
            .to_string(),
        "bundle path contains a line break: 'a\\nb'"
    );
    assert_eq!(
        validate_relative_path("a\nb\u{200b}")
            .expect_err("format character fails")
            .to_string(),
        "bundle path contains a line break: 'a\\nb\\u200b'"
    );
    assert_eq!(
        validate_relative_path("ok/path.txt").expect("safe path passes"),
        "ok/path.txt"
    );
    let mut bundle = build_test_bundle();
    bundle
        .add_file("a.txt", b"one", BUNDLE_FILE_MODE)
        .expect("adds");
    assert_eq!(
        bundle
            .add_file("a.txt", b"two", BUNDLE_FILE_MODE)
            .expect_err("duplicate fails")
            .to_string(),
        "target `demo` has duplicate bundle path `a.txt`"
    );
}

/// Parses env text like the Python engine, preserving raw values.
#[test]
fn parses_env_files() {
    let basic = parse_env("# c\n\nA=1\nB=two\n").expect("basic parses");
    assert_eq!(basic["A"], "1");
    assert_eq!(basic["B"], "two");
    assert_eq!(
        parse_env("A=\"hello\" # note\n").expect("quoted parses")["A"],
        "\"hello\" # note"
    );
    assert_eq!(parse_env("A='x y'\n").expect("single parses")["A"], "'x y'");
    assert_eq!(
        parse_env("A=a#b\n").expect("attached hash parses")["A"],
        "a#b"
    );
    assert_eq!(
        parse_env("A=a #b\n").expect("spaced hash parses")["A"],
        "a #b"
    );
    let multiline = parse_env("A=\"line1\nline2\"\nB=2\n").expect("multiline parses");
    assert_eq!(multiline["A"], "\"line1\nline2\"");
    assert_eq!(multiline["B"], "2");
    let single_multiline = parse_env("A='one\ntwo'\nB=2\n").expect("single multiline parses");
    assert_eq!(single_multiline["A"], "'one\ntwo'");
    let escaped = parse_env("A=\"a\\\"b\nc\"\nB=2\n").expect("escaped quote parses");
    assert_eq!(escaped["A"], "\"a\\\"b\nc\"");
    assert_eq!(parse_env("A=1\nA=2\n").expect("duplicate parses")["A"], "2");
    let crlf = parse_env("A=1\r\nB=2\r\n").expect("crlf parses");
    assert_eq!(crlf["A"], "1");
    assert_eq!(crlf["B"], "2");
    assert_eq!(parse_env("A=\n").expect("empty value parses")["A"], "");
    assert_eq!(
        parse_env("A=\u{1f}\n").expect("control whitespace parses")["A"],
        ""
    );
    assert_eq!(
        parse_env("  A  =  spaced value  \n").expect("spaced parses")["A"],
        "spaced value"
    );
    assert_eq!(
        parse_env("# c\nNOEQUALS\n")
            .expect_err("missing equals fails")
            .to_string(),
        "invalid .env line 2: expected KEY=VALUE"
    );
    for invalid_key in ["1BAD=x\n", "BAD-KEY=x\n", "=x\n"] {
        assert_eq!(
            parse_env(invalid_key)
                .expect_err("bad key fails")
                .to_string(),
            "invalid .env key on line 1"
        );
    }
    assert_eq!(
        parse_env("A=\"abc\nB=2\n")
            .expect_err("unterminated fails")
            .to_string(),
        "unterminated quoted .env value on line 1"
    );
}

/// Merges env text with host keys winning, and validates required keys.
#[test]
fn merges_env_and_validates_required_keys() {
    assert_eq!(
        merge_env("B=2\nA=1\n", "A=host\nC=3 # comment\n").expect("env merges"),
        "A=host\nB=2\nC=3 # comment\n"
    );
    assert_eq!(merge_env("", "").expect("empty merges"), "");
    let mut values = BTreeMap::new();
    values.insert("A".to_string(), "\"x\"".to_string());
    validate_env_keys(&values, &["A".to_string()]).expect("present key validates");
    for (map, key) in [
        (BTreeMap::new(), "A"),
        (BTreeMap::from([("A".to_string(), "".to_string())]), "A"),
        (BTreeMap::from([("A".to_string(), "\"\"".to_string())]), "A"),
        (
            BTreeMap::from([("A".to_string(), "#comment".to_string())]),
            "A",
        ),
        (
            BTreeMap::from([("A".to_string(), "\u{1f}".to_string())]),
            "A",
        ),
    ] {
        assert_eq!(
            validate_env_keys(&map, &[key.to_string()])
                .expect_err("missing key fails")
                .to_string(),
            format!("required env key `{}` is missing or empty in .env", key)
        );
    }
    let mut trailing = BTreeMap::new();
    trailing.insert("A".to_string(), "v # trailing".to_string());
    validate_env_keys(&trailing, &["A".to_string()]).expect("commented value validates");
}

/// Selects configured and conventional Compose files and hooks.
#[test]
fn selects_compose_files_and_hooks() {
    let mut custom = build_test_bundle();
    custom.service = convert_to_manifest_value(&read_service_case("custom-compose-hook"));
    custom
        .add_file("custom.yml", b"services: {}\n", BUNDLE_FILE_MODE)
        .expect("adds");
    custom
        .add_file("hooks/custom.sh", b"#!/bin/sh\n", BUNDLE_EXECUTABLE_MODE)
        .expect("adds");
    assert_eq!(
        select_compose_file(&custom).expect("compose selects"),
        "custom.yml"
    );
    assert_eq!(
        get_hook_path(&custom, "pre").expect("hook resolves"),
        Some("hooks/custom.sh".to_string())
    );

    let mut missing = build_test_bundle();
    missing.service = convert_to_manifest_value(&read_service_case("missing-compose"));
    assert_eq!(
        select_compose_file(&missing)
            .expect_err("missing compose fails")
            .to_string(),
        "target `demo` compose file `./custom.yml` is not in the bundle"
    );

    let mut invalid = build_test_bundle();
    invalid.service = convert_to_manifest_value(&read_service_case("numeric-compose"));
    assert_eq!(
        select_compose_file(&invalid)
            .expect_err("invalid compose fails")
            .to_string(),
        "target `demo` service.yaml compose must be a non-empty string"
    );

    let mut docker_only = build_test_bundle();
    docker_only
        .add_file("docker-compose.yml", b"services: {}\n", BUNDLE_FILE_MODE)
        .expect("adds");
    assert_eq!(
        select_compose_file(&docker_only).expect("docker compose selects"),
        "docker-compose.yml"
    );

    let empty = build_test_bundle();
    assert_eq!(
        select_compose_file(&empty)
            .expect_err("no compose fails")
            .to_string(),
        "target `demo` has no compose.yaml or docker-compose.yml"
    );

    let mut bad_hook = build_test_bundle();
    bad_hook.service = convert_to_manifest_value(&read_service_case("empty-hook"));
    assert_eq!(
        get_hook_path(&bad_hook, "pre")
            .expect_err("bad hook fails")
            .to_string(),
        "target `demo` hooks.pre must be a path"
    );
    bad_hook.service = convert_to_manifest_value(&read_service_case("absent-hook"));
    assert_eq!(
        get_hook_path(&bad_hook, "pre")
            .expect_err("absent hook fails")
            .to_string(),
        "target `demo` hook `hooks/absent.sh` is not in the bundle"
    );
    bad_hook.service = convert_to_manifest_value(&read_service_case("hooks-list"));
    assert_eq!(
        get_hook_path(&bad_hook, "pre").expect("conventional hook resolves"),
        None
    );
}

/// Reads required env keys from the service document with Python truthiness.
#[test]
fn reads_service_env_keys() {
    let mut bundle = build_test_bundle();
    bundle.service = convert_to_manifest_value(&read_service_case("env-keys"));
    assert_eq!(
        bundle.get_env_keys().expect("env keys read"),
        ["A".to_string(), "B".to_string()]
    );
    for case_name in [
        "env-keys-empty-list",
        "env-keys-null",
        "env-keys-empty-object",
    ] {
        bundle.service = convert_to_manifest_value(&read_service_case(case_name));
        assert_eq!(
            bundle.get_env_keys().expect("env keys read"),
            Vec::<String>::new()
        );
    }
    for case_name in [
        "env-keys-string",
        "env-keys-empty-item",
        "env-keys-number-item",
    ] {
        bundle.service = convert_to_manifest_value(&read_service_case(case_name));
        assert_eq!(
            bundle
                .get_env_keys()
                .expect_err("env keys fail")
                .to_string(),
            "target `demo` service.yaml env_keys must be a list of strings"
        );
    }
}

/// Returns host env paths by target kind and component.
#[test]
fn returns_host_env_paths_by_kind() {
    let mut bundle = build_test_bundle();
    assert_eq!(
        bundle.get_host_env_path(),
        Some("/data/demo/.env".to_string())
    );
    bundle.target.name = "caddy".to_string();
    bundle.target.kind = TARGET_KIND_INGRESS.to_string();
    assert_eq!(
        bundle.get_host_env_path(),
        Some("/data/caddy/.env".to_string())
    );
    bundle.target.name = "traefik".to_string();
    assert_eq!(bundle.get_host_env_path(), None);
    bundle.target.name = "authelia".to_string();
    assert_eq!(bundle.get_host_env_path(), None);
}

/// Rejects unknown targets and missing rendered env with Python messages.
#[test]
fn rejects_unknown_targets_and_missing_env() {
    let config = load_bundle_config();
    let outputs = read_rendered_outputs();
    let mut unknown = build_demo_target();
    unknown.name = "nope".to_string();
    assert_eq!(
        build_bundle(&config, &get_bundle_root(), &unknown, &outputs)
            .expect_err("unknown workload fails")
            .to_string(),
        "unknown workload `nope`"
    );
    let mut without_env = outputs.clone();
    without_env.remove(&build_demo_env_key());
    assert_eq!(
        build_bundle(
            &config,
            &get_bundle_root(),
            &build_demo_target(),
            &without_env
        )
        .expect_err("missing env fails")
        .to_string(),
        "renderer did not emit `workloads/demo/.env` for workload `demo`"
    );
    let mut bad_component = build_demo_target();
    bad_component.kind = TARGET_KIND_INGRESS.to_string();
    bad_component.name = "nginx".to_string();
    assert_eq!(
        build_bundle(&config, &get_bundle_root(), &bad_component, &outputs)
            .expect_err("unknown component fails")
            .to_string(),
        "unknown ingress component `nginx`"
    );
    let mut bad_kind = build_demo_target();
    bad_kind.kind = "vm".to_string();
    assert_eq!(
        build_bundle(&config, &get_bundle_root(), &bad_kind, &outputs)
            .expect_err("unknown kind fails")
            .to_string(),
        "unknown target kind `vm`"
    );
}

/// Rejects a symlink inside a blueprint source directory.
#[test]
fn rejects_symlink_in_source_directory() {
    let directory = tempfile::tempdir().expect("tempdir");
    let blueprints = directory.path().join("platform").join("blueprints");
    let demo_directory = blueprints.join("demo");
    common::copy_directory(&get_bundle_blueprints().join("demo"), &demo_directory);
    let link = demo_directory.join("hooks").join("link.sh");
    std::os::unix::fs::symlink("pre-deploy.sh", &link).expect("symlink creates");
    let mut config = load_config(&common::constant::fixture_directory(
        common::constant::EXAMPLE_CONFIG_NAME,
    ))
    .expect("example config loads");
    config.blueprint_directories = vec![blueprints];
    let outputs = read_rendered_outputs();
    assert_eq!(
        build_bundle(&config, directory.path(), &build_demo_target(), &outputs)
            .expect_err("symlink fails")
            .to_string(),
        format!(
            "target `demo` source contains a symlink `{}`",
            link.display()
        )
    );
}

/// Rejects rendered env bytes that are not valid UTF-8 text.
#[test]
fn rejects_non_utf8_env_rendered_text() {
    let mut bundle = build_test_bundle();
    bundle
        .add_file(".env.rendered", &[0xff], BUNDLE_FILE_MODE)
        .expect("adds");
    let error = bundle
        .get_env_rendered_text()
        .expect_err("non-utf8 fails")
        .to_string();
    assert!(error.starts_with("bundle path `.env.rendered` is not valid UTF-8: "));
}

/// Rejects typed manifest scalars that JSON conversion would erase.
#[test]
fn rejects_typed_service_manifest_values() {
    let (_directory, config_directory) =
        common::build_example_config(Some(test_keys::TYPED_MANIFEST_WORKLOAD_VARIANT));
    let mut config = load_config(&config_directory).expect("typed-manifest config loads");
    config.blueprint_directories = vec![get_bundle_blueprints()];
    let target = Target {
        kind: TARGET_KIND_WORKLOAD.to_string(),
        name: test_keys::TYPED_MANIFEST_PROJECT.to_string(),
        host_id: "worker-01".to_string(),
        host_alias: None,
        group: None,
        mode: WORKLOAD_MODE_PIPELINE.to_string(),
    };
    let outputs = read_rendered_outputs();
    let bundle = build_bundle(&config, &get_bundle_root(), &target, &outputs)
        .expect("typed-manifest bundle builds");
    assert_eq!(
        bundle
            .get_env_keys()
            .expect_err("timestamp env key fails")
            .to_string(),
        "target `typed-manifest` service.yaml env_keys must be a list of strings"
    );
    assert_eq!(
        select_compose_file(&bundle)
            .expect_err("binary compose fails")
            .to_string(),
        "target `typed-manifest` service.yaml compose must be a non-empty string"
    );
    assert_eq!(
        get_hook_path(&bundle, "pre")
            .expect_err("timestamp hook fails")
            .to_string(),
        "target `typed-manifest` hooks.pre must be a path"
    );
}

/// Returns the demo workload target used by the bundle tests.
fn build_demo_target() -> Target {
    Target {
        kind: TARGET_KIND_WORKLOAD.to_string(),
        name: "demo".to_string(),
        host_id: "worker-01".to_string(),
        host_alias: None,
        group: None,
        mode: WORKLOAD_MODE_PIPELINE.to_string(),
    }
}

/// Returns an empty bundle for the demo target.
fn build_test_bundle() -> Bundle {
    Bundle::new(build_demo_target())
}

/// Returns the rendered-output key of the demo workload env file.
fn build_demo_env_key() -> String {
    format!(
        "{}{}{}{}",
        OUTPUT_WORKLOAD_PREFIX, "demo", PATH_SEPARATOR, OUTPUT_WORKLOAD_ENV_FILENAME
    )
}

/// Loads the example config pointed at the bundle fixture blueprints.
fn load_bundle_config() -> Config {
    let mut config = load_config(&common::constant::fixture_directory(
        common::constant::EXAMPLE_CONFIG_NAME,
    ))
    .expect("example config loads");
    config.blueprint_directories = vec![get_bundle_blueprints()];
    config
}

/// Returns the bundle fixture repository root.
fn get_bundle_root() -> PathBuf {
    common::constant::fixture_directory(test_keys::BUNDLE_EXAMPLE_NAME)
}

/// Returns the bundle fixture blueprint overlay directory.
fn get_bundle_blueprints() -> PathBuf {
    get_bundle_root().join("platform").join("blueprints")
}

/// Reads every rendered example output into a rendered-outputs map.
fn read_rendered_outputs() -> RenderedOutputs {
    let root = common::constant::fixture_directory("rendered.example");
    let mut outputs = RenderedOutputs::new();
    collect_rendered_outputs(&root, &root, &mut outputs);
    outputs
}

/// Recursively collects rendered outputs under one directory.
fn collect_rendered_outputs(root: &Path, directory: &Path, outputs: &mut RenderedOutputs) {
    for entry in std::fs::read_dir(directory).expect("rendered dir reads") {
        let entry = entry.expect("rendered dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_rendered_outputs(root, &path, outputs);
        } else {
            let relative = path
                .strip_prefix(root)
                .expect("rendered file under its root")
                .display()
                .to_string();
            let text = std::fs::read_to_string(&path).expect("rendered file reads");
            outputs.insert(relative, text);
        }
    }
}

/// Reads one rendered example output by its relative key.
fn read_rendered_text(key: &str) -> String {
    let path = common::constant::fixture_directory("rendered.example").join(key);
    std::fs::read_to_string(path).expect("rendered file reads")
}

/// Reads one Python-generated bundle tar case by name.
fn read_tar_case(name: &str) -> Vec<u8> {
    let path = common::constant::fixture_directory(test_keys::BUNDLE_TAR_CASES_NAME).join(format!(
        "{}{}",
        name,
        test_keys::BUNDLE_TAR_EXTENSION
    ));
    std::fs::read(&path).expect("tar case reads")
}

/// Reads one bundle service-document JSON case by name.
fn read_service_case(name: &str) -> serde_json::Value {
    let path = common::constant::fixture_directory(test_keys::BUNDLE_SERVICE_CASES_NAME).join(
        format!("{}{}", name, test_keys::BUNDLE_SERVICE_CASE_EXTENSION),
    );
    let text = std::fs::read_to_string(&path).expect("service case reads");
    serde_json::from_str(&text).expect("service case parses")
}

/// Reads one Python-generated bundle tar case entry name by case name.
fn read_tar_case_name(name: &str) -> String {
    let path = common::constant::fixture_directory(test_keys::BUNDLE_TAR_CASES_NAME).join(format!(
        "{}{}",
        name,
        test_keys::TAR_CASE_NAME_EXTENSION
    ));
    let text = std::fs::read_to_string(&path).expect("tar case name reads");
    text.trim_end_matches('\n').to_string()
}

/// Converts one JSON value to the typed manifest representation for tests.
fn convert_to_manifest_value(value: &serde_json::Value) -> ManifestValue {
    match value {
        serde_json::Value::Null => ManifestValue::Null,
        serde_json::Value::Bool(flag) => ManifestValue::Bool(*flag),
        serde_json::Value::Number(number) => match number.as_f64() {
            Some(fraction) if !number.is_i64() && !number.is_u64() => {
                ManifestValue::Float(fraction)
            }
            _ => ManifestValue::Int(number.to_string()),
        },
        serde_json::Value::String(text) => ManifestValue::Str(text.clone()),
        serde_json::Value::Array(items) => {
            ManifestValue::Seq(items.iter().map(convert_to_manifest_value).collect())
        }
        serde_json::Value::Object(fields) => ManifestValue::Map(
            fields
                .iter()
                .map(|(field_key, field_value)| {
                    (
                        ManifestValue::Str(field_key.clone()),
                        convert_to_manifest_value(field_value),
                    )
                })
                .collect(),
        ),
    }
}
