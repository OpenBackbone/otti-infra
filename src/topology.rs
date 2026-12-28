//! Deployment target resolution from a validated config.
//!
//! Ported from otti-platform `platform/apply/apply.py` (`resolve_targets`
//! and friends, Apache-2.0): same selections, same errors, same ordering.
//! Changed-file selection arrives with the apply milestone.

use crate::config::Config;
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};

/// One deployable workload or ingress component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// `workload` or `ingress`.
    pub kind: String,
    /// Project or component name.
    pub name: String,
    /// Host id the target runs on.
    pub host_id: String,
    /// Host alias, when the host declares one.
    pub host_alias: Option<String>,
    /// Ingress group (`routing` or `edge`); `None` for workloads.
    pub group: Option<String>,
    /// Workload mode, or `pipeline` for ingress components.
    pub mode: String,
}

impl Target {
    /// Returns the remote bundle directory segment of this target.
    pub fn remote_directory(&self) -> String {
        let segment = if self.kind == keys::TARGET_KIND_WORKLOAD {
            keys::WORKLOAD_REMOTE_KIND
        } else {
            keys::INGRESS_REMOTE_KIND
        };
        format!("{segment}{}{}", keys::PATH_SEPARATOR, self.name)
    }

    /// Returns the JSON description used by `--list-targets`.
    pub fn convert_to_json(&self) -> Value {
        let mut document = Map::new();
        document.insert("kind".to_string(), Value::String(self.kind.clone()));
        document.insert("name".to_string(), Value::String(self.name.clone()));
        document.insert(
            "group".to_string(),
            self.group.clone().map(Value::String).unwrap_or(Value::Null),
        );
        document.insert("host".to_string(), Value::String(self.host_id.clone()));
        document.insert(
            "host_alias".to_string(),
            self.host_alias
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        document.insert("mode".to_string(), Value::String(self.mode.clone()));
        document.insert(
            "remote_directory".to_string(),
            Value::String(self.remote_directory()),
        );
        Value::Object(document)
    }
}

/// The selections that resolve into targets, mirroring `apply.py` flags.
#[derive(Debug, Default)]
pub struct TargetSelection {
    /// Explicit workload projects.
    pub projects: Vec<String>,
    /// Host ids or aliases limiting the targets.
    pub hosts: Vec<String>,
    /// Ingress group to deploy (`routing`, `edge` or `all`).
    pub ingress: Option<String>,
    /// Select every pipeline workload.
    pub all_workloads: bool,
    /// Workload projects removed from the selection.
    pub exclude_projects: Vec<String>,
    /// Limit to one scope (`workloads` or `ingress`).
    pub scope: Option<String>,
    /// Allow explicitly named `manual` workloads.
    pub include_manual: bool,
}

/// Returns the sorted names of workloads with mode `pipeline`.
pub fn get_pipeline_workload_names(config: &Config) -> Vec<String> {
    config
        .workloads
        .iter()
        .filter(|(_, workload)| {
            workload.get("mode").and_then(Value::as_str) == Some(keys::WORKLOAD_MODE_PIPELINE)
        })
        .map(|(project, _)| project.clone())
        .collect()
}

/// Resolves one host id or alias to its normalized host document.
fn resolve_host_reference<'a>(config: &'a Config, value: &str) -> Result<&'a Value, ConfigError> {
    if let Some(host) = config.hosts_by_id.get(value) {
        return Ok(host);
    }
    for host in &config.hosts {
        if host.get("alias").and_then(Value::as_str) == Some(value) {
            return Ok(host);
        }
    }
    Err(fail(format!("unknown host `{value}`")))
}

