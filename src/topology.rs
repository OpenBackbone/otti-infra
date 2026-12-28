//! Deployment target resolution from a validated config.
//!
//! Ported from otti-platform `platform/apply/apply.py` (`resolve_targets`
//! and friends, Apache-2.0): same selections, same errors, same ordering,
//! including changed-file mapping (`changed_file_targets`).

use crate::config::Config;
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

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
        let segment = match self.kind.as_str() {
            keys::TARGET_KIND_WORKLOAD => keys::WORKLOAD_REMOTE_KIND,
            _ => keys::INGRESS_REMOTE_KIND,
        };
        format!("{segment}{}{}", keys::PATH_SEPARATOR, self.name)
    }

    /// Returns the JSON description used by `--list-targets`.
    pub fn convert_to_json(&self) -> Value {
        let mut document = Map::new();
        document.insert(keys::KIND_KEY.to_string(), Value::String(self.kind.clone()));
        document.insert(keys::NAME_KEY.to_string(), Value::String(self.name.clone()));
        document.insert(
            keys::GROUP_KEY.to_string(),
            self.group.clone().map(Value::String).unwrap_or(Value::Null),
        );
        document.insert(
            keys::HOST_KEY.to_string(),
            Value::String(self.host_id.clone()),
        );
        document.insert(
            keys::HOST_ALIAS_KEY.to_string(),
            self.host_alias
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        document.insert(keys::MODE_KEY.to_string(), Value::String(self.mode.clone()));
        document.insert(
            keys::REMOTE_DIRECTORY_KEY.to_string(),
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
    /// Raw changed repository paths, as collected from flags or stdin.
    pub changed_files: Vec<String>,
    /// Instance repository root changed paths are relative to, when known.
    pub repository_root: Option<PathBuf>,
}

/// Returns the sorted names of workloads with mode `pipeline`.
fn get_pipeline_workload_names(config: &Config) -> Vec<String> {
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
        if host.get(keys::ALIAS_KEY).and_then(Value::as_str) == Some(value) {
            return Ok(host);
        }
    }
    Err(fail(format!("unknown host `{value}`")))
}

/// Returns the components of one ingress group, or `None` for other names.
fn get_ingress_components(group: &str) -> Option<&'static [&'static str]> {
    match group {
        keys::INGRESS_GROUP_ROUTING => Some(&keys::INGRESS_COMPONENTS[..1]),
        keys::INGRESS_GROUP_EDGE => Some(&keys::INGRESS_COMPONENTS[1..]),
        _ => None,
    }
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
    for (group, role_key) in [
        (keys::INGRESS_GROUP_ROUTING, keys::ROLE_INGRESS_ROUTING),
        (keys::INGRESS_GROUP_EDGE, keys::ROLE_INGRESS_EDGE),
    ] {
        let Some(components) = get_ingress_components(group) else {
            continue;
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
                        .get(keys::ALIAS_KEY)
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
    let mode = get_workload_mode(config, project);
    let host_id = workload
        .get(keys::HOST_KEY)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let host = &config.hosts_by_id[host_id.as_str()];
    Target {
        kind: keys::TARGET_KIND_WORKLOAD.to_string(),
        name: project.to_string(),
        host_id: host_id.clone(),
        host_alias: host
            .get(keys::ALIAS_KEY)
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

/// Rejects applying one workload whose mode forbids it in this selection.
fn validate_workload_mode(
    config: &Config,
    project: &str,
    include_manual: bool,
) -> Result<(), ConfigError> {
    let mode = get_workload_mode(config, project);
    if mode == keys::WORKLOAD_MODE_SCAFFOLD {
        return Err(fail(format!(
            "workload `{project}` has mode scaffold and cannot be applied"
        )));
    }
    if mode == keys::WORKLOAD_MODE_MANUAL && !include_manual {
        return Err(fail(format!(
            "workload `{project}` has mode manual; \
             pass --include-manual to deploy it"
        )));
    }
    Ok(())
}

/// Returns the apply-order rank of a target kind, workloads first.
fn get_target_kind_order(kind: &str) -> usize {
    match kind {
        keys::TARGET_KIND_WORKLOAD => 0,
        _ => 1,
    }
}

/// Returns the apply-order rank of an ingress group, routing first.
fn get_ingress_group_order(group: Option<&str>) -> usize {
    match group {
        Some(keys::INGRESS_GROUP_ROUTING) => 0,
        Some(keys::INGRESS_GROUP_EDGE) => 1,
        _ => 0,
    }
}

/// Returns the apply-order rank of an ingress component in `INGRESS_COMPONENTS`.
fn get_ingress_component_order(name: &str) -> usize {
    keys::INGRESS_COMPONENTS
        .iter()
        .position(|component| *component == name)
        .unwrap_or(0)
}

/// Compares two targets into the deterministic apply order.
fn compare_targets(left: &Target, right: &Target) -> std::cmp::Ordering {
    (
        get_target_kind_order(&left.kind),
        get_ingress_group_order(left.group.as_deref()),
        get_ingress_component_order(&left.name),
        left.name.as_str(),
    )
        .cmp(&(
            get_target_kind_order(&right.kind),
            get_ingress_group_order(right.group.as_deref()),
            get_ingress_component_order(&right.name),
            right.name.as_str(),
        ))
}

/// Normalizes one changed repository path to a relative POSIX path.
fn normalize_changed_path(value: &str, repository_root: Option<&Path>) -> String {
    let mut path = value.trim().replace('\\', keys::PATH_SEPARATOR);
    let current_directory_prefix = format!(".{}", keys::PATH_SEPARATOR);
    while let Some(stripped) = path.strip_prefix(&current_directory_prefix) {
        path = stripped.to_string();
    }
    if let Some(root) = repository_root {
        // Resolve first: a relative root (from `--config ../config`) must
        // still prefix-match an absolute changed path, as in Python.
        let resolved_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let prefix = format!("{}{}", resolved_root.display(), keys::PATH_SEPARATOR);
        if let Some(stripped) = path.strip_prefix(&prefix) {
            path = stripped.to_string();
        }
    }
    path
}

/// Returns repo-relative prefixes for configured blueprint overlay dirs.
fn get_overlay_path_prefixes(config: &Config, repository_root: Option<&Path>) -> Vec<String> {
    let Some(root) = repository_root else {
        return Vec::new();
    };
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut prefixes = Vec::new();
    for directory in &config.blueprint_directories {
        let Ok(relative) = directory.strip_prefix(&canonical_root) else {
            continue;
        };
        if relative.as_os_str().is_empty() {
            continue;
        }
        let text = relative
            .to_string_lossy()
            .replace('\\', keys::PATH_SEPARATOR);
        prefixes.push(format!("{text}{}", keys::PATH_SEPARATOR));
    }
    prefixes
}

/// Adds one pipeline workload to a changed-file selection.
fn add_changed_workload(
    selected: &mut HashSet<(String, String)>,
    pipeline: &HashSet<String>,
    project: &str,
) {
    if pipeline.contains(project) {
        selected.insert((keys::TARGET_KIND_WORKLOAD.to_string(), project.to_string()));
    }
}

/// What one changed repository path selects, named before any target is added.
enum ChangedPathSelection<'a> {
    /// One workload project named by the path.
    WorkloadProject(&'a str),
    /// The probes document, selecting observability when it is configured.
    Probes,
    /// The routes document.
    Routes,
    /// A core document or render engine file, selecting every pipeline target.
    AllTargets,
    /// A file of the Traefik ingress component.
    Traefik,
    /// A file of the Caddy or Authelia ingress components.
    EdgeIngress,
    /// A path that selects nothing.
    Unrelated,
}

/// Returns the first segment of a relative path, or an empty string.
fn get_first_path_segment(relative: &str) -> &str {
    relative
        .split(keys::PATH_SEPARATOR)
        .next()
        .unwrap_or_default()
}

/// Names the workload project a relative path belongs to, when it has one.
fn get_project_path_selection(relative: &str) -> ChangedPathSelection<'_> {
    match get_first_path_segment(relative) {
        "" => ChangedPathSelection::Unrelated,
        project => ChangedPathSelection::WorkloadProject(project),
    }
}

/// Names what one normalized changed path selects, in the engine's order.
fn get_changed_path_selection<'a>(
    path: &'a str,
    overlay_prefixes: &'a [String],
) -> ChangedPathSelection<'a> {
    if let Some(relative) = path.strip_prefix(keys::CHANGED_WORKLOADS_PREFIX) {
        if path.ends_with(keys::YAML_SUFFIX) && !relative.contains(keys::PATH_SEPARATOR) {
            let project = &relative[..relative.len() - keys::YAML_SUFFIX.len()];
            return ChangedPathSelection::WorkloadProject(project);
        }
        return ChangedPathSelection::Unrelated;
    }
    if let Some(relative) = path.strip_prefix(keys::CHANGED_BLUEPRINTS_PREFIX) {
        return get_project_path_selection(relative);
    }
    if let Some(prefix) = overlay_prefixes
        .iter()
        .find(|prefix| path.starts_with(prefix.as_str()))
    {
        return get_project_path_selection(&path[prefix.len()..]);
    }
    if path == keys::CHANGED_PROBES_PATH {
        return ChangedPathSelection::Probes;
    }
    if path == keys::CHANGED_ROUTES_PATH {
        return ChangedPathSelection::Routes;
    }
    if path == keys::CHANGED_HOSTS_PATH
        || path == keys::CHANGED_INSTANCE_PATH
        || path == keys::CHANGED_RENDER_DIRECTORY
        || path.starts_with(keys::CHANGED_RENDER_PREFIX)
    {
        return ChangedPathSelection::AllTargets;
    }
    if path.starts_with(keys::CHANGED_TRAEFIK_PREFIX) {
        return ChangedPathSelection::Traefik;
    }
    if path.starts_with(keys::CHANGED_CADDY_PREFIX)
        || path.starts_with(keys::CHANGED_AUTHELIA_PREFIX)
    {
        return ChangedPathSelection::EdgeIngress;
    }
    ChangedPathSelection::Unrelated
}

/// Adds one ingress component target when the component is configured.
fn add_changed_ingress_component(
    selected: &mut HashSet<(String, String)>,
    ingress_map: &BTreeMap<String, Target>,
    component: &str,
) {
    if ingress_map.contains_key(component) {
        selected.insert((keys::TARGET_KIND_INGRESS.to_string(), component.to_string()));
    }
}

/// Adds every pipeline workload and every configured ingress component.
fn add_all_pipeline_targets(
    selected: &mut HashSet<(String, String)>,
    pipeline_names: &[String],
    ingress_map: &BTreeMap<String, Target>,
) {
    for project in pipeline_names {
        selected.insert((keys::TARGET_KIND_WORKLOAD.to_string(), project.clone()));
    }
    for component in ingress_map.keys() {
        add_changed_ingress_component(selected, ingress_map, component);
    }
}

/// Adds the edge ingress components for a Caddy or Authelia change.
fn add_changed_edge_ingress_targets(
    selected: &mut HashSet<(String, String)>,
    ingress_map: &BTreeMap<String, Target>,
) {
    let Some(components) = get_ingress_components(keys::INGRESS_GROUP_EDGE) else {
        return;
    };
    for component in components {
        add_changed_ingress_component(selected, ingress_map, component);
    }
}

/// Adds the targets a changed routes document selects.
fn add_targets_for_changed_routes(
    selected: &mut HashSet<(String, String)>,
    config: &Config,
    ingress_map: &BTreeMap<String, Target>,
    pipeline: &HashSet<String>,
    pipeline_names: &[String],
    observability_selected: bool,
) {
    for component in ingress_map.keys() {
        add_changed_ingress_component(selected, ingress_map, component);
    }
    if let Some(routes) = config
        .routes
        .as_ref()
        .and_then(|routes| routes.get(keys::ROUTES_KEY))
        .and_then(Value::as_array)
    {
        for route in routes {
            if let Some(project) = route
                .get(keys::COMPOSE_KEY)
                .and_then(|compose| compose.get(keys::PROJECT_KEY))
                .and_then(Value::as_str)
            {
                add_changed_workload(selected, pipeline, project);
            }
            if let Some(project) = route
                .get(keys::WORKLOAD_KEY)
                .and_then(|workload| workload.get(keys::PROJECT_KEY))
                .and_then(Value::as_str)
            {
                add_changed_workload(selected, pipeline, project);
            }
        }
    }
    if observability_selected {
        add_changed_workload(selected, pipeline, keys::OBSERVABILITY_PROJECT);
    }
    let routing_host = config
        .instance
        .get(keys::ROLES_KEY)
        .and_then(|roles| roles.get(keys::ROLE_INGRESS_ROUTING))
        .and_then(Value::as_str);
    if let Some(routing_host) = routing_host {
        for project in pipeline_names {
            if config.workloads[project]
                .get(keys::HOST_KEY)
                .and_then(Value::as_str)
                == Some(routing_host)
            {
                add_changed_workload(selected, pipeline, project);
            }
        }
    }
}

/// Maps normalized changed repository paths to selected target keys.
fn get_changed_file_targets(
    config: &Config,
    changed_paths: &[String],
    repository_root: Option<&Path>,
) -> HashSet<(String, String)> {
    let mut selected: HashSet<(String, String)> = HashSet::new();
    let ingress_map = build_ingress_target_map(config);
    let pipeline_names = get_pipeline_workload_names(config);
    let pipeline: HashSet<String> = pipeline_names.iter().cloned().collect();
    let observability_selected = pipeline.contains(keys::OBSERVABILITY_PROJECT);
    let overlay_prefixes = get_overlay_path_prefixes(config, repository_root);
    for path in changed_paths {
        match get_changed_path_selection(path, &overlay_prefixes) {
            ChangedPathSelection::WorkloadProject(project) => {
                add_changed_workload(&mut selected, &pipeline, project);
            }
            ChangedPathSelection::Probes => {
                if observability_selected {
                    add_changed_workload(&mut selected, &pipeline, keys::OBSERVABILITY_PROJECT);
                }
            }
            ChangedPathSelection::Routes => add_targets_for_changed_routes(
                &mut selected,
                config,
                &ingress_map,
                &pipeline,
                &pipeline_names,
                observability_selected,
            ),
            ChangedPathSelection::AllTargets => {
                add_all_pipeline_targets(&mut selected, &pipeline_names, &ingress_map);
            }
            ChangedPathSelection::Traefik => add_changed_ingress_component(
                &mut selected,
                &ingress_map,
                keys::INGRESS_COMPONENTS[0],
            ),
            ChangedPathSelection::EdgeIngress => {
                add_changed_edge_ingress_targets(&mut selected, &ingress_map);
            }
            ChangedPathSelection::Unrelated => {}
        }
    }
    selected
}

/// Adds explicitly selected projects to a target selection.
fn add_selected_projects(
    config: &Config,
    selection: &TargetSelection,
    selected: &mut HashSet<(String, String)>,
) -> Result<bool, ConfigError> {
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
        validate_workload_mode(config, project, selection.include_manual)?;
        selected.insert((keys::TARGET_KIND_WORKLOAD.to_string(), project.clone()));
    }
    Ok(explicit_selection)
}

