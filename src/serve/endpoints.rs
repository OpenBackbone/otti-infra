//! Read-only service endpoints (health, topology, validate, status, diff) and timestamps.

use super::drift::get_live_labels;
use super::http::{build_error_response, build_json_response, percent_decode_query_value};
use super::{
    BTreeSet, GitSync, Map, ServeHttpRequest, ServeState, Target, Value, build_declared_targets,
    build_templated_text, get_applied_snapshot, get_checkout_keep_list, get_checkouts_directory,
    keys, prepare_checkout_config,
};
use crate::apply::get_target_label;
use crate::diff::unified_file_diff;
use crate::http::HttpResponse;
use crate::render::output::RenderedOutputs;
use crate::render_emitters::render_all;
use crate::topology::TargetSelection;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Builds the health response: a fixed ok status.
pub(super) fn build_health_response() -> HttpResponse {
    let mut body = Map::new();
    body.insert(
        keys::SERVE_STATUS_KEY.to_string(),
        Value::String(keys::SERVE_OK_VALUE.to_string()),
    );
    build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
}

/// Returns the current UTC time as an RFC 3339 timestamp.
pub(super) fn build_serve_timestamp_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    format_serve_timestamp(seconds)
}

/// Formats epoch seconds as an RFC 3339 UTC timestamp.
///
/// The calendar conversion is the civil-from-days algorithm over
/// 400-year eras, flattened to a year, month and day.
fn format_serve_timestamp(total_seconds: u64) -> String {
    let days = total_seconds / keys::SERVE_TIMESTAMP_SECONDS_PER_DAY;
    let day_seconds = total_seconds % keys::SERVE_TIMESTAMP_SECONDS_PER_DAY;
    let shifted = days + keys::SERVE_TIMESTAMP_EPOCH_SHIFT_DAYS;
    let era = shifted / keys::SERVE_TIMESTAMP_ERA_DAYS;
    let day_of_era = shifted - era * keys::SERVE_TIMESTAMP_ERA_DAYS;
    let year_of_era = (day_of_era - day_of_era / keys::SERVE_TIMESTAMP_QUADRENNIUM_DAYS
        + day_of_era / keys::SERVE_TIMESTAMP_CENTURY_DAYS
        - day_of_era / (keys::SERVE_TIMESTAMP_ERA_DAYS - 1))
        / keys::SERVE_TIMESTAMP_YEAR_DAYS;
    let year = year_of_era + era * keys::SERVE_TIMESTAMP_YEARS_PER_ERA;
    let day_of_year = day_of_era
        - (keys::SERVE_TIMESTAMP_YEAR_DAYS * year_of_era
            + year_of_era / keys::SERVE_TIMESTAMP_LEAP_CYCLE_YEARS
            - year_of_era / keys::SERVE_TIMESTAMP_CENTURY_YEARS);
    let month_prime = (keys::SERVE_TIMESTAMP_MONTH_BLOCK_MONTHS * day_of_year
        + keys::SERVE_TIMESTAMP_MONTH_BLOCK_OFFSET)
        / keys::SERVE_TIMESTAMP_MONTH_BLOCK_DAYS;
    let day = day_of_year
        - (keys::SERVE_TIMESTAMP_MONTH_BLOCK_DAYS * month_prime
            + keys::SERVE_TIMESTAMP_MONTH_BLOCK_OFFSET)
            / keys::SERVE_TIMESTAMP_MONTH_BLOCK_MONTHS
        + 1;
    let month = match month_prime {
        10 | 11 => month_prime - keys::SERVE_TIMESTAMP_MONTH_PRIME_YEAR_END_OFFSET,
        _month_prime => month_prime + keys::SERVE_TIMESTAMP_MONTH_PRIME_OFFSET,
    };
    let year = match month {
        1 | 2 => year + 1,
        _month => year,
    };
    format!(
        "{}{}{}{}{}{}{}{}{}{}{}{}",
        year,
        keys::SERVE_TIMESTAMP_DATE_SEPARATOR,
        pad_timestamp_field(month),
        keys::SERVE_TIMESTAMP_DATE_SEPARATOR,
        pad_timestamp_field(day),
        keys::SERVE_TIMESTAMP_DATE_TIME_SEPARATOR,
        pad_timestamp_field(day_seconds / keys::SERVE_TIMESTAMP_SECONDS_PER_HOUR),
        keys::SERVE_TIMESTAMP_TIME_SEPARATOR,
        pad_timestamp_field(
            (day_seconds % keys::SERVE_TIMESTAMP_SECONDS_PER_HOUR)
                / keys::SERVE_TIMESTAMP_SECONDS_PER_MINUTE
        ),
        keys::SERVE_TIMESTAMP_TIME_SEPARATOR,
        pad_timestamp_field(day_seconds % keys::SERVE_TIMESTAMP_SECONDS_PER_MINUTE),
        keys::SERVE_TIMESTAMP_UTC_SUFFIX
    )
}