/// Builds target objects for every configured ingress component.
fn build_ingress_target_map(config: &Config) -> BTreeMap<String, Target> {
    let mut targets = BTreeMap::new();
    if config.routes.is_none() {
        return targets;
    }
    let roles = config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(Value::as_object);
    for (group, components) in [
        (
            keys::INGRESS_GROUP_ROUTING,
            vec![keys::INGRESS_COMPONENTS[0]],
        ),
        (
            keys::INGRESS_GROUP_EDGE,
            vec![keys::INGRESS_COMPONENTS[1], keys::INGRESS_COMPONENTS[2]],
        ),
    ] {
        let role_key = if group == keys::INGRESS_GROUP_ROUTING {
            keys::ROLE_INGRESS_ROUTING
        } else {
            keys::ROLE_INGRESS_EDGE
        };
        let Some(host_id) = roles
            .and_then(|roles| roles.get(role_key))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let host = &config.hosts_by_id[host_id];
        for component in components {
            targets.insert(
                component.to_string(),
                Target {
                    kind: keys::TARGET_KIND_INGRESS.to_string(),
                    name: component.to_string(),
                    host_id: host_id.to_string(),
                    host_alias: host
                        .get("alias")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    group: Some(group.to_string()),
                    mode: keys::WORKLOAD_MODE_PIPELINE.to_string(),
                },
            );
        }
    }
    targets
}

/// Builds one workload target after mode validation by the caller.
fn build_workload_target(config: &Config, project: &str) -> Target {
    let workload = &config.workloads[project];
    let mode = workload
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or(keys::WORKLOAD_MODE_PIPELINE)
        .to_string();
    let host_id = workload
        .get("host")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let host = &config.hosts_by_id[host_id.as_str()];
    Target {
        kind: keys::TARGET_KIND_WORKLOAD.to_string(),
        name: project.to_string(),
        host_id: host_id.clone(),
        host_alias: host
            .get("alias")
            .and_then(Value::as_str)
            .map(str::to_string),
        group: None,
        mode,
    }
}

/// Returns the mode of one workload, defaulting to `pipeline`.
fn get_workload_mode(config: &Config, project: &str) -> String {
    config.workloads[project]
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or(keys::WORKLOAD_MODE_PIPELINE)
        .to_string()
}

/// Compares two targets into the deterministic apply order.
fn compare_targets(left: &Target, right: &Target) -> std::cmp::Ordering {
    fn kind_order(kind: &str) -> i32 {
        if kind == keys::TARGET_KIND_WORKLOAD {
            0
        } else {
            1
        }
    }
    fn group_order(group: Option<&str>) -> i32 {
        match group {
            Some(group) if group == keys::INGRESS_GROUP_ROUTING => 0,
            Some(group) if group == keys::INGRESS_GROUP_EDGE => 1,
            _ => 0,
        }
    }
    fn component_order(name: &str) -> i32 {
        match name {
            "traefik" => 0,
            "caddy" => 1,
            "authelia" => 2,
            _ => 0,
        }
    }
    (
        kind_order(&left.kind),
        group_order(left.group.as_deref()),
        component_order(&left.name),
        left.name.as_str(),
    )
        .cmp(&(
            kind_order(&right.kind),
            group_order(right.group.as_deref()),
            component_order(&right.name),
            right.name.as_str(),
        ))
}

