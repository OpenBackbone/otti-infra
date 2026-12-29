//! Prometheus scrape config and public Alloy config.
use super::read_required_text;
use super::references::{require_address, require_zone, workload_host};
use crate::config::Config;
use crate::constant as keys;
use crate::error::ConfigError;
use crate::render::format::yaml_document_text;
use crate::render::value::{build_object, get_present_field, get_string_field};
use crate::text::build_templated_text;
use serde_json::{Map, Value};
use std::path::Path;

/// Builds one blackbox relabel rule in Python document order.
fn build_relabel_rule(
    source_labels: Option<&[&str]>,
    target_label: &str,
    replacement: Option<&str>,
) -> Value {
    let mut entries: Vec<(&str, Value)> = Vec::new();
    if let Some(source_labels) = source_labels {
        entries.push((
            keys::SOURCE_LABELS_KEY,
            Value::Array(
                source_labels
                    .iter()
                    .map(|label| Value::String(label.to_string()))
                    .collect(),
            ),
        ));
    }
    entries.push((
        keys::TARGET_LABEL_KEY,
        Value::String(target_label.to_string()),
    ));
    if let Some(replacement) = replacement {
        entries.push((
            keys::REPLACEMENT_KEY,
            Value::String(replacement.to_string()),
        ));
    }
    build_object(entries)
}

/// Builds the blackbox exporter's relabel rules.
fn build_blackbox_relabel_configs() -> Vec<Value> {
    vec![
        build_relabel_rule(
            Some(&[keys::BLACKBOX_ADDRESS_LABEL]),
            keys::PARAM_TARGET_LABEL,
            None,
        ),
        build_relabel_rule(Some(&[keys::MODULE_KEY]), keys::PARAM_MODULE_LABEL, None),
        build_relabel_rule(
            Some(&[keys::PARAM_TARGET_LABEL]),
            keys::SCHEMA_INSTANCE,
            None,
        ),
        build_relabel_rule(
            None,
            keys::BLACKBOX_ADDRESS_LABEL,
            Some(keys::BLACKBOX_REPLACEMENT),
        ),
    ]
}

/// Builds the blackbox scrape job.
fn build_blackbox_job() -> Value {
    build_object(vec![
        (
            keys::JOB_NAME_KEY,
            Value::String(keys::BLACKBOX_JOB_NAME.to_string()),
        ),
        (
            keys::METRICS_PATH_KEY,
            Value::String(keys::PROBE_METRICS_PATH.to_string()),
        ),
        (
            keys::SCRAPE_INTERVAL_KEY,
            Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
        ),
        (
            keys::FILE_SD_CONFIGS_KEY,
            Value::Array(vec![build_object(vec![(
                keys::FILES_KEY,
                Value::Array(vec![Value::String(
                    keys::PROMETHEUS_TARGETS_FILE.to_string(),
                )]),
            )])]),
        ),
        (
            keys::RELABEL_CONFIGS_KEY,
            Value::Array(build_blackbox_relabel_configs()),
        ),
    ])
}

/// Builds one Prometheus job with a single static target.
fn build_static_config_job(job_name: &str, target: &str) -> Value {
    build_object(vec![
        (keys::JOB_NAME_KEY, Value::String(job_name.to_string())),
        (
            keys::STATIC_CONFIGS_KEY,
            Value::Array(vec![build_object(vec![(
                keys::TARGETS_KEY,
                Value::Array(vec![Value::String(target.to_string())]),
            )])]),
        ),
    ])
}

/// Appends the node-exporter job when any host publishes one.
fn append_unix_job(config: &Config, jobs: &mut Vec<Value>) -> Result<(), ConfigError> {
    let mut unix_targets = Vec::new();
    for host in &config.hosts {
        let monitoring = match get_present_field(host, keys::MONITORING_KEY) {
            Some(monitoring) => monitoring,
            None => continue,
        };
        let job_host = match monitoring
            .get(keys::NODE_EXPORTER_JOB_HOST_KEY)
            .and_then(Value::as_str)
        {
            Some(job_host) => job_host.to_string(),
            None => continue,
        };
        let ip = require_address(host, keys::LAN_KEY, keys::NODE_EXPORTER_JOB_HOST_KEY)?;
        unix_targets.push(build_object(vec![
            (
                keys::TARGETS_KEY,
                Value::Array(vec![Value::String(build_templated_text(
                    keys::NODE_EXPORTER_TARGET_FORMAT,
                    &[("{ip}", &ip)],
                ))]),
            ),
            (
                keys::LABELS_KEY,
                build_object(vec![(keys::HOST_KEY, Value::String(job_host))]),
            ),
        ]));
    }
    if !unix_targets.is_empty() {
        jobs.push(build_object(vec![
            (
                keys::JOB_NAME_KEY,
                Value::String(keys::UNIX_JOB_NAME.to_string()),
            ),
            (keys::STATIC_CONFIGS_KEY, Value::Array(unix_targets)),
        ]));
    }
    Ok(())
}

