use crate::config::{Config, get_optional_string_field};
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::format::{format_json_document, join_lines};
use crate::render::routes::address_value;
use crate::render::value::{
    get_host_alias, get_nested_string_field, get_object_field, get_optional_string_field_value,
    get_string_field, insert_optional_string,
};
use serde_json::{Map, Value};

/// Returns a deploy host's `user@address` SSH target.
pub fn deploy_target(host: &Value) -> String {
    let user = get_nested_string_field(host, keys::DEPLOY_KEY, keys::USER_KEY);
    let address_key = get_nested_string_field(host, keys::DEPLOY_KEY, keys::ADDRESS_KEY);
    format!("{user}@{}", address_value(host, &address_key))
}

/// Derives a workload's sync host aliases as `[build_on, host]`, deduplicated.
pub fn sync_aliases(config: &Config, project: &str) -> Vec<String> {
    let workload = &config.workloads[project];
    let mut aliases = Vec::new();
    if let Some(build_on) = get_optional_string_field_value(workload, keys::BUILD_ON_KEY) {
        aliases.push(get_host_alias(&config.hosts_by_id[&build_on]));
    }
    let host_alias =
        get_host_alias(&config.hosts_by_id[&get_string_field(workload, keys::HOST_KEY)]);
    if !aliases.contains(&host_alias) {
        aliases.push(host_alias);
    }
    aliases
}

/// Renders the SSH client config include.
pub fn render_ssh_config(config: &Config) -> Result<String, ConfigError> {
    let mut lines = vec![keys::RENDERED_COMMENT.to_string()];
    lines.extend(
        keys::SSH_INCLUDE_COMMENT
            .iter()
            .map(|line| line.to_string()),
    );
    for host in &config.hosts {
        let Some(ssh) = get_object_field(host, keys::SSH_KEY) else {
            continue;
        };
        if ssh.is_null() {
            continue;
        }
        let ssh_object = ssh.as_object().cloned().unwrap_or_default();
        let mut names = get_string_field(host, keys::ID_KEY);
        if let Some(alias) = get_optional_string_field(&ssh_object, keys::ALIAS_KEY) {
            names = format!("{names} {alias}");
        }
        lines.push(String::new());
        lines.push(format!("{}{names}", keys::HOST_DIRECTIVE_PREFIX));
        let address_key = get_string_field(&Value::Object(ssh_object.clone()), keys::ADDRESS_KEY);
        lines.push(format!(
            "{}{}",
            keys::HOSTNAME_DIRECTIVE_PREFIX,
            address_value(host, &address_key)
        ));
        lines.push(format!(
            "{}{}",
            keys::USER_DIRECTIVE_PREFIX,
            get_string_field(&Value::Object(ssh_object.clone()), keys::USER_KEY)
        ));
        append_ssh_identity_lines(&mut lines, &ssh_object);
    }
    Ok(join_lines(&lines))
}

/// Appends the identity-file lines of one SSH host block, when configured.
fn append_ssh_identity_lines(lines: &mut Vec<String>, ssh: &Map<String, Value>) {
    if let Some(identity_file) = get_optional_string_field(ssh, keys::IDENTITY_FILE_KEY) {
        lines.push(format!(
            "{}{identity_file}",
            keys::IDENTITY_FILE_DIRECTIVE_PREFIX
        ));
        lines.push(keys::IDENTITIES_ONLY_DIRECTIVE.to_string());
    }
}

/// Renders `deploy/hosts.json`.
pub fn render_deploy_hosts_json(config: &Config) -> Result<String, ConfigError> {
    let mut entries = Map::new();
    for project in config.workloads.keys() {
        let workload = &config.workloads[project];
        let host = &config.hosts_by_id[&get_string_field(workload, keys::HOST_KEY)];
        let mut entry = Map::new();
        entry.insert(
            keys::HOSTS_KEY.to_string(),
            Value::String(sync_aliases(config, project).join(" ")),
        );
        entry.insert(
            keys::TARGET_KEY.to_string(),
            Value::String(deploy_target(host)),
        );
        entry.insert(
            keys::CHECKOUT_FIELD_KEY.to_string(),
            Value::String(get_nested_string_field(
                host,
                keys::DEPLOY_KEY,
                keys::CHECKOUT_FIELD_KEY,
            )),
        );
        entry.insert(
            keys::MODE_KEY.to_string(),
            Value::String(get_string_field(workload, keys::MODE_KEY)),
        );
        append_deploy_host_optionals(config, workload, &mut entry);
        entries.insert(project.clone(), Value::Object(entry));
    }
    Ok(format_json_document(&Value::Object(entries)))
}

/// Appends the optional build-on, reason and workflow fields of one entry.
fn append_deploy_host_optionals(config: &Config, workload: &Value, entry: &mut Map<String, Value>) {
    if let Some(build_on) = get_optional_string_field_value(workload, keys::BUILD_ON_KEY) {
        entry.insert(
            keys::BUILD_ON_KEY.to_string(),
            Value::String(get_host_alias(&config.hosts_by_id[&build_on])),
        );
    }
    insert_optional_string(workload, entry, keys::REASON_KEY);
    insert_optional_string(workload, entry, keys::WORKFLOW_KEY);
}

/// Renders the host columns of every host that has a deploy block.
fn render_deploy_host_lines<F>(config: &Config, mut columns: F) -> String
where
    F: FnMut(&Value) -> Vec<String>,
{
    let mut lines = vec![keys::RENDERED_COMMENT.to_string()];
    for host in &config.hosts {
        if get_object_field(host, keys::DEPLOY_KEY).is_none_or(Value::is_null) {
            continue;
        }
        lines.push(columns(host).join(keys::TSV_SEPARATOR));
    }
    join_lines(&lines)
}

/// Renders `deploy/sync-hosts.tsv`.
pub fn render_deploy_sync_hosts_tsv(config: &Config) -> Result<String, ConfigError> {
    Ok(render_deploy_host_lines(config, |host| {
        vec![
            get_string_field(host, keys::ALIAS_KEY),
            deploy_target(host),
            get_nested_string_field(host, keys::DEPLOY_KEY, keys::CHECKOUT_FIELD_KEY),
        ]
    }))
}

/// Renders `ingress/hosts.tsv`.
pub fn render_ingress_hosts_tsv(config: &Config) -> Result<String, ConfigError> {
    Ok(render_deploy_host_lines(config, |host| {
        vec![get_string_field(host, keys::ALIAS_KEY), deploy_target(host)]
    }))
}