/// Resolves selections into ordered targets without touching any host.
pub fn resolve_targets(
    config: &Config,
    selection: &TargetSelection,
) -> Result<Vec<Target>, ConfigError> {
    let ingress_map = build_ingress_target_map(config);
    let mut selected: HashSet<(String, String)> = HashSet::new();
    let mut explicit_selection = false;

    if selection.all_workloads {
        explicit_selection = true;
        for project in get_pipeline_workload_names(config) {
            selected.insert((keys::TARGET_KIND_WORKLOAD.to_string(), project));
        }
    }
    for project in &selection.projects {
        explicit_selection = true;
        if !config.workloads.contains_key(project) {
            return Err(fail(format!("unknown workload `{project}`")));
        }
        let mode = get_workload_mode(config, project);
        if mode == keys::WORKLOAD_MODE_SCAFFOLD {
            return Err(fail(format!(
                "workload `{project}` has mode scaffold and cannot be applied"
            )));
        }
        if mode == keys::WORKLOAD_MODE_MANUAL && !selection.include_manual {
            return Err(fail(format!(
                "workload `{project}` has mode manual; \
                 pass --include-manual to deploy it"
            )));
        }
        selected.insert((keys::TARGET_KIND_WORKLOAD.to_string(), project.clone()));
    }
    if let Some(ingress) = &selection.ingress {
        explicit_selection = true;
        let groups: Vec<&str> = if ingress == "all" {
            vec![keys::INGRESS_GROUP_ROUTING, keys::INGRESS_GROUP_EDGE]
        } else {
            vec![ingress.as_str()]
        };
        for group in groups {
            let components: Vec<&str> = if group == keys::INGRESS_GROUP_ROUTING {
                vec![keys::INGRESS_COMPONENTS[0]]
            } else {
                vec![keys::INGRESS_COMPONENTS[1], keys::INGRESS_COMPONENTS[2]]
            };
            for component in components {
                if !ingress_map.contains_key(component) {
                    return Err(fail(
                        "ingress is not configured (add config/routes.yaml \
                         and ingress roles to deploy ingress)"
                            .to_string(),
                    ));
                }
                selected.insert((keys::TARGET_KIND_INGRESS.to_string(), component.to_string()));
            }
        }
    }
    let mut selected_hosts: Option<HashSet<String>> = None;
    if !selection.hosts.is_empty() {
        let mut host_ids = HashSet::new();
        for value in &selection.hosts {
            let host = resolve_host_reference(config, value)?;
            host_ids.insert(
                host.get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            );
        }
        selected_hosts = Some(host_ids);
    }
    if !selection.hosts.is_empty() && !explicit_selection {
        for project in get_pipeline_workload_names(config) {
            selected.insert((keys::TARGET_KIND_WORKLOAD.to_string(), project));
        }
        for component in ingress_map.keys() {
            selected.insert((keys::TARGET_KIND_INGRESS.to_string(), component.clone()));
        }
    }
    if !explicit_selection && selection.hosts.is_empty() {
        return Err(fail(
            "no targets selected; pass --project, --all-workloads, \
             --ingress, --host or --changed-file",
        ));
    }
    let mut targets: Vec<Target> = Vec::new();
    for (kind, name) in &selected {
        if kind == keys::TARGET_KIND_WORKLOAD {
            if !config.workloads.contains_key(name) {
                continue;
            }
            let mode = get_workload_mode(config, name);
            if mode == keys::WORKLOAD_MODE_SCAFFOLD {
                return Err(fail(format!(
                    "workload `{name}` has mode scaffold and cannot be applied"
                )));
            }
            if mode == keys::WORKLOAD_MODE_MANUAL && !selection.include_manual {
                return Err(fail(format!(
                    "workload `{name}` has mode manual; \
                     pass --include-manual to deploy it"
                )));
            }
            targets.push(build_workload_target(config, name));
        } else if let Some(target) = ingress_map.get(name) {
            targets.push(target.clone());
        }
    }
    if let Some(scope) = &selection.scope {
        if scope == "workloads" {
            targets.retain(|target| target.kind == keys::TARGET_KIND_WORKLOAD);
        } else if scope == "ingress" {
            targets.retain(|target| target.kind == keys::TARGET_KIND_INGRESS);
        }
    }
    if let Some(host_ids) = &selected_hosts {
        targets.retain(|target| host_ids.contains(&target.host_id));
    }
    if !selection.exclude_projects.is_empty() {
        let excluded: HashSet<&str> = selection
            .exclude_projects
            .iter()
            .map(String::as_str)
            .collect();
        targets.retain(|target| {
            !(target.kind == keys::TARGET_KIND_WORKLOAD && excluded.contains(target.name.as_str()))
        });
    }
    targets.sort_by(compare_targets);
    Ok(targets)
}