/// Adds explicitly selected ingress components to a target selection.
fn add_selected_ingress(
    selection: &TargetSelection,
    ingress_map: &BTreeMap<String, Target>,
    selected: &mut HashSet<(String, String)>,
) -> Result<bool, ConfigError> {
    let Some(ingress) = &selection.ingress else {
        return Ok(false);
    };
    let groups: Vec<&str> = match ingress.as_str() {
        keys::INGRESS_GROUP_ALL => vec![keys::INGRESS_GROUP_ROUTING, keys::INGRESS_GROUP_EDGE],
        group => vec![group],
    };
    for group in groups {
        let Some(components) = get_ingress_components(group) else {
            return Err(fail(format!("unknown ingress group `{group}`")));
        };
        for component in components {
            if !ingress_map.contains_key(*component) {
                return Err(fail(
                    "ingress is not configured (add config/routes.yaml \
                     and ingress roles to deploy ingress)"
                        .to_string(),
                ));
            }
            selected.insert((keys::TARGET_KIND_INGRESS.to_string(), component.to_string()));
        }
    }
    Ok(true)
}

/// Resolves the host ids named by a selection, when any are named.
fn get_selected_host_ids(
    config: &Config,
    selection: &TargetSelection,
) -> Result<Option<HashSet<String>>, ConfigError> {
    if selection.hosts.is_empty() {
        return Ok(None);
    }
    let mut host_ids = HashSet::new();
    for value in &selection.hosts {
        let host = resolve_host_reference(config, value)?;
        host_ids.insert(
            host.get(keys::ID_KEY)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        );
    }
    Ok(Some(host_ids))
}

