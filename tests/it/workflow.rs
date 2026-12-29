//! The Gitea workflow dispatcher over a scripted HTTP requester.

use crate::common::constant as test_keys;
use otti_infra::constant as keys;
use otti_infra::error::WorkflowError;
use otti_infra::otti_client::{HttpRequest, HttpResponse};
use otti_infra::teardown::DataDisposition;
use otti_infra::topology::TargetSelection;
use otti_infra::workflow::{
    HttpWorkflowDispatcher, WorkflowDispatcher, WorkflowInputs, WorkflowRun, WorkflowRunStatus,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Builds the exact workflow endpoint url for one repository and suffix.
fn build_expected_url(repository: &str, workflow: &str, suffix: &str) -> String {
    format!(
        "{}{}{}{}{}{}",
        test_keys::WORKFLOW_TEST_BASE_URL,
        keys::WORKFLOW_API_REPOSITORIES_PREFIX,
        repository,
        keys::WORKFLOW_API_WORKFLOWS_PATH,
        workflow,
        suffix
    )
}

/// Builds the exact run endpoint url of the dispatcher tests.
fn build_expected_run_url() -> String {
    format!(
        "{}{}{}{}{}",
        test_keys::WORKFLOW_TEST_BASE_URL,
        keys::WORKFLOW_API_REPOSITORIES_PREFIX,
        test_keys::WORKFLOW_TEST_REPOSITORY,
        keys::WORKFLOW_API_RUN_PREFIX,
        test_keys::WORKFLOW_TEST_NEW_RUN_ID
    )
}

/// Builds a dispatcher over a fake requester with scripted outcomes.
fn build_dispatcher(
    repository: &str,
    outcomes: Vec<Result<HttpResponse, String>>,
) -> (HttpWorkflowDispatcher, Arc<Mutex<Vec<HttpRequest>>>) {
    let (requester, requests) = crate::common::build_fake_http_requester(outcomes);
    let dispatcher = HttpWorkflowDispatcher::new(
        test_keys::WORKFLOW_TEST_BASE_URL.to_string(),
        repository.to_string(),
        test_keys::SCRIPTED_OTTI_TOKEN.to_string(),
        Box::new(requester),
    );
    (dispatcher, requests)
}

/// Builds one successful scripted outcome.
fn ok_outcome(body: Vec<u8>) -> Result<HttpResponse, String> {
    crate::common::build_http_response(keys::HTTP_OK_STATUS, body)
}

/// Builds one no-content scripted outcome.
fn no_content_outcome() -> Result<HttpResponse, String> {
    crate::common::build_http_response(keys::HTTP_NO_CONTENT_STATUS, Vec::new())
}

/// Builds the three scripted outcomes of one dispatch bracket.
fn dispatch_outcomes(after: Result<HttpResponse, String>) -> Vec<Result<HttpResponse, String>> {
    dispatch_outcomes_repeating(after, 1)
}

/// Builds one dispatch bracket listing the same runs after dispatch.
fn dispatch_outcomes_repeating(
    after: Result<HttpResponse, String>,
    after_attempts: u32,
) -> Vec<Result<HttpResponse, String>> {
    let mut outcomes = vec![
        ok_outcome(build_runs_body(&[test_keys::WORKFLOW_TEST_EXISTING_RUN_ID])),
        no_content_outcome(),
    ];
    for _attempt in 0..after_attempts {
        outcomes.push(after.clone());
    }
    outcomes
}

/// Dispatches the default workflow with the default inputs.
fn dispatch_default(dispatcher: &HttpWorkflowDispatcher) -> Result<WorkflowRun, WorkflowError> {
    dispatcher.dispatch(
        test_keys::WORKFLOW_TEST_WORKFLOW_NAME,
        test_keys::OP_LOG_TEST_REFERENCE,
        &build_inputs(),
    )
}

/// Dispatches the default workflow and expects its failure.
fn dispatch_error(dispatcher: &HttpWorkflowDispatcher, message: &str) -> WorkflowError {
    dispatch_default(dispatcher).expect_err(message)
}

/// Builds the run created by the dispatcher tests.
fn build_new_run() -> WorkflowRun {
    WorkflowRun {
        id: test_keys::WORKFLOW_TEST_NEW_RUN_ID.to_string(),
    }
}

/// Reads the status of the new run against one scripted run document.
fn get_run_status_for(status: &str, conclusion: &str) -> Result<WorkflowRunStatus, WorkflowError> {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        vec![ok_outcome(build_run_body(status, conclusion))],
    );
    dispatcher.get_run_status(&build_new_run())
}

