//! Target resolution through the public API.

use otti_infra::config::{Config, load_config};
use otti_infra::constant::{
    CHANGED_HOSTS_PATH, CHANGED_PROBES_PATH, CHANGED_ROUTES_PATH, CHANGED_WORKLOADS_PREFIX,
    INGRESS_COMPONENTS, INGRESS_GROUP_ALL, SCOPE_INGRESS, SCOPE_WORKLOADS,
    SERVE_CONFIG_DIRECTORY_NAME, WORKLOADS_DIRECTORY,
};
use otti_infra::topology::{TargetSelection, resolve_targets};
use std::path::Path;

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
    assert_eq!(
        resolve_example_error(TargetSelection {
            projects: vec!["missing-project".to_string()],
            ..TargetSelection::default()
        }),
        "unknown workload `missing-project`"
    );
}

/// Resolves target names for one selection against the example config.
fn resolve_example_names(selection: TargetSelection) -> Vec<String> {
    resolve_variant_names(None, selection)
}

/// Resolves target names for one selection against a config variant.
fn resolve_variant_names(variant: Option<&str>, selection: TargetSelection) -> Vec<String> {
    let (_directory, config_directory) = common::build_example_config(variant);
    let config = load_config(&config_directory).expect("example config loads");
    let targets = resolve_targets(&config, &selection).expect("targets resolve");
    targets.iter().map(|target| target.name.clone()).collect()
}

/// Returns the error message of a rejected selection against the example config.
fn resolve_example_error(selection: TargetSelection) -> String {
    resolve_variant_error(None, selection)
}

/// Returns the error message of a rejected selection against a config variant.
fn resolve_variant_error(variant: Option<&str>, selection: TargetSelection) -> String {
    let (_directory, config_directory) = common::build_example_config(variant);
    let config = load_config(&config_directory).expect("example config loads");
    resolve_targets(&config, &selection)
        .expect_err("selection is rejected")
        .0
}

/// Returns every pipeline and ingress target name of the example config.
fn get_all_example_target_names() -> Vec<String> {
    let mut names = vec![common::constant::DEMO_PROJECT.to_string()];
    names.extend(get_ingress_component_names());
    names
}

/// Returns the ingress component names of the example config.
fn get_ingress_component_names() -> Vec<String> {
    INGRESS_COMPONENTS
        .iter()
        .map(|component| component.to_string())
        .collect()
}

/// Rejects a selection naming a host that does not exist.
#[test]
fn rejects_unknown_host() {
    assert_eq!(
        resolve_example_error(TargetSelection {
            hosts: vec!["missing-host".to_string()],
            ..TargetSelection::default()
        }),
        "unknown host `missing-host`"
    );
}

/// Rejects an ingress group name that is not routing, edge or all.
#[test]
fn rejects_unknown_ingress_group() {
    assert_eq!(
        resolve_example_error(TargetSelection {
            ingress: Some(common::constant::INVALID_SELECTION_VALUE.to_string()),
            ..TargetSelection::default()
        }),
        "unknown ingress group `typo`"
    );
}

/// Rejects a scope that is not workloads or ingress.
#[test]
fn rejects_unknown_scope() {
    assert_eq!(
        resolve_example_error(TargetSelection {
            scope: Some(common::constant::INVALID_SELECTION_VALUE.to_string()),
            ..TargetSelection::default()
        }),
        "unknown scope `typo`"
    );
}

/// Rejects a manual workload named without `--include-manual`.
#[test]
fn rejects_manual_workload_without_flag() {
    assert_eq!(
        resolve_example_error(TargetSelection {
            projects: vec![common::constant::WORKER_AGENT_PROJECT.to_string()],
            ..TargetSelection::default()
        }),
        "workload `worker-agent` has mode manual; pass --include-manual to deploy it"
    );
}

/// Resolves a manual workload named with `--include-manual`.
#[test]
fn resolves_manual_workload_with_flag() {
    let names = resolve_example_names(TargetSelection {
        projects: vec![common::constant::WORKER_AGENT_PROJECT.to_string()],
        include_manual: true,
        ..TargetSelection::default()
    });
    assert_eq!(names, ["worker-agent".to_string()]);
}

