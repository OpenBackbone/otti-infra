//! Deployment target resolution from a validated config.
//!
//! Ported from otti-platform `platform/apply/apply.py` (`resolve_targets`
//! and friends, Apache-2.0): same selections, same errors, same ordering,
//! including changed-file mapping (`changed_file_targets`).

use crate::config::{Config, get_optional_string_field, get_route_documents, get_route_project};
use crate::constant as keys;
use crate::error::{ConfigError, fail};
use crate::text::strip_python_whitespace;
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
#[derive(Debug, Clone, Default)]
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
            workload.get(keys::MODE_KEY).and_then(Value::as_str)
                == Some(keys::WORKLOAD_MODE_PIPELINE)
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
    Err(build_named_message(keys::UNKNOWN_HOST_MESSAGE, value))
}

/// Builds one error from a message template and the name it reports.
fn build_named_message(template: &str, name: &str) -> ConfigError {
    fail(template.replace(keys::MESSAGE_PLACEHOLDER, name))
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
    for (group, role_key) in keys::INGRESS_GROUP_ROLES {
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
                    host_alias: get_optional_host_alias(host),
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
        host_alias: get_optional_host_alias(host),
        group: None,
        mode,
    }
}

/// Returns the alias of one host document, when it declares one.
fn get_optional_host_alias(host: &Value) -> Option<String> {
    host.as_object()
        .and_then(|object| get_optional_string_field(object, keys::ALIAS_KEY))
}

/// Returns the mode of one workload, defaulting to `pipeline`.
fn get_workload_mode(config: &Config, project: &str) -> String {
    config.workloads[project]
        .get(keys::MODE_KEY)
        .and_then(Value::as_str)
        .unwrap_or(keys::WORKLOAD_MODE_PIPELINE)
        .to_string()
}

