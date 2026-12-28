//! Target resolution through the public API.

use otti_infra::config::load_config;
use otti_infra::constant::{INGRESS_COMPONENTS, INGRESS_GROUP_ALL, WORKLOADS_DIRECTORY};
use otti_infra::topology::{TargetSelection, resolve_targets};

use crate::common;

/// Resolves every pipeline workload of the example config.
#[test]
fn resolves_all_pipeline_workloads() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    let selection = TargetSelection {
        all_workloads: true,
        ..TargetSelection::default()
    };
    let targets = resolve_targets(&config, &selection).expect("targets resolve");
    let names: Vec<&str> = targets.iter().map(|target| target.name.as_str()).collect();
    assert_eq!(names, ["demo"]);
    assert_eq!(targets[0].host_id, "control-01");
    assert_eq!(targets[0].remote_directory(), "workloads/demo");
}

/// Resolves every ingress component of the example config.
#[test]
fn resolves_all_ingress_components() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    let selection = TargetSelection {
        ingress: Some(INGRESS_GROUP_ALL.to_string()),
        ..TargetSelection::default()
    };
    let targets = resolve_targets(&config, &selection).expect("targets resolve");
    let names: Vec<&str> = targets.iter().map(|target| target.name.as_str()).collect();
    assert_eq!(names, INGRESS_COMPONENTS.to_vec());
}

/// Rejects a selection naming a workload that does not exist.
#[test]
fn rejects_unknown_project() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    let selection = TargetSelection {
        projects: vec!["missing-project".to_string()],
        ..TargetSelection::default()
    };
    let error = resolve_targets(&config, &selection).expect_err("unknown project is rejected");
    assert_eq!(error.0, "unknown workload `missing-project`");
}

/// Resolves target names for one selection against the example config.
fn resolve_example_names(selection: TargetSelection) -> Vec<String> {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    let targets = resolve_targets(&config, &selection).expect("targets resolve");
    targets.iter().map(|target| target.name.clone()).collect()
}

/// Rejects an ingress group name that is not routing, edge or all.
#[test]
fn rejects_unknown_ingress_group() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    let selection = TargetSelection {
        ingress: Some("typo".to_string()),
        ..TargetSelection::default()
    };
    let error = resolve_targets(&config, &selection).expect_err("unknown ingress group");
    assert_eq!(error.0, "unknown ingress group `typo`");
}

/// Rejects a scope that is not workloads or ingress.
#[test]
fn rejects_unknown_scope() {
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    let selection = TargetSelection {
        scope: Some("typo".to_string()),
        ..TargetSelection::default()
    };
    let error = resolve_targets(&config, &selection).expect_err("unknown scope");
    assert_eq!(error.0, "unknown scope `typo`");
}

/// Resolves a changed workload document to that workload.
#[test]
fn resolves_changed_workload_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec!["config/workloads/demo.yaml".to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, ["demo".to_string()]);
}

/// Resolves a changed blueprint file to its project workload.
#[test]
fn resolves_changed_blueprint_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec!["platform/blueprints/demo/compose.yaml".to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, ["demo".to_string()]);
}

/// Resolves a changed routes document to ingress and its routed workloads.
#[test]
fn resolves_changed_routes_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec!["config/routes.yaml".to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(
        names,
        [
            "demo".to_string(),
            "traefik".to_string(),
            "caddy".to_string(),
            "authelia".to_string()
        ]
    );
}

/// Resolves a changed hosts document to every pipeline target.
#[test]
fn resolves_changed_hosts_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec!["config/hosts.yaml".to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(
        names,
        [
            "demo".to_string(),
            "traefik".to_string(),
            "caddy".to_string(),
            "authelia".to_string()
        ]
    );
}

/// Resolves a changed render engine file to every pipeline target.
#[test]
fn resolves_changed_render_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec!["platform/render/render_emitters.py".to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(
        names,
        [
            "demo".to_string(),
            "traefik".to_string(),
            "caddy".to_string(),
            "authelia".to_string()
        ]
    );
}

/// Selects nothing for a changed probes document without observability.
#[test]
fn changed_probes_file_selects_nothing_here() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec!["config/probes.yaml".to_string()],
        ..TargetSelection::default()
    });
    assert!(names.is_empty());
}

/// Resolves an absolute changed path against a relative repository root.
#[test]
fn resolves_absolute_changed_path_with_relative_root() {
    let relative_root = std::path::PathBuf::from("tests")
        .join("data")
        .join(common::constant::EXAMPLE_CONFIG_NAME);
    let canonical_root = relative_root.canonicalize().expect("fixture root");
    let absolute = canonical_root
        .join("config")
        .join(WORKLOADS_DIRECTORY)
        .join("demo.yaml");
    let (_directory, config_directory) = common::build_example_config(None);
    let config = load_config(&config_directory).expect("example config loads");
    let selection = TargetSelection {
        changed_files: vec![absolute.display().to_string()],
        repository_root: Some(relative_root),
        ..TargetSelection::default()
    };
    let targets = resolve_targets(&config, &selection).expect("targets resolve");
    let names: Vec<&str> = targets.iter().map(|target| target.name.as_str()).collect();
    assert_eq!(names, ["demo"]);
}