/// Returns one scrape port as plain text.
fn get_port_text(scrape: &Value) -> String {
    match scrape.get(keys::PORT_KEY) {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

/// Builds one workload scrape job.
fn build_workload_scrape_job(
    config: &Config,
    project: &str,
    scrape: &Value,
) -> Result<Value, ConfigError> {
    let scrape_host = workload_host(config, project)?;
    let purpose = build_templated_text(keys::SCRAPE_PURPOSE_FORMAT, &[("{project}", project)]);
    let ip = require_address(&scrape_host, keys::LAN_KEY, &purpose)?;
    let target = build_templated_text(
        keys::SCRAPE_TARGET_FORMAT,
        &[("{ip}", &ip), ("{port}", &get_port_text(scrape))],
    );
    let mut static_config = Map::new();
    static_config.insert(
        keys::TARGETS_KEY.to_string(),
        Value::Array(vec![Value::String(target)]),
    );
    if let Some(labels) = scrape.get(keys::LABELS_KEY).and_then(Value::as_object)
        && !labels.is_empty()
    {
        static_config.insert(keys::LABELS_KEY.to_string(), Value::Object(labels.clone()));
    }
    Ok(build_object(vec![
        (
            keys::JOB_NAME_KEY,
            Value::String(get_string_field(scrape, keys::JOB_KEY)),
        ),
        (
            keys::STATIC_CONFIGS_KEY,
            Value::Array(vec![Value::Object(static_config)]),
        ),
    ]))
}

/// Appends one scrape job per pipeline workload declaring one.
fn append_workload_scrape_jobs(config: &Config, jobs: &mut Vec<Value>) -> Result<(), ConfigError> {
    for (project, workload) in &config.workloads {
        let scrape = match get_present_field(workload, keys::SCRAPE_KEY) {
            Some(scrape) => scrape.clone(),
            None => continue,
        };
        let mode = workload
            .get(keys::MODE_KEY)
            .and_then(Value::as_str)
            .unwrap_or(keys::WORKLOAD_MODE_PIPELINE);
        if mode != keys::WORKLOAD_MODE_PIPELINE {
            continue;
        }
        jobs.push(build_workload_scrape_job(config, project, &scrape)?);
    }
    Ok(())
}

/// Builds the Prometheus configuration document from its scrape jobs.
fn build_prometheus_document(jobs: Vec<Value>) -> Value {
    build_object(vec![
        (
            keys::GLOBAL_KEY,
            build_object(vec![
                (
                    keys::SCRAPE_INTERVAL_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
                ),
                (
                    keys::SCRAPE_TIMEOUT_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_TIMEOUT.to_string()),
                ),
                (
                    keys::EVALUATION_INTERVAL_KEY,
                    Value::String(keys::PROMETHEUS_SCRAPE_INTERVAL.to_string()),
                ),
            ]),
        ),
        (
            keys::RULE_FILES_KEY,
            Value::Array(vec![Value::String(keys::PROMETHEUS_RULES_FILE.to_string())]),
        ),
        (keys::SCRAPE_CONFIGS_KEY, Value::Array(jobs)),
    ])
}

/// Renders the clean Prometheus configuration for the observability project.
pub fn render_observability_prometheus(config: &Config) -> Result<String, ConfigError> {
    let mut jobs = vec![
        build_blackbox_job(),
        build_static_config_job(keys::PROMETHEUS_JOB_NAME, keys::LOCALHOST_PROMETHEUS_TARGET),
        build_static_config_job(keys::LOKI_JOB_NAME, keys::LOKI_PROMETHEUS_TARGET),
        build_static_config_job(keys::GRAFANA_KEY, keys::GRAFANA_PROMETHEUS_TARGET),
    ];
    append_unix_job(config, &mut jobs)?;
    append_workload_scrape_jobs(config, &mut jobs)?;
    yaml_document_text(&build_prometheus_document(jobs))
}

/// Renders the edge `public.alloy` scrape config from its template.
pub fn render_public_alloy(config: &Config, repository_root: &Path) -> Result<String, ConfigError> {
    let template_path = repository_root.join(keys::OBSERVABILITY_TEMPLATE_PATH);
    let template = read_required_text(&template_path)?;
    let domain = match config
        .instance
        .get(keys::PUBLIC_DOMAIN_KEY)
        .and_then(Value::as_str)
    {
        Some(domain) => domain.to_string(),
        None => require_zone(config, keys::OUTPUT_AGENT_PUBLIC_ALLOY)?,
    };
    let escaped_domain = domain.replace(keys::DOT, keys::ESCAPED_DOT);
    Ok(template.replace(keys::ZONE_REGEX_PLACEHOLDER, &escaped_domain))
}