/// Rejects a scaffold workload even with `--include-manual`.
#[test]
fn rejects_scaffold_workload() {
    assert_eq!(
        resolve_variant_error(
            Some(common::constant::SCAFFOLD_WORKLOAD_VARIANT),
            TargetSelection {
                projects: vec![common::constant::WORKER_AGENT_PROJECT.to_string()],
                include_manual: true,
                ..TargetSelection::default()
            },
        ),
        "workload `worker-agent` has mode scaffold and cannot be applied"
    );
}

/// Filters host-only selections by host alias to that host's targets.
#[test]
fn filters_targets_by_host_alias() {
    let names = resolve_example_names(TargetSelection {
        hosts: vec![common::constant::CONTROL_HOST_ALIAS.to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, ["demo".to_string(), "traefik".to_string()]);
}

/// Limits an unrestricted selection to workload targets by scope.
#[test]
fn limits_targets_to_workloads_scope() {
    let names = resolve_example_names(TargetSelection {
        all_workloads: true,
        ingress: Some(INGRESS_GROUP_ALL.to_string()),
        scope: Some(SCOPE_WORKLOADS.to_string()),
        ..TargetSelection::default()
    });
    assert_eq!(names, ["demo".to_string()]);
}

/// Limits an unrestricted selection to ingress targets by scope.
#[test]
fn limits_targets_to_ingress_scope() {
    let names = resolve_example_names(TargetSelection {
        all_workloads: true,
        ingress: Some(INGRESS_GROUP_ALL.to_string()),
        scope: Some(SCOPE_INGRESS.to_string()),
        ..TargetSelection::default()
    });
    assert_eq!(names, get_ingress_component_names());
}

/// Removes excluded workload projects from the selection.
#[test]
fn excludes_named_workload_projects() {
    let names = resolve_example_names(TargetSelection {
        all_workloads: true,
        exclude_projects: vec![common::constant::DEMO_PROJECT.to_string()],
        ..TargetSelection::default()
    });
    assert!(names.is_empty());
}

/// Keeps ingress components an excluded project happens to name.
#[test]
fn exclusion_does_not_remove_ingress_components() {
    let names = resolve_example_names(TargetSelection {
        ingress: Some(INGRESS_GROUP_ALL.to_string()),
        exclude_projects: vec![INGRESS_COMPONENTS[0].to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, get_ingress_component_names());
}

/// Resolves a changed workload document to that workload.
#[test]
fn resolves_changed_workload_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![format!(
            "{}{}",
            CHANGED_WORKLOADS_PREFIX,
            common::constant::DEMO_WORKLOAD_FILE
        )],
        ..TargetSelection::default()
    });
    assert_eq!(names, ["demo".to_string()]);
}

/// Resolves a changed blueprint file to its project workload.
#[test]
fn resolves_changed_blueprint_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![common::constant::CHANGED_BLUEPRINT_DEMO_PATH.to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, ["demo".to_string()]);
}

/// Resolves a changed routes document to ingress and its routed workloads.
#[test]
fn resolves_changed_routes_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![CHANGED_ROUTES_PATH.to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, get_all_example_target_names());
}

/// Resolves a changed routes document through its route projects alone.
///
/// The demo workload runs on the worker host here, so only the route
/// naming it can select it; the routing host runs no pipeline workload.
#[test]
fn resolves_changed_routes_by_route_project() {
    let names = resolve_variant_names(
        Some(common::constant::DEMO_ON_WORKER_VARIANT),
        TargetSelection {
            changed_files: vec![CHANGED_ROUTES_PATH.to_string()],
            ..TargetSelection::default()
        },
    );
    assert_eq!(names, get_all_example_target_names());
}

/// Resolves a changed hosts document to every pipeline target.
#[test]
fn resolves_changed_hosts_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![CHANGED_HOSTS_PATH.to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, get_all_example_target_names());
}