/// Builds one target for each selected key.
fn build_selected_targets(
    config: &Config,
    selection: &TargetSelection,
    selected: &HashSet<(String, String)>,
    ingress_map: &BTreeMap<String, Target>,
) -> Result<Vec<Target>, ConfigError> {
    let mut targets: Vec<Target> = Vec::new();
    for (kind, name) in selected {
        if kind == keys::TARGET_KIND_WORKLOAD {
            if !config.workloads.contains_key(name) {
                continue;
            }
            validate_workload_mode(config, name, selection.include_manual)?;
            targets.push(build_workload_target(config, name));
            continue;
        }
        if let Some(target) = ingress_map.get(name) {
            targets.push(target.clone());
        }
    }
    Ok(targets)
}

/// Filters resolved targets by scope, selected hosts and excluded projects.
fn filter_targets(
    targets: &mut Vec<Target>,
    selection: &TargetSelection,
    selected_hosts: &Option<HashSet<String>>,
) {
    match selection.scope.as_deref() {
        Some(keys::SCOPE_WORKLOADS) => {
            targets.retain(|target| target.kind == keys::TARGET_KIND_WORKLOAD);
        }
        Some(keys::SCOPE_INGRESS) => {
            targets.retain(|target| target.kind == keys::TARGET_KIND_INGRESS);
        }
        _ => {}
    }
    if let Some(host_ids) = selected_hosts {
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
}

/// Resolves selections into ordered targets without touching any host.
pub fn resolve_targets(
    config: &Config,
    selection: &TargetSelection,
) -> Result<Vec<Target>, ConfigError> {
    match selection.scope.as_deref() {
        None => {}
        Some(keys::SCOPE_WORKLOADS) | Some(keys::SCOPE_INGRESS) => {}
        Some(other) => return Err(fail(format!("unknown scope `{other}`"))),
    }
    let ingress_map = build_ingress_target_map(config);
    let mut selected: HashSet<(String, String)> = HashSet::new();
    let mut explicit_selection = add_selected_projects(config, selection, &mut selected)?;
    if add_selected_ingress(selection, &ingress_map, &mut selected)? {
        explicit_selection = true;
    }
    let changed_paths: Vec<String> = selection
        .changed_files
        .iter()
        .map(|path| normalize_changed_path(path, selection.repository_root.as_deref()))
        .filter(|path| !path.is_empty())
        .collect();
    if !changed_paths.is_empty() {
        explicit_selection = true;
        selected.extend(get_changed_file_targets(
            config,
            &changed_paths,
            selection.repository_root.as_deref(),
        ));
    }
    let selected_hosts = get_selected_host_ids(config, selection)?;
    if !selection.hosts.is_empty() && !explicit_selection {
        add_all_pipeline_targets(
            &mut selected,
            &get_pipeline_workload_names(config),
            &ingress_map,
        );
    }
    if !explicit_selection && selection.hosts.is_empty() {
        return Err(fail(
            "no targets selected; pass --project, --all-workloads, \
             --ingress, --host or --changed-file",
        ));
    }
    let mut targets = build_selected_targets(config, selection, &selected, &ingress_map)?;
    filter_targets(&mut targets, selection, &selected_hosts);
    targets.sort_by(compare_targets);
    Ok(targets)
}