/// Rejects applying one workload whose mode forbids it in this selection.
fn validate_workload_mode(
    config: &Config,
    project: &str,
    include_manual: bool,
    allow_removal_modes: bool,
) -> Result<(), ConfigError> {
    if allow_removal_modes {
        return Ok(());
    }
    let mode = get_workload_mode(config, project);
    if mode == keys::WORKLOAD_MODE_SCAFFOLD {
        return Err(build_named_message(
            keys::SCAFFOLD_WORKLOAD_MESSAGE,
            project,
        ));
    }
    if mode == keys::WORKLOAD_MODE_MANUAL && !include_manual {
        return Err(build_named_message(keys::MANUAL_WORKLOAD_MESSAGE, project));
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
///
/// `repository_root` is the resolved root, canonicalized once by the caller.
pub(crate) fn normalize_changed_path(value: &str, repository_root: Option<&Path>) -> String {
    let mut path =
        strip_python_whitespace(value).replace(keys::WINDOWS_PATH_SEPARATOR, keys::PATH_SEPARATOR);
    while let Some(stripped) = path.strip_prefix(keys::CURRENT_DIRECTORY_PREFIX) {
        path = stripped.to_string();
    }
    if let Some(root) = repository_root {
        let root_text = root.display().to_string();
        let prefix = format!(
            "{}{}",
            root_text.trim_end_matches(keys::PATH_SEPARATOR),
            keys::PATH_SEPARATOR
        );
        if let Some(stripped) = path.strip_prefix(&prefix) {
            path = stripped.to_string();
        }
    }
    path
}

/// Returns the repository root that changed paths are relative to.
///
/// A bare relative config directory such as `config` has an empty parent,
/// which names the working directory the paths were given from.
pub fn get_repository_root(config: &Path) -> Option<PathBuf> {
    match config.parent() {
        Some(parent) if parent.as_os_str().is_empty() => std::env::current_dir().ok(),
        Some(parent) => Some(parent.to_path_buf()),
        None => None,
    }
}

/// Resolves a repository root once for changed-path normalization.
///
/// A relative root (from `--config ../config`) must still prefix-match an
/// absolute changed path, as in Python.
fn resolve_repository_root(repository_root: Option<&Path>) -> Option<PathBuf> {
    repository_root.map(|root| root.canonicalize().unwrap_or_else(|_| root.to_path_buf()))
}

/// Returns repo-relative prefixes for configured blueprint overlay dirs.
fn get_overlay_path_prefixes(config: &Config, resolved_root: Option<&Path>) -> Vec<String> {
    let Some(root) = resolved_root else {
        return Vec::new();
    };
    let mut prefixes = Vec::new();
    for directory in &config.blueprint_directories {
        let Ok(relative) = directory.strip_prefix(root) else {
            continue;
        };
        if relative.as_os_str().is_empty() {
            continue;
        }
        let text = relative
            .to_string_lossy()
            .replace(keys::WINDOWS_PATH_SEPARATOR, keys::PATH_SEPARATOR);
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
    // A workload document path is consumed here (nested ones select
    // nothing); other paths under the directory fall through to the
    // overlay prefixes below, as in Python.
    if path.starts_with(keys::CHANGED_WORKLOADS_PREFIX) && path.ends_with(keys::YAML_SUFFIX) {
        let relative = &path[keys::CHANGED_WORKLOADS_PREFIX.len()..];
        return match relative.contains(keys::PATH_SEPARATOR) {
            true => ChangedPathSelection::Unrelated,
            false => ChangedPathSelection::WorkloadProject(
                &relative[..relative.len() - keys::YAML_SUFFIX.len()],
            ),
        };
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
) {
    for component in ingress_map.keys() {
        add_changed_ingress_component(selected, ingress_map, component);
    }
    if let Some(routes) = &config.routes {
        add_route_projects(selected, get_route_documents(routes), pipeline);
    }
    add_changed_workload(selected, pipeline, keys::OBSERVABILITY_PROJECT);
    add_routing_host_workloads(selected, config, pipeline, pipeline_names);
}

/// Adds the workloads named by route compose and workload sections.
fn add_route_projects(
    selected: &mut HashSet<(String, String)>,
    routes: &[Value],
    pipeline: &HashSet<String>,
) {
    for route in routes {
        if let Some(project) = get_route_project(route, keys::COMPOSE_KEY) {
            add_changed_workload(selected, pipeline, project);
        }
        if let Some(project) = get_route_project(route, keys::WORKLOAD_KEY) {
            add_changed_workload(selected, pipeline, project);
        }
    }
}

/// Adds pipeline workloads running on the ingress routing host.
fn add_routing_host_workloads(
    selected: &mut HashSet<(String, String)>,
    config: &Config,
    pipeline: &HashSet<String>,
    pipeline_names: &[String],
) {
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
    resolved_root: Option<&Path>,
    ingress_map: &BTreeMap<String, Target>,
    pipeline_names: &[String],
) -> HashSet<(String, String)> {
    let mut selected: HashSet<(String, String)> = HashSet::new();
    let pipeline: HashSet<String> = pipeline_names.iter().cloned().collect();
    let overlay_prefixes = get_overlay_path_prefixes(config, resolved_root);
    for path in changed_paths {
        add_changed_path_targets(
            &mut selected,
            path,
            config,
            &overlay_prefixes,
            ingress_map,
            &pipeline,
            pipeline_names,
        );
    }
    selected
}

/// Adds the targets one normalized changed path selects.
fn add_changed_path_targets(
    selected: &mut HashSet<(String, String)>,
    path: &str,
    config: &Config,
    overlay_prefixes: &[String],
    ingress_map: &BTreeMap<String, Target>,
    pipeline: &HashSet<String>,
    pipeline_names: &[String],
) {
    match get_changed_path_selection(path, overlay_prefixes) {
        ChangedPathSelection::WorkloadProject(project) => {
            add_changed_workload(selected, pipeline, project);
        }
        ChangedPathSelection::Probes => {
            add_changed_workload(selected, pipeline, keys::OBSERVABILITY_PROJECT);
        }
        ChangedPathSelection::Routes => {
            add_targets_for_changed_routes(selected, config, ingress_map, pipeline, pipeline_names)
        }
        ChangedPathSelection::AllTargets => {
            add_all_pipeline_targets(selected, pipeline_names, ingress_map);
        }
        ChangedPathSelection::Traefik => {
            add_changed_ingress_component(selected, ingress_map, keys::INGRESS_COMPONENTS[0])
        }
        ChangedPathSelection::EdgeIngress => {
            add_changed_edge_ingress_targets(selected, ingress_map);
        }
        ChangedPathSelection::Unrelated => {}
    }
}

/// Adds explicitly selected projects to a target selection.
fn add_selected_projects(
    config: &Config,
    selection: &TargetSelection,
    selected: &mut HashSet<(String, String)>,
    pipeline_names: &[String],
    allow_removal_modes: bool,
) -> Result<bool, ConfigError> {
    let mut explicit_selection = false;
    if selection.all_workloads {
        explicit_selection = true;
        for project in pipeline_names {
            selected.insert((keys::TARGET_KIND_WORKLOAD.to_string(), project.clone()));
        }
    }
    for project in &selection.projects {
        explicit_selection = true;
        if !config.workloads.contains_key(project) {
            return Err(build_named_message(keys::UNKNOWN_WORKLOAD_MESSAGE, project));
        }
        validate_workload_mode(
            config,
            project,
            selection.include_manual,
            allow_removal_modes,
        )?;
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
        keys::INGRESS_GROUP_ALL => keys::INGRESS_GROUP_ROLES
            .iter()
            .map(|(group, _role)| *group)
            .collect(),
        group => vec![group],
    };
    for group in groups {
        let Some(components) = get_ingress_components(group) else {
            return Err(build_named_message(
                keys::UNKNOWN_INGRESS_GROUP_MESSAGE,
                group,
            ));
        };
        for component in components {
            if !ingress_map.contains_key(*component) {
                return Err(fail(keys::INGRESS_NOT_CONFIGURED_MESSAGE));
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
    allow_removal_modes: bool,
) -> Result<Vec<Target>, ConfigError> {
    let mut targets: Vec<Target> = Vec::new();
    for (kind, name) in selected {
        if kind == keys::TARGET_KIND_WORKLOAD {
            if !config.workloads.contains_key(name) {
                continue;
            }
            validate_workload_mode(config, name, selection.include_manual, allow_removal_modes)?;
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

/// Rejects a scope that is neither workloads nor ingress.
fn validate_scope(selection: &TargetSelection) -> Result<(), ConfigError> {
    match selection.scope.as_deref() {
        None => Ok(()),
        Some(keys::SCOPE_WORKLOADS) | Some(keys::SCOPE_INGRESS) => Ok(()),
        Some(other) => Err(build_named_message(keys::UNKNOWN_SCOPE_MESSAGE, other)),
    }
}

/// Returns the normalized, non-empty changed paths of a selection.
fn get_normalized_changed_paths(
    selection: &TargetSelection,
    resolved_root: Option<&Path>,
) -> Vec<String> {
    selection
        .changed_files
        .iter()
        .map(|path| normalize_changed_path(path, resolved_root))
        .filter(|path| !path.is_empty())
        .collect()
}

/// Resolves selections into ordered targets without touching any host.
pub fn resolve_targets(
    config: &Config,
    selection: &TargetSelection,
) -> Result<Vec<Target>, ConfigError> {
    resolve_targets_with_removal_modes(config, selection, false)
}

/// Resolves removal (teardown) targets: workloads gates on apply modes.
///
/// Decommission scaffolds a workload first, tears it down, then deletes
/// its config, so teardown must admit `scaffold` (and `manual`) workloads
/// that apply resolution rejects. Everything else — unknown names,
/// hosts, exclusions, ordering — matches [`resolve_targets`].
pub(crate) fn resolve_removal_targets(
    config: &Config,
    selection: &TargetSelection,
) -> Result<Vec<Target>, ConfigError> {
    resolve_targets_with_removal_modes(config, selection, true)
}

fn resolve_targets_with_removal_modes(
    config: &Config,
    selection: &TargetSelection,
    allow_removal_modes: bool,
) -> Result<Vec<Target>, ConfigError> {
    validate_scope(selection)?;
    let ingress_map = build_ingress_target_map(config);
    let pipeline_names = get_pipeline_workload_names(config);
    let resolved_root = resolve_repository_root(selection.repository_root.as_deref());
    let mut selected: HashSet<(String, String)> = HashSet::new();
    let mut explicit_selection = add_selected_projects(
        config,
        selection,
        &mut selected,
        &pipeline_names,
        allow_removal_modes,
    )?;
    if add_selected_ingress(selection, &ingress_map, &mut selected)? {
        explicit_selection = true;
    }
    let changed_paths = get_normalized_changed_paths(selection, resolved_root.as_deref());
    if !changed_paths.is_empty() {
        explicit_selection = true;
        selected.extend(get_changed_file_targets(
            config,
            &changed_paths,
            resolved_root.as_deref(),
            &ingress_map,
            &pipeline_names,
        ));
    }
    let selected_hosts = get_selected_host_ids(config, selection)?;
    if !selection.hosts.is_empty() && !explicit_selection {
        add_all_pipeline_targets(&mut selected, &pipeline_names, &ingress_map);
    }
    if !explicit_selection && selection.hosts.is_empty() {
        return Err(fail(keys::NO_TARGETS_SELECTED_MESSAGE));
    }
    let mut targets = build_selected_targets(
        config,
        selection,
        &selected,
        &ingress_map,
        allow_removal_modes,
    )?;
    filter_targets(&mut targets, selection, &selected_hosts);
    targets.sort_by(compare_targets);
    Ok(targets)
}