/// Builds a dispatcher whose first outcome is a malformed body.
fn build_malformed_dispatcher() -> HttpWorkflowDispatcher {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        vec![ok_outcome(
            test_keys::WORKFLOW_TEST_MALFORMED_BODY.as_bytes().to_vec(),
        )],
    );
    dispatcher
}

/// Builds the dispatch inputs of the dispatcher tests.
fn build_inputs() -> WorkflowInputs {
    WorkflowInputs {
        selection: TargetSelection {
            projects: vec![test_keys::DEMO_PROJECT.to_string()],
            hosts: vec!["worker-01".to_string()],
            ingress: Some(keys::INGRESS_GROUP_ALL.to_string()),
            all_workloads: true,
            exclude_projects: vec![test_keys::WORKFLOW_TEST_EXCLUDED_PROJECT.to_string()],
            scope: Some(keys::SCOPE_WORKLOADS.to_string()),
            include_manual: true,
            ..TargetSelection::default()
        },
        dry_run: false,
        actor: test_keys::OP_LOG_TEST_ACTOR.to_string(),
        base_reference: test_keys::OP_LOG_TEST_REFERENCE.to_string(),
        data_disposition: Some(DataDisposition::Retain),
        plan_id: test_keys::OP_LOG_TEST_PLAN_ID.to_string(),
        removals: vec![test_keys::WORKFLOW_TEST_REMOVAL_PROJECT.to_string()],
    }
}

/// Builds one runs list response body carrying the given run ids.
fn build_runs_body(run_ids: &[u64]) -> Vec<u8> {
    let runs: Vec<Value> = run_ids
        .iter()
        .map(|run_id| json!({ keys::ID_KEY: run_id }))
        .collect();
    json!({ test_keys::WORKFLOW_RUNS_KEY: runs })
        .to_string()
        .into_bytes()
}

/// Builds one run document response body.
fn build_run_body(status: &str, conclusion: &str) -> Vec<u8> {
    json!({
        keys::ID_KEY: test_keys::WORKFLOW_TEST_NEW_RUN_ID,
        keys::SERVE_STATUS_KEY: status,
        test_keys::WORKFLOW_RUN_CONCLUSION_KEY: conclusion,
    })
    .to_string()
    .into_bytes()
}

