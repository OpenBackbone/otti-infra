//! Change intent, changed paths and Otti change lifecycle helpers.

use super::{
    ApplyArguments, OttiClientFactory, read_otti_token, resolve_actor, resolve_otti_server_url,
};
use crate::config::Config;
use crate::constant as keys;
use crate::env_file::split_env_lines;
use crate::error::ApplyError;
use crate::otti_client::OttiClient;
use crate::text::build_templated_text;
use crate::topology::{Target, normalize_changed_path};
use std::collections::BTreeSet;
use std::path::Path;

/// Builds one concise Otti change intent summarizing the targets.
pub fn build_change_intent(targets: &[Target], revision: Option<&str>) -> String {
    let workloads = get_sorted_target_names(targets, keys::TARGET_KIND_WORKLOAD);
    let ingress = get_sorted_target_names(targets, keys::TARGET_KIND_INGRESS);
    let mut intent = keys::CHANGE_INTENT_PREFIX.to_string();
    append_intent_part(&mut intent, keys::WORKLOADS_INTENT_PREFIX, &workloads);
    append_intent_part(&mut intent, keys::INGRESS_INTENT_PREFIX, &ingress);
    append_intent_revision(&mut intent, revision);
    intent
}

/// Appends the optional revision suffix to a change intent.
fn append_intent_revision(intent: &mut String, revision: Option<&str>) {
    let Some(revision_text) = revision.filter(|text| !text.is_empty()) else {
        return;
    };
    intent.push_str(&build_templated_text(
        keys::INTENT_REVISION_TEMPLATE,
        &[(keys::REVISION_PLACEHOLDER, revision_text)],
    ));
}

/// Returns the sorted names of targets of one kind.
pub(crate) fn get_sorted_target_names(targets: &[Target], kind: &str) -> Vec<String> {
    let mut names: Vec<String> = targets
        .iter()
        .filter(|target| target.kind == kind)
        .map(|target| target.name.clone())
        .collect();
    names.sort();
    names
}

/// Appends one `prefix=name,...` part to a change intent.
pub(crate) fn append_intent_part(intent: &mut String, prefix: &str, names: &[String]) {
    if names.is_empty() {
        return;
    }
    intent.push_str(keys::DIFF_LINE_PREFIX_SPACE);
    intent.push_str(prefix);
    intent.push_str(&names.join(keys::VIA_SEPARATOR));
}

/// Returns all changed paths from flags and optional stdin text.
pub fn collect_changed_paths(
    arguments: &ApplyArguments,
    stdin_text: Option<&str>,
    repository_root: Option<&Path>,
) -> Vec<String> {
    let mut changed: Vec<String> = arguments
        .changed_files
        .iter()
        .map(|path| normalize_changed_path(path, repository_root))
        .filter(|path| !path.is_empty())
        .collect();
    if arguments.changed_files_from_stdin
        && let Some(text) = stdin_text
    {
        for line in split_env_lines(text) {
            let path = normalize_changed_path(&line, repository_root);
            if !path.is_empty() {
                changed.push(path);
            }
        }
    }
    changed
}

/// Returns the short human-readable label of one target.
pub(crate) fn get_target_label(target: &Target) -> String {
    build_templated_text(
        keys::TARGET_LABEL_TEMPLATE,
        &[
            (keys::KIND_PLACEHOLDER, &target.kind),
            (keys::NAME_PLACEHOLDER, &target.name),
        ],
    )
}

/// Opens one Otti change for a run, unless Otti was skipped.
///
/// Returns the client and change id, both `None` when skipped.
pub(crate) fn open_otti_change(
    arguments: &ApplyArguments,
    config: &Config,
    targets: &[Target],
    intent: &str,
    otti_client_factory: Option<&mut OttiClientFactory<'_>>,
) -> Result<(Option<OttiClient>, Option<String>), ApplyError> {
    if arguments.no_otti {
        return Ok((None, None));
    }
    let token = match read_otti_token(arguments)? {
        Some(token) => token,
        None => {
            return Err(ApplyError::new(keys::APPLY_OTTI_TOKEN_REQUIRED_MESSAGE));
        }
    };
    let server_url = resolve_otti_server_url(arguments, config)?;
    let created_client = match otti_client_factory {
        Some(factory) => factory(&server_url, &token),
        None => OttiClient::new(&server_url, &token),
    }
    .map_err(ApplyError::from)?;
    let actor = resolve_actor(arguments);
    let touches: Vec<String> = targets
        .iter()
        .map(|target| target.host_id.clone())
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect();
    let change_id = created_client.open_change(intent, &actor, &touches)?;
    println!(
        "{}",
        build_templated_text(
            keys::OTTI_OPENED_CHANGE_MESSAGE,
            &[(keys::CHANGE_PLACEHOLDER, change_id.as_str())],
        )
    );
    Ok((Some(created_client), Some(change_id)))
}

/// Closes the open change after a successful apply, when one is open.
pub(crate) fn close_change_after_apply(
    client: &Option<OttiClient>,
    change_id: &Option<String>,
    closed: &mut bool,
) -> Result<(), ApplyError> {
    if let (Some(client), Some(identifier)) = (client, change_id) {
        client.close_change(identifier)?;
        *closed = true;
        println!(
            "{}",
            build_templated_text(
                keys::OTTI_CLOSED_CHANGE_MESSAGE,
                &[(keys::CHANGE_PLACEHOLDER, identifier)],
            )
        );
    }
    Ok(())
}

/// Reports an open Otti change left behind by a failed apply.
pub(crate) fn report_open_change_after_failure(
    arguments: &ApplyArguments,
    client: &Option<OttiClient>,
    change_id: &Option<String>,
    closed: bool,
) {
    if closed {
        return;
    }
    let identifier = match change_id {
        Some(identifier) => identifier,
        None => {
            return;
        }
    };
    let client = match client {
        Some(client) => client,
        None => {
            return;
        }
    };
    if arguments.close_on_error {
        match client.close_change(identifier) {
            Ok(_) => {
                eprintln!(
                    "{}",
                    build_templated_text(
                        keys::OTTI_CLOSED_AFTER_FAILURE_MESSAGE,
                        &[(keys::CHANGE_PLACEHOLDER, identifier)],
                    )
                );
            }
            Err(error) => {
                eprintln!(
                    "{}",
                    build_templated_text(
                        keys::OTTI_LEFT_OPEN_CLOSE_FAILED_MESSAGE,
                        &[
                            (keys::CHANGE_PLACEHOLDER, identifier),
                            (keys::ERROR_PLACEHOLDER, &error.message),
                        ],
                    )
                );
            }
        }
    } else {
        eprintln!(
            "{}",
            build_templated_text(
                keys::OTTI_LEFT_OPEN_MESSAGE,
                &[(keys::CHANGE_PLACEHOLDER, identifier)],
            )
        );
    }
}

/// Closes an open change after success or reports it after a failure.
pub(crate) fn finish_otti_change(
    arguments: &ApplyArguments,
    client: &Option<OttiClient>,
    change_id: &Option<String>,
    outcome: Result<(), ApplyError>,
) -> Result<(), ApplyError> {
    let mut closed = false;
    let outcome = match outcome {
        Ok(()) => close_change_after_apply(client, change_id, &mut closed),
        Err(error) => Err(error),
    };
    if let Err(error) = outcome {
        report_open_change_after_failure(arguments, client, change_id, closed);
        return Err(error);
    }
    Ok(())
}