/// Returns one timestamp field zero-padded to two digits.
fn pad_timestamp_field(value: u64) -> String {
    let text = value.to_string();
    match text.len() {
        1 => format!("{}{}", keys::JSON_ZERO_TEXT, text),
        _length => text,
    }
}

/// Resolves every declared target, or the error response naming the failure.
pub(super) fn get_declared_targets(state: &ServeState) -> Result<Vec<Target>, HttpResponse> {
    build_declared_targets(state)
        .map_err(|message| build_error_response(keys::HTTP_ERROR_STATUS_MINIMUM, &message))
}

/// Builds the declared topology response from the served config.
pub(super) fn build_topology_response(state: &ServeState) -> HttpResponse {
    match get_declared_targets(state) {
        Ok(targets) => {
            let listed: Vec<Value> = targets.iter().map(Target::convert_to_json).collect();
            let mut body = Map::new();
            body.insert(keys::TARGETS_KEY.to_string(), Value::Array(listed));
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
        }
        Err(response) => response,
    }
}

/// Builds the declared config validation response.
pub(super) fn build_validate_response(state: &ServeState) -> HttpResponse {
    match build_declared_targets(state) {
        Ok(_targets) => {
            let mut body = Map::new();
            body.insert(keys::SERVE_VALID_KEY.to_string(), Value::Bool(true));
            build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
        }
        Err(message) => {
            let mut body = Map::new();
            body.insert(keys::SERVE_VALID_KEY.to_string(), Value::Bool(false));
            body.insert(keys::ERROR_KEY.to_string(), Value::String(message));
            build_json_response(keys::HTTP_ERROR_STATUS_MINIMUM, Value::Object(body))
        }
    }
}

/// Builds one JSON array of strings.
pub(super) fn build_string_array(values: &[String]) -> Value {
    Value::Array(
        values
            .iter()
            .map(|value| Value::String(value.clone()))
            .collect(),
    )
}

/// Inserts `otti_available` into `body` and returns an HTTP 200 JSON response.
pub(super) fn build_otti_availability_response(
    mut body: Map<String, Value>,
    otti_available: bool,
) -> HttpResponse {
    body.insert(
        keys::SERVE_OTTI_AVAILABLE_KEY.to_string(),
        Value::Bool(otti_available),
    );
    build_json_response(keys::HTTP_OK_STATUS, Value::Object(body))
}

/// Builds the declared-versus-live status response.
///
/// Declared-only operation keeps working with Otti down: an unset or
/// unreachable Otti server reports `otti_available` false with empty
/// alive and stopped lists instead of failing the request.
pub(super) fn build_status_response(state: &ServeState) -> HttpResponse {
    match get_declared_targets(state) {
        Ok(targets) => {
            let declared: Vec<String> = targets.iter().map(get_target_label).collect();
            let applied_snapshot = get_applied_snapshot(state);
            let applied: Vec<String> = applied_snapshot.iter().cloned().collect();
            let pending: Vec<String> = declared
                .iter()
                .filter(|label| !applied_snapshot.contains(*label))
                .cloned()
                .collect();
            let declared_set: BTreeSet<&String> = declared.iter().collect();
            let orphaned: Vec<String> = applied
                .iter()
                .filter(|label| !declared_set.contains(label))
                .cloned()
                .collect();
            let (alive, stopped, otti_available) = get_live_labels(state, &targets);
            let mut body = Map::new();
            body.insert(
                keys::SERVE_DECLARED_KEY.to_string(),
                build_string_array(&declared),
            );
            body.insert(
                keys::SERVE_APPLIED_KEY.to_string(),
                build_string_array(&applied),
            );
            body.insert(
                keys::SERVE_PENDING_KEY.to_string(),
                build_string_array(&pending),
            );
            body.insert(
                keys::SERVE_ORPHANED_KEY.to_string(),
                build_string_array(&orphaned),
            );
            body.insert(
                keys::SERVE_ALIVE_KEY.to_string(),
                build_string_array(&alive),
            );
            body.insert(
                keys::SERVE_STOPPED_KEY.to_string(),
                build_string_array(&stopped),
            );
            build_otti_availability_response(body, otti_available)
        }
        Err(response) => response,
    }
}