#[test]
fn dispatch_brackets_runs_list_to_find_the_new_run() {
    let (dispatcher, requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        dispatch_outcomes(ok_outcome(build_runs_body(&[
            test_keys::WORKFLOW_TEST_NEW_RUN_ID,
            test_keys::WORKFLOW_TEST_EXISTING_RUN_ID,
        ]))),
    );

    let run = dispatch_default(&dispatcher).expect("dispatch succeeds");
    assert_eq!(
        run,
        WorkflowRun {
            id: test_keys::WORKFLOW_TEST_NEW_RUN_ID.to_string(),
        }
    );

    let recorded = crate::common::read_recorded_http_requests(&requests);
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].method, keys::HTTP_METHOD_GET);
    assert_eq!(
        recorded[0].url,
        build_expected_url(
            test_keys::WORKFLOW_TEST_REPOSITORY,
            test_keys::WORKFLOW_TEST_WORKFLOW_NAME,
            keys::WORKFLOW_API_RUNS_SUFFIX
        )
    );
    assert_eq!(recorded[1].method, keys::HTTP_METHOD_POST);
    assert_eq!(
        recorded[1].url,
        build_expected_url(
            test_keys::WORKFLOW_TEST_REPOSITORY,
            test_keys::WORKFLOW_TEST_WORKFLOW_NAME,
            keys::WORKFLOW_API_DISPATCHES_SUFFIX
        )
    );
    assert_eq!(recorded[1].token, test_keys::SCRIPTED_OTTI_TOKEN);
    let body: Value = serde_json::from_slice(&recorded[1].body).expect("dispatch body parses");
    assert_eq!(
        body.get(keys::WORKFLOW_DISPATCH_REF_KEY)
            .and_then(Value::as_str),
        Some(test_keys::OP_LOG_TEST_REFERENCE)
    );
    let inputs = body
        .get(keys::WORKFLOW_DISPATCH_INPUTS_KEY)
        .expect("dispatch inputs present");
    assert_eq!(
        inputs.get(keys::OP_LOG_PLAN_ID_KEY).and_then(Value::as_str),
        Some(test_keys::OP_LOG_TEST_PLAN_ID)
    );
    assert_eq!(
        inputs.get(keys::ACTOR_KEY).and_then(Value::as_str),
        Some(test_keys::OP_LOG_TEST_ACTOR)
    );
    assert_eq!(
        inputs
            .get(keys::WORKFLOW_INPUT_BASE_REFERENCE_KEY)
            .and_then(Value::as_str),
        Some(test_keys::OP_LOG_TEST_REFERENCE)
    );
    assert_eq!(
        inputs
            .get(keys::WORKFLOW_INPUT_DRY_RUN_KEY)
            .and_then(Value::as_str),
        Some(keys::JSON_FALSE_VALUE)
    );
    assert_eq!(
        inputs
            .get(keys::WORKFLOW_INPUT_DATA_DISPOSITION_KEY)
            .and_then(Value::as_str),
        Some(keys::RETAIN_VALUE)
    );
    assert_eq!(
        inputs
            .get(keys::WORKFLOW_INPUT_PROJECTS_KEY)
            .and_then(Value::as_str),
        Some(test_keys::DEMO_PROJECT)
    );
    assert_eq!(
        inputs.get(keys::HOSTS_KEY).and_then(Value::as_str),
        Some("worker-01")
    );
    assert_eq!(
        inputs
            .get(keys::SERVE_APPLY_EXCLUDE_PROJECTS_KEY)
            .and_then(Value::as_str),
        Some(test_keys::WORKFLOW_TEST_EXCLUDED_PROJECT)
    );
    assert_eq!(
        inputs.get(keys::SCOPE_FLAG).and_then(Value::as_str),
        Some(keys::SCOPE_WORKLOADS)
    );
    assert_eq!(
        inputs
            .get(keys::SERVE_APPLY_ALL_WORKLOADS_KEY)
            .and_then(Value::as_str),
        Some(keys::JSON_TRUE_VALUE)
    );
    assert_eq!(
        inputs
            .get(keys::SERVE_APPLY_INCLUDE_MANUAL_KEY)
            .and_then(Value::as_str),
        Some(keys::JSON_TRUE_VALUE)
    );
    assert_eq!(
        inputs
            .get(keys::WORKFLOW_INPUT_INGRESS_KEY)
            .and_then(Value::as_str),
        Some(keys::INGRESS_GROUP_ALL)
    );
    assert_eq!(
        inputs.get(keys::SERVE_REMOVALS_KEY).and_then(Value::as_str),
        Some(test_keys::WORKFLOW_TEST_REMOVAL_PROJECT)
    );
    assert_eq!(recorded[2].method, keys::HTTP_METHOD_GET);
    assert_eq!(
        recorded[2].url,
        build_expected_url(
            test_keys::WORKFLOW_TEST_REPOSITORY,
            test_keys::WORKFLOW_TEST_WORKFLOW_NAME,
            keys::WORKFLOW_API_RUNS_SUFFIX
        )
    );
}

#[test]
fn dispatch_without_a_new_run_fails() {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        dispatch_outcomes_repeating(
            ok_outcome(build_runs_body(&[test_keys::WORKFLOW_TEST_EXISTING_RUN_ID])),
            keys::WORKFLOW_RUN_DISCOVERY_ATTEMPTS,
        ),
    );

    let error = dispatch_error(&dispatcher, "dispatch without run fails");
    assert!(
        error.0.contains("created no run"),
        "missing run reported: {}",
        error.0
    );
}

#[test]
fn dispatch_discovers_a_run_listed_after_a_delay() {
    let (dispatcher, requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        vec![
            ok_outcome(build_runs_body(&[test_keys::WORKFLOW_TEST_EXISTING_RUN_ID])),
            no_content_outcome(),
            ok_outcome(build_runs_body(&[test_keys::WORKFLOW_TEST_EXISTING_RUN_ID])),
            ok_outcome(build_runs_body(&[
                test_keys::WORKFLOW_TEST_NEW_RUN_ID,
                test_keys::WORKFLOW_TEST_EXISTING_RUN_ID,
            ])),
        ],
    );

    let run = dispatch_default(&dispatcher).expect("delayed run discovered");
    assert_eq!(
        run,
        WorkflowRun {
            id: test_keys::WORKFLOW_TEST_NEW_RUN_ID.to_string(),
        }
    );
    assert_eq!(
        crate::common::read_recorded_http_requests(&requests).len(),
        test_keys::WORKFLOW_TEST_DISCOVERY_REQUEST_COUNT
    );
}

