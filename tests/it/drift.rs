//! Tiered drift algebra and the conditional Otti graph watch.

use crate::common;
use crate::common::constant as test_keys;
use otti_infra::constant as keys;
use otti_infra::drift::{
    DriftReport, DriftWatch, build_drift_report, check_graph_watch, fetch_graph_nodes,
};
use otti_infra::error::DriftError;
use otti_infra::otti_client::{HttpRequest, HttpResponse};
use serde_json::json;
use std::collections::BTreeSet;

/// Builds a label set from label words.
fn build_label_set(words: &[&str]) -> BTreeSet<String> {
    words.iter().map(|word| (*word).to_string()).collect()
}

/// Builds a label vector from label words.
fn build_label_vec(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_string()).collect()
}

/// Builds the declared labels of the drift algebra cases, in order.
fn build_declared_labels() -> Vec<String> {
    build_label_vec(&[
        test_keys::DRIFT_TEST_LABEL_ALPHA,
        test_keys::DRIFT_TEST_LABEL_BETA,
        test_keys::DRIFT_TEST_LABEL_GAMMA,
    ])
}

/// Asserts one drift report against its expected label lists.
fn assert_drift_report(
    alive: &[&str],
    stopped: &[&str],
    missing: &[&str],
    stopped_expected: &[&str],
    orphaned: &[&str],
) {
    let report = build_drift_report(
        &build_declared_labels(),
        &build_label_set(alive),
        &build_label_set(stopped),
    );
    assert_eq!(
        report,
        DriftReport {
            missing: build_label_vec(missing),
            stopped: build_label_vec(stopped_expected),
            orphaned: build_label_vec(orphaned),
        }
    );
}

/// Builds one graph document body carrying the given revision.
fn build_graph_body(revision: &str) -> Vec<u8> {
    json!({
        test_keys::GRAPH_REVISION_KEY: revision,
        test_keys::GRAPH_NODES_KEY: [],
    })
    .to_string()
    .into_bytes()
}

/// Runs one graph watch over scripted outcomes.
fn run_watch(
    outcomes: Vec<Result<HttpResponse, String>>,
    etag: Option<&str>,
) -> (Result<DriftWatch, DriftError>, Vec<HttpRequest>) {
    let (requester, requests) = common::build_fake_http_requester(outcomes);
    let result = check_graph_watch(
        &requester,
        test_keys::DRIFT_TEST_SERVER_URL,
        test_keys::SCRIPTED_OTTI_TOKEN,
        etag,
    );
    (result, common::read_recorded_http_requests(&requests))
}

/// Runs one graph watch returning one scripted response.
fn run_watch_status(
    status: u16,
    body: Vec<u8>,
    response_etag: Option<&str>,
    watched_etag: Option<&str>,
) -> (DriftWatch, Vec<HttpRequest>) {
    let mut response = common::build_http_response(status, body).expect("response builds");
    if let Some(etag) = response_etag {
        response
            .headers
            .push((keys::HTTP_ETAG_HEADER_NAME.to_string(), etag.to_string()));
    }
    let (result, recorded) = run_watch(vec![Ok(response)], watched_etag);
    (expect_watch(result), recorded)
}

/// Expects one graph watch to succeed.
fn expect_watch(result: Result<DriftWatch, DriftError>) -> DriftWatch {
    result.expect("watch succeeds")
}

/// Asserts one graph watch outcome.
fn assert_watch(watch: &DriftWatch, changed: bool, etag: Option<&str>, revision: Option<&str>) {
    assert_eq!(watch.changed, changed);
    assert_eq!(watch.etag.as_deref(), etag);
    assert_eq!(watch.revision.as_deref(), revision);
}

/// Asserts one recorded request carried one conditional etag header.
fn assert_if_none_match(recorded: &[HttpRequest], etag: &str) {
    assert_eq!(
        recorded[0].headers,
        vec![(
            keys::HTTP_IF_NONE_MATCH_HEADER.to_string(),
            etag.to_string()
        )]
    );
}

/// Builds the token-bearing transport failure of the redaction cases.
fn build_token_transport_error() -> String {
    format!(
        "{}{}",
        test_keys::WORKFLOW_TEST_TOKEN_ERROR_PREFIX,
        test_keys::SCRIPTED_OTTI_TOKEN
    )
}

#[test]
fn drift_report_orders_missing_stopped_and_orphaned() {
    assert_drift_report(
        &[test_keys::DRIFT_TEST_LABEL_ALPHA],
        &[
            test_keys::DRIFT_TEST_LABEL_BETA,
            test_keys::SERVE_TEST_ORPHAN_LABEL,
        ],
        &[test_keys::DRIFT_TEST_LABEL_GAMMA],
        &[test_keys::DRIFT_TEST_LABEL_BETA],
        &[test_keys::SERVE_TEST_ORPHAN_LABEL],
    );
}

