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

/// Builds a dispatcher over a fake requester with scripted outcomes.
fn build_dispatcher(
    repository: &str,
    outcomes: Vec<Result<HttpResponse, String>>,
) -> (HttpWorkflowDispatcher, Arc<Mutex<Vec<HttpRequest>>>) {
    let (requester, requests) = crate::common::build_send_fake_http_requester(outcomes);
    let dispatcher = HttpWorkflowDispatcher::new(
        test_keys::WORKFLOW_TEST_BASE_URL.to_string(),
        repository.to_string(),
        test_keys::SCRIPTED_OTTI_TOKEN.to_string(),
        Box::new(requester),
    );
    (dispatcher, requests)
}

/// Reads the requests recorded by one fake requester.
fn read_recorded_requests(requests: &Arc<Mutex<Vec<HttpRequest>>>) -> Vec<HttpRequest> {
    requests.lock().expect("requests lock").clone()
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
    vec![
        ok_outcome(build_runs_body(&[test_keys::WORKFLOW_TEST_EXISTING_RUN_ID])),
        no_content_outcome(),
        after,
    ]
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

/// Builds the dispatch inputs of the dispatcher tests.
fn build_inputs() -> WorkflowInputs {
    WorkflowInputs {
        selection: TargetSelection {
            projects: vec![test_keys::DEMO_PROJECT.to_string()],
            hosts: vec!["worker-01".to_string()],
            ingress: Some(keys::INGRESS_GROUP_ALL.to_string()),
            ..TargetSelection::default()
        },
        dry_run: false,
        actor: test_keys::OP_LOG_TEST_ACTOR.to_string(),
        base_reference: test_keys::OP_LOG_TEST_REFERENCE.to_string(),
        data_disposition: Some(DataDisposition::Retain),
        plan_id: test_keys::OP_LOG_TEST_PLAN_ID.to_string(),
    }
}

/// Builds one runs list response body carrying the given run ids.
fn build_runs_body(run_ids: &[u64]) -> Vec<u8> {
    let runs: Vec<Value> = run_ids
        .iter()
        .map(|run_id| json!({ keys::ID_KEY: run_id }))
        .collect();
    json!({ keys::WORKFLOW_RUNS_KEY: runs })
        .to_string()
        .into_bytes()
}

/// Builds one run document response body.
fn build_run_body(status: &str, conclusion: &str) -> Vec<u8> {
    json!({
        keys::ID_KEY: test_keys::WORKFLOW_TEST_NEW_RUN_ID,
        keys::SERVE_STATUS_KEY: status,
        keys::WORKFLOW_RUN_CONCLUSION_KEY: conclusion,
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

    let recorded = read_recorded_requests(&requests);
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].method, keys::HTTP_METHOD_GET);
    assert!(recorded[0].url.ends_with(keys::WORKFLOW_API_RUNS_SUFFIX));
    assert_eq!(recorded[1].method, keys::HTTP_METHOD_POST);
    assert!(
        recorded[1]
            .url
            .ends_with(keys::WORKFLOW_API_DISPATCHES_SUFFIX)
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
    assert_eq!(recorded[2].method, keys::HTTP_METHOD_GET);
    assert!(recorded[2].url.ends_with(keys::WORKFLOW_API_RUNS_SUFFIX));
}

#[test]
fn dispatch_without_a_new_run_fails() {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        dispatch_outcomes(ok_outcome(build_runs_body(&[
            test_keys::WORKFLOW_TEST_EXISTING_RUN_ID,
        ]))),
    );

    let error = dispatch_error(&dispatcher, "dispatch without run fails");
    assert!(
        error.0.contains("created no run"),
        "missing run reported: {}",
        error.0
    );
}

#[test]
fn dispatch_http_error_fails() {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        vec![
            ok_outcome(build_runs_body(&[])),
            crate::common::build_http_response(
                test_keys::WORKFLOW_TEST_HTTP_ERROR_STATUS,
                Vec::new(),
            ),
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
            WorkflowRunStatus::Succeeded,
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
        let (dispatcher, requests) = build_dispatcher(
            test_keys::WORKFLOW_TEST_REPOSITORY,
            vec![ok_outcome(build_run_body(status, conclusion))],
        );
        let run = build_new_run();
        assert_eq!(
            dispatcher.get_run_status(&run).expect("status reads"),
            expected
        );
        let recorded = read_recorded_requests(&requests);
        assert_eq!(recorded.len(), 1);
        assert!(
            recorded[0]
                .url
                .ends_with(&test_keys::WORKFLOW_TEST_NEW_RUN_ID.to_string())
        );
    }
}

#[test]
fn run_status_with_unknown_word_fails() {
    let (dispatcher, _requests) = build_dispatcher(
        test_keys::WORKFLOW_TEST_REPOSITORY,
        vec![ok_outcome(build_run_body(
            test_keys::WORKFLOW_TEST_UNKNOWN_STATUS,
            "",
        ))],
    );
    let run = build_new_run();

    let error = dispatcher
        .get_run_status(&run)
        .expect_err("unknown run status fails");
    assert!(
        error.0.contains(test_keys::WORKFLOW_TEST_UNKNOWN_STATUS),
        "unknown status reported: {}",
        error.0
    );
}
