//! Target resolution through the public API.

use otti_infra::config::load_config;
use otti_infra::topology::{resolve_targets, TargetSelection};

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
        ingress: Some("all".to_string()),
        ..TargetSelection::default()
    };
    let targets = resolve_targets(&config, &selection).expect("targets resolve");
    let names: Vec<&str> = targets.iter().map(|target| target.name.as_str()).collect();
    assert_eq!(names, ["traefik", "caddy", "authelia"]);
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
    assert!(error.0.contains("unknown workload"), "{}", error.0);
}