/// Builds the reference-versus-reference diff response.
pub(super) fn build_diff_response(state: &ServeState, request: &ServeHttpRequest) -> HttpResponse {
    let from_reference = match get_required_diff_reference(request, keys::SERVE_FROM_KEY) {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    let to_reference = match get_required_diff_reference(request, keys::SERVE_TO_KEY) {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    match build_diff_body(state, &from_reference, &to_reference) {
        Ok(body) => build_json_response(keys::HTTP_OK_STATUS, body),
        Err(message) => build_error_response(keys::HTTP_ERROR_STATUS_MINIMUM, &message),
    }
}

/// Returns one required diff reference parameter, percent-decoded.
fn get_required_diff_reference(
    request: &ServeHttpRequest,
    key: &str,
) -> Result<String, HttpResponse> {
    match request.query.get(key) {
        Some(value) if !value.is_empty() => Ok(percent_decode_query_value(value)),
        _ => Err(build_error_response(
            keys::HTTP_ERROR_STATUS_MINIMUM,
            keys::SERVE_DIFF_PARAMETERS_MESSAGE,
        )),
    }
}

/// Builds the diff document comparing the renders of two references.
fn build_diff_body(
    state: &ServeState,
    from_reference: &str,
    to_reference: &str,
) -> Result<Value, String> {
    let git_sync = state
        .git_sync
        .lock()
        .expect(keys::SERVE_GIT_SYNC_LOCK_MESSAGE);
    git_sync.ensure_repository().map_err(|error| error.0)?;
    let from_sha = git_sync
        .resolve_reference(from_reference)
        .map_err(|error| error.0)?;
    let to_sha = git_sync
        .resolve_reference(to_reference)
        .map_err(|error| error.0)?;
    let keep = get_checkout_keep_list(state, &[from_sha.clone(), to_sha.clone()]);
    let checkouts = get_checkouts_directory(state);
    git_sync
        .prune_checkouts(&checkouts, &keep)
        .map_err(|error| error.0)?;
    let from_outputs = render_reference(&git_sync, &checkouts, &from_sha)?;
    let to_outputs = render_reference(&git_sync, &checkouts, &to_sha)?;
    let mut paths = BTreeSet::new();
    paths.extend(from_outputs.keys().cloned());
    paths.extend(to_outputs.keys().cloned());
    let mut changed_files = Vec::new();
    let mut diff_text = String::new();
    for path in &paths {
        let old_output = from_outputs.get(path);
        let new_output = to_outputs.get(path);
        match old_output == new_output {
            true => {}
            false => {
                changed_files.push(path.clone());
                diff_text.push_str(&unified_file_diff(
                    path,
                    old_output.map(|text| text.as_bytes()),
                    new_output.map(|text| text.as_bytes()),
                ));
            }
        }
    }
    let mut body = Map::new();
    body.insert(keys::SERVE_FROM_KEY.to_string(), Value::String(from_sha));
    body.insert(keys::SERVE_TO_KEY.to_string(), Value::String(to_sha));
    body.insert(
        keys::SERVE_CHANGED_FILES_KEY.to_string(),
        build_string_array(&changed_files),
    );
    body.insert(keys::SERVE_DIFF_KEY.to_string(), Value::String(diff_text));
    Ok(Value::Object(body))
}

/// Renders the outputs of one resolved commit from its checkout.
fn render_reference(
    git_sync: &GitSync,
    checkouts_directory: &Path,
    sha: &str,
) -> Result<RenderedOutputs, String> {
    let (checkout, config) =
        prepare_checkout_config(git_sync, checkouts_directory, sha).map_err(|error| error.0)?;
    render_all(&config, &checkout).map_err(|error| error.to_string())
}

/// Returns the config directory inside one checkout.
pub(super) fn get_checkout_config_directory(checkout: &Path) -> Result<PathBuf, String> {
    let nested = checkout.join(keys::SERVE_CONFIG_DIRECTORY_NAME);
    match nested.join(keys::INSTANCE_FILE).is_file() {
        true => Ok(nested),
        false => match checkout.join(keys::INSTANCE_FILE).is_file() {
            true => Ok(checkout.to_path_buf()),
            false => Err(build_templated_text(
                keys::SERVE_DIFF_NO_INSTANCE_MESSAGE,
                &[(keys::PATH_PLACEHOLDER, &checkout.display().to_string())],
            )),
        },
    }
}

/// Returns the selection covering every declared target.
pub(super) fn build_declared_selection() -> TargetSelection {
    TargetSelection {
        all_workloads: true,
        include_manual: true,
        ingress: Some(keys::INGRESS_GROUP_ALL.to_string()),
        ..TargetSelection::default()
    }
}