#[test]
fn dispatch_http_error_fails() {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        vec![
            ok_outcome(build_runs_body(&[])),
            crate::common::build_http_response(keys::SERVE_HTTP_INTERNAL_ERROR, Vec::new()),
        ],
    );

    let error = dispatch_error(&dispatcher, "dispatch HTTP error fails");
    assert!(
        error.0.contains(test_keys::WORKFLOW_TEST_HTTP_STATUS_TEXT),
        "HTTP status reported: {}",
        error.0
    );
}

#[test]
fn dispatch_list_transport_error_fails() {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        vec![Err(test_keys::WORKFLOW_TEST_TRANSPORT_ERROR.to_string())],
    );

    let error = dispatch_error(&dispatcher, "dispatch transport error fails");
    assert!(
        error.0.contains(test_keys::WORKFLOW_TEST_TRANSPORT_ERROR),
        "transport detail reported: {}",
        error.0
    );
}

#[test]
fn dispatch_with_invalid_repository_fails() {
    let (dispatcher, _requests) =
        build_dispatcher(test_keys::WORKFLOW_TEST_INVALID_REPOSITORY, Vec::new());

    let error = dispatch_error(&dispatcher, "dispatch with invalid repository fails");
    assert!(
        error
            .0
            .contains(test_keys::WORKFLOW_TEST_INVALID_REPOSITORY),
        "repository reported: {}",
        error.0
    );
}

#[test]
fn run_status_maps_gitea_words_to_run_states() {
    let cases: Vec<(&str, &str, WorkflowRunStatus)> = vec![
        (
            keys::WORKFLOW_RUN_STATUS_QUEUED,
            "",
            WorkflowRunStatus::Queued,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_PENDING,
            "",
            WorkflowRunStatus::Queued,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_REQUESTED,
            "",
            WorkflowRunStatus::Queued,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_WAITING,
            "",
            WorkflowRunStatus::Queued,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_IN_PROGRESS,
            "",
            WorkflowRunStatus::Running,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_COMPLETED,
            keys::WORKFLOW_RUN_CONCLUSION_SUCCESS,
            WorkflowRunStatus::Succeeded,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_COMPLETED,
            keys::WORKFLOW_RUN_CONCLUSION_SKIPPED,
            WorkflowRunStatus::Failed,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_COMPLETED,
            test_keys::WORKFLOW_TEST_TIMED_OUT_CONCLUSION,
            WorkflowRunStatus::Failed,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_COMPLETED,
            test_keys::WORKFLOW_TEST_UNKNOWN_CONCLUSION,
            WorkflowRunStatus::Failed,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_COMPLETED,
            keys::WORKFLOW_RUN_CONCLUSION_FAILURE,
            WorkflowRunStatus::Failed,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_COMPLETED,
            keys::WORKFLOW_RUN_CONCLUSION_CANCELLED,
            WorkflowRunStatus::Cancelled,
        ),
    ];
    for (status, conclusion, expected) in cases {
        assert_eq!(
            get_run_status_for(status, conclusion).expect("status reads"),
            expected
        );
    }
}

#[test]
fn run_status_with_unknown_word_fails() {
    let error = get_run_status_for(test_keys::WORKFLOW_TEST_UNKNOWN_STATUS, "")
        .expect_err("unknown run status fails");
    assert!(
        error.0.contains(test_keys::WORKFLOW_TEST_UNKNOWN_STATUS),
        "unknown status reported: {}",
        error.0
    );
}

#[test]
fn dispatch_with_two_new_runs_fails_ambiguously() {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        dispatch_outcomes(ok_outcome(build_runs_body(&[
            test_keys::WORKFLOW_TEST_NEW_RUN_ID,
            test_keys::WORKFLOW_TEST_SECOND_NEW_RUN_ID,
            test_keys::WORKFLOW_TEST_EXISTING_RUN_ID,
        ]))),
    );

    let error = dispatch_error(&dispatcher, "ambiguous dispatch fails");
    assert!(
        error.0.contains(test_keys::WORKFLOW_TEST_AMBIGUOUS_TEXT),
        "ambiguity reported: {}",
        error.0
    );
}