/// Resolves a changed render engine file to every pipeline target.
#[test]
fn resolves_changed_render_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![common::constant::CHANGED_RENDER_EMITTERS_PATH.to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, get_all_example_target_names());
}

/// Selects nothing for a changed probes document without observability.
#[test]
fn changed_probes_file_selects_nothing_here() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![CHANGED_PROBES_PATH.to_string()],
        ..TargetSelection::default()
    });
    assert!(names.is_empty());
}

/// Resolves a changed Traefik file to the Traefik component alone.
#[test]
fn resolves_changed_traefik_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![common::constant::CHANGED_TRAEFIK_PATH.to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, [INGRESS_COMPONENTS[0].to_string()]);
}

/// Resolves a changed Caddy file to the edge ingress components.
#[test]
fn resolves_changed_caddy_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![common::constant::CHANGED_CADDY_PATH.to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, get_edge_component_names());
}

/// Resolves a changed Authelia file to the edge ingress components.
#[test]
fn resolves_changed_authelia_file() {
    let names = resolve_example_names(TargetSelection {
        changed_files: vec![common::constant::CHANGED_AUTHELIA_PATH.to_string()],
        ..TargetSelection::default()
    });
    assert_eq!(names, get_edge_component_names());
}

/// Returns the edge ingress component names, Caddy and Authelia.
fn get_edge_component_names() -> Vec<String> {
    INGRESS_COMPONENTS[1..]
        .iter()
        .map(|component| component.to_string())
        .collect()
}

/// Resolves one changed path against a config under a repository root.
fn resolve_repo_names(config: &Config, repository_root: &Path, changed_path: &str) -> Vec<String> {
    let selection = TargetSelection {
        changed_files: vec![changed_path.to_string()],
        repository_root: Some(repository_root.to_path_buf()),
        ..TargetSelection::default()
    };
    resolve_targets(config, &selection)
        .expect("targets resolve")
        .iter()
        .map(|target| target.name.clone())
        .collect()
}

/// Resolves workload-directory paths with the directory as an overlay root.
///
/// A non-YAML file falls through to the overlay prefix and selects its
/// workload; a nested YAML file is consumed by the workload-document
/// branch and selects nothing, as in Python.
#[test]
fn resolves_workload_directory_paths_through_overlay() {
    let directory = tempfile::tempdir().expect("tempdir");
    let repository_root = directory.path();
    let config_directory = repository_root.join(SERVE_CONFIG_DIRECTORY_NAME);
    common::copy_directory(
        &common::constant::fixture_directory(common::constant::EXAMPLE_CONFIG_NAME),
        &config_directory,
    );
    common::copy_directory(
        &common::constant::variant_directory(common::constant::WORKLOADS_OVERLAY_VARIANT),
        &config_directory,
    );
    let config = load_config(&config_directory).expect("example config loads");
    assert_eq!(
        resolve_repo_names(
            &config,
            repository_root,
            common::constant::CHANGED_WORKLOADS_README_PATH
        ),
        ["demo".to_string()]
    );
    assert_eq!(
        resolve_repo_names(
            &config,
            repository_root,
            &format!(
                "{}{}",
                CHANGED_WORKLOADS_PREFIX,
                common::constant::DEMO_WORKLOAD_FILE
            )
        ),
        ["demo".to_string()]
    );
    assert!(
        resolve_repo_names(
            &config,
            repository_root,
            common::constant::CHANGED_WORKLOADS_COMPOSE_PATH
        )
        .is_empty()
    );
}

/// Resolves an absolute changed path against a relative repository root.
#[test]
fn resolves_absolute_changed_path_with_relative_root() {
    let relative_root =
        std::path::PathBuf::from(common::constant::EXAMPLE_CONFIG_RELATIVE_DIRECTORY);
    let canonical_root = relative_root.canonicalize().expect("fixture root");
    let absolute = canonical_root
        .join(SERVE_CONFIG_DIRECTORY_NAME)
        .join(WORKLOADS_DIRECTORY)
        .join(common::constant::DEMO_WORKLOAD_FILE);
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