#[test]
fn drift_report_alive_beats_stopped() {
    assert_drift_report(
        &[
            test_keys::DRIFT_TEST_LABEL_ALPHA,
            test_keys::DRIFT_TEST_LABEL_BETA,
        ],
        &[
            test_keys::DRIFT_TEST_LABEL_BETA,
            test_keys::SERVE_TEST_ORPHAN_LABEL,
        ],
        &[test_keys::DRIFT_TEST_LABEL_GAMMA],
        &[],
        &[test_keys::SERVE_TEST_ORPHAN_LABEL],
    );
}

#[test]
fn watch_304_keeps_the_watched_etag() {
    let watched = Some(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let (watch, recorded) =
        run_watch_status(keys::HTTP_NOT_MODIFIED_STATUS, Vec::new(), None, watched);
    assert_watch(&watch, false, watched, None);
    assert_if_none_match(&recorded, test_keys::DRIFT_TEST_WATCHED_ETAG);
}

#[test]
fn watch_200_reports_change_and_current_etag() {
    let watched = Some(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let current = Some(test_keys::DRIFT_TEST_CURRENT_ETAG);
    let body = build_graph_body(test_keys::DRIFT_TEST_CURRENT_ETAG);
    let (watch, _recorded) = run_watch_status(keys::HTTP_OK_STATUS, body, current, watched);
    assert_watch(&watch, true, current, current);
}

#[test]
fn watch_200_with_the_watched_etag_is_unchanged() {
    let watched = Some(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let body = build_graph_body(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let (watch, _recorded) = run_watch_status(keys::HTTP_OK_STATUS, body, watched, watched);
    assert_watch(&watch, false, watched, watched);
}

#[test]
fn watch_without_a_watched_etag_reports_change() {
    let watched = Some(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let body = build_graph_body(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let (watch, _recorded) = run_watch_status(keys::HTTP_OK_STATUS, body, None, None);
    assert_watch(&watch, true, watched, watched);
}

#[test]
fn watch_empty_etag_header_falls_back_to_the_revision() {
    let watched = Some(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let current = Some(test_keys::DRIFT_TEST_CURRENT_ETAG);
    let body = build_graph_body(test_keys::DRIFT_TEST_CURRENT_ETAG);
    let (watch, _recorded) = run_watch_status(keys::HTTP_OK_STATUS, body, Some(""), watched);
    assert_watch(&watch, true, current, current);
}

#[test]
fn watch_etag_header_wins_over_the_document_revision() {
    let watched = Some(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let current = Some(test_keys::DRIFT_TEST_CURRENT_ETAG);
    let body = build_graph_body(test_keys::DRIFT_TEST_WATCHED_ETAG);
    let (watch, _recorded) = run_watch_status(keys::HTTP_OK_STATUS, body, current, watched);
    assert_watch(&watch, true, current, watched);
}

#[test]
fn watch_error_status_fails_naming_the_status() {
    let outcome = common::build_http_response(keys::SERVE_HTTP_INTERNAL_ERROR, Vec::new());
    let (result, _recorded) = run_watch(vec![outcome], Some(test_keys::DRIFT_TEST_WATCHED_ETAG));
    let error = result.expect_err("error status fails the watch");
    assert!(
        error
            .0
            .contains(&keys::SERVE_HTTP_INTERNAL_ERROR.to_string()),
        "status reported: {}",
        error.0
    );
}

#[test]
fn watch_and_fetch_redact_the_token_from_transport_errors() {
    let (watch_requester, _watch_requests) =
        common::build_fake_http_requester(vec![Err(build_token_transport_error())]);
    let watch_error = check_graph_watch(
        &watch_requester,
        test_keys::DRIFT_TEST_SERVER_URL,
        test_keys::SCRIPTED_OTTI_TOKEN,
        None,
    )
    .expect_err("transport error fails the watch");
    assert!(
        !watch_error.0.contains(test_keys::SCRIPTED_OTTI_TOKEN),
        "token redacted from watch error: {}",
        watch_error.0
    );
    assert!(
        watch_error.0.contains(keys::REDACTED_TEXT),
        "redaction reported: {}",
        watch_error.0
    );

    let (fetch_requester, _fetch_requests) =
        common::build_fake_http_requester(vec![Err(build_token_transport_error())]);
    let fetch_error = fetch_graph_nodes(
        &fetch_requester,
        test_keys::DRIFT_TEST_SERVER_URL,
        test_keys::SCRIPTED_OTTI_TOKEN,
    )
    .expect_err("transport error fails the fetch");
    assert!(
        !fetch_error.0.contains(test_keys::SCRIPTED_OTTI_TOKEN),
        "token redacted from fetch error: {}",
        fetch_error.0
    );
    assert!(
        fetch_error.0.contains(keys::REDACTED_TEXT),
        "redaction reported: {}",
        fetch_error.0
    );
}