#[test]
fn dispatch_transport_errors_redact_the_token() {
    let token_error = format!(
        "{}{}",
        test_keys::WORKFLOW_TEST_TOKEN_ERROR_PREFIX,
        test_keys::SCRIPTED_OTTI_TOKEN
    );
    let outcome_sets: Vec<Vec<Result<HttpResponse, String>>> = vec![
        vec![Err(token_error.clone())],
        vec![ok_outcome(build_runs_body(&[])), Err(token_error.clone())],
    ];
    for outcomes in outcome_sets {
        let (dispatcher, _requests) =
            build_dispatcher(test_keys::WORKFLOW_TEST_REPOSITORY, outcomes);
        let error = dispatch_error(&dispatcher, "transport error fails dispatch");
        assert!(
            !error.0.contains(test_keys::SCRIPTED_OTTI_TOKEN),
            "token redacted from error: {}",
            error.0
        );
        assert!(
            error.0.contains(keys::REDACTED_TEXT),
            "redaction reported: {}",
            error.0
        );
    }
}

#[test]
fn dispatch_quotes_repository_and_workflow_segments() {
    let (dispatcher, requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_QUOTABLE_REPOSITORY,
        dispatch_outcomes(ok_outcome(build_runs_body(&[
            test_keys::WORKFLOW_TEST_NEW_RUN_ID,
        ]))),
    );

    dispatcher
        .dispatch(
            test_keys::WORKFLOW_TEST_QUOTABLE_WORKFLOW_NAME,
            test_keys::OP_LOG_TEST_REFERENCE,
            &build_inputs(),
        )
        .expect("quoted dispatch succeeds");

    let recorded = crate::common::read_recorded_http_requests(&requests);
    assert_eq!(
        recorded[0].url,
        build_expected_url(
            test_keys::WORKFLOW_TEST_QUOTED_REPOSITORY,
            test_keys::WORKFLOW_TEST_QUOTED_WORKFLOW_NAME,
            keys::WORKFLOW_API_RUNS_SUFFIX
        )
    );
    assert_eq!(
        recorded[1].url,
        build_expected_url(
            test_keys::WORKFLOW_TEST_QUOTED_REPOSITORY,
            test_keys::WORKFLOW_TEST_QUOTED_WORKFLOW_NAME,
            keys::WORKFLOW_API_DISPATCHES_SUFFIX
        )
    );
}

#[test]
fn malformed_bodies_fail() {
    let dispatcher = build_malformed_dispatcher();
    let error = dispatch_error(&dispatcher, "malformed runs body fails");
    assert!(
        error.0.contains("cannot parse workflow runs"),
        "parse failure reported: {}",
        error.0
    );

    let dispatcher = build_malformed_dispatcher();
    let error = dispatcher
        .get_run_status(&build_new_run())
        .expect_err("malformed run body fails");
    assert!(
        error.0.contains("cannot parse workflow run from"),
        "parse failure reported: {}",
        error.0
    );
}

#[test]
fn run_status_reads_the_run_endpoint() {
    let (dispatcher, requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        vec![ok_outcome(build_run_body(
            keys::WORKFLOW_RUN_STATUS_COMPLETED,
            keys::WORKFLOW_RUN_CONCLUSION_SUCCESS,
        ))],
    );

    dispatcher
        .get_run_status(&build_new_run())
        .expect("status reads");

    let recorded = crate::common::read_recorded_http_requests(&requests);
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].url, build_expected_run_url());
}

#[test]
fn run_status_with_unknown_conclusion_fails() {
    let cases: Vec<(&str, &str)> = vec![
        (
            keys::WORKFLOW_RUN_STATUS_QUEUED,
            test_keys::WORKFLOW_TEST_UNKNOWN_CONCLUSION,
        ),
        (
            keys::WORKFLOW_RUN_STATUS_IN_PROGRESS,
            keys::WORKFLOW_RUN_CONCLUSION_SUCCESS,
        ),
    ];
    for (status, conclusion) in cases {
        let error =
            get_run_status_for(status, conclusion).expect_err("unknown run conclusion fails");
        assert!(
            error.0.contains(conclusion),
            "unknown conclusion reported: {}",
            error.0
        );
    }
}
