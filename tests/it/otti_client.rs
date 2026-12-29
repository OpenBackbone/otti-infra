//! Integration tests for the Otti HTTP client.

use crate::common::constant as test_keys;

use otti_infra::http::{HttpRequest, HttpRequester, HttpResponse, UreqHttpRequester};
use otti_infra::otti_client::OttiClient;
use std::sync::{Arc, Mutex};

/// Builds a client over a fake requester.
fn build_client(
    outcomes: Vec<Result<HttpResponse, String>>,
) -> (OttiClient, Arc<Mutex<Vec<HttpRequest>>>) {
    let (requester, requests) = crate::common::build_fake_http_requester(outcomes);
    let client = OttiClient::with_requester(
        "https://otti.example/",
        test_keys::SCRIPTED_OTTI_TOKEN,
        30,
        Box::new(requester),
    )
    .expect("client builds");
    (client, requests)
}

/// Builds one success response from a fixture file.
fn ok_fixture(file_name: &str) -> Result<HttpResponse, String> {
    crate::common::build_http_response(
        otti_infra::constant::HTTP_OK_STATUS,
        crate::common::read_otti_client_case_bytes(file_name),
    )
}

/// Builds one error response from a fixture file.
fn error_fixture(status: u16, file_name: &str) -> Result<HttpResponse, String> {
    crate::common::build_http_response(
        status,
        crate::common::read_otti_client_case_bytes(file_name),
    )
}

/// Rejects an empty server URL and an empty token.
#[test]
fn rejects_empty_server_and_token() {
    let empty_server = OttiClient::with_requester(
        "",
        "token",
        30,
        Box::new(crate::common::build_fake_http_requester(Vec::new()).0),
    )
    .expect_err("empty server rejected");
    assert_eq!(empty_server.message, "Otti server URL is required");
    let empty_token = OttiClient::with_requester(
        "https://otti.example",
        "",
        30,
        Box::new(crate::common::build_fake_http_requester(Vec::new()).0),
    )
    .expect_err("empty token rejected");
    assert_eq!(empty_token.message, "Otti write token is required");
}

/// Opens a change and sends a compact JSON body.
#[test]
fn opens_change_with_python_json_body() {
    let (client, requests) = build_client(vec![ok_fixture("open_id.json")]);
    let id = client
        .open_change(
            "homelab apply (abc1234)",
            "homelab-apply",
            &["alpha".to_string()],
        )
        .expect("open succeeds");
    assert_eq!(id, "chg-1");
    let sent = crate::common::read_recorded_http_requests(&requests);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].url, "https://otti.example/v1/changes");
    assert_eq!(sent[0].token, test_keys::SCRIPTED_OTTI_TOKEN);
    assert_eq!(sent[0].timeout_seconds, 30);
    assert_eq!(
        String::from_utf8(sent[0].body.clone()).expect("body is text"),
        "{\"intent\":\"homelab apply (abc1234)\",\"actor\":\"homelab-apply\",\"touches\":[\"alpha\"]}"
    );
}

/// Preserves valid UTF-8 non-ASCII characters in JSON request bodies.
#[test]
fn escapes_non_ascii_like_python() {
    let (client, requests) = build_client(vec![ok_fixture("open_id.json")]);
    client
        .open_change("caf\u{e9} \u{1f600}", "actor", &[])
        .expect("open succeeds");
    let sent = crate::common::read_recorded_http_requests(&requests);
    let body = String::from_utf8(sent[0].body.clone()).expect("body is text");
    assert!(body.contains("caf\u{e9} \u{1f600}"), "utf-8 body: {body}");
}

/// Accepts the id nested under a change object.
#[test]
fn opens_nested_change_id() {
    let (client, _requests) = build_client(vec![ok_fixture("open_nested_id.json")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "nested-7");
}

/// Stringifies a container id as JSON.
#[test]
fn opens_container_id_as_python_str() {
    let (client, _requests) = build_client(vec![ok_fixture("open_container_id.json")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "[true,null]");
}

/// Asserts a 200 fixture body is rejected as invalid JSON by `serde_json`.
fn assert_invalid_json_fixture(file_name: &str) {
    let (client, _requests) = build_client(vec![ok_fixture(file_name)]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("invalid JSON rejected");
    assert!(
        error
            .message
            .starts_with("Otti response for POST /v1/changes is not valid JSON: "),
        "case {file_name}: {}",
        error.message
    );
}

/// Rejects a BOM-prefixed body as invalid JSON.
#[test]
fn rejects_bom_prefixed_body_like_python() {
    assert_invalid_json_fixture("bom_open.json");
}

/// Asserts a 200 fixture body is rejected as an unsupported numeric change id.
fn assert_unsupported_id_fixture(file_name: &str) {
    let (client, _requests) = build_client(vec![ok_fixture(file_name)]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("unsupported numeric id rejected");
    assert_eq!(
        error.message,
        otti_infra::constant::OTTI_OPEN_UNSUPPORTED_ID_MESSAGE,
        "case {file_name}"
    );
}

/// Rejects non-RFC-8259 numeric literals and lossy/out-of-range numeric ids.
#[test]
fn opens_python_numeric_ids() {
    for file_name in ["open_nan_id.json", "open_infinity_id.json"] {
        assert_invalid_json_fixture(file_name);
    }
    assert_unsupported_id_fixture("open_bigint_id.json");
}

/// Rejects a floating-point id instead of sending a rounded identifier.
#[test]
fn opens_tie_float_id_like_python() {
    assert_unsupported_id_fixture("open_tie_float_id.json");
}

/// Rejects a power-of-two float id instead of sending a rounded identifier.
#[test]
fn opens_power_of_two_id_like_python() {
    assert_unsupported_id_fixture("open_power_of_two_id.json");
}

/// Accepts an exact 64-bit integer change id without loss of precision.
#[test]
fn opens_exact_integer_id() {
    let (client, _requests) = build_client(vec![crate::common::build_http_response(
        otti_infra::constant::HTTP_OK_STATUS,
        br#"{"id": 9007199254740993}"#.to_vec(),
    )]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("exact integer id accepted");
    assert_eq!(id, "9007199254740993");
}

/// Rejects an oversized integer via `serde_json`.
#[test]
fn rejects_oversized_integer_like_python() {
    assert_invalid_json_fixture("huge_int_id.json");
}

/// Rejects non-object and id-less open responses.
#[test]
fn rejects_bad_open_responses() {
    let (client, _requests) = build_client(vec![ok_fixture("open_array.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("array response rejected");
    assert_eq!(
        error.message,
        "Otti open change response must be a JSON object"
    );

    let (client, _requests) = build_client(vec![ok_fixture("open_missing_id.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("missing id rejected");
    assert_eq!(
        error.message,
        "Otti open change response did not include a change id"
    );

    let (client, _requests) = build_client(vec![ok_fixture("open_blank_id.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("blank id rejected");
    assert_eq!(
        error.message,
        "Otti open change response did not include a change id"
    );
}

/// Closes a change with a percent-quoted id segment.
#[test]
fn closes_change_with_quoted_id() {
    let (client, requests) = build_client(vec![ok_fixture("close_ok.json")]);
    client.close_change("a/b c?d").expect("close succeeds");
    let sent = crate::common::read_recorded_http_requests(&requests);
    assert_eq!(sent[0].method, "POST");
    assert_eq!(
        sent[0].url,
        "https://otti.example/v1/changes/a%2Fb%20c%3Fd/close"
    );
    assert_eq!(String::from_utf8(sent[0].body.clone()).expect("body"), "{}");
}

/// Treats an empty response body as an empty object.
#[test]
fn accepts_empty_body() {
    let (client, _requests) =
        build_client(vec![crate::common::build_http_response(204, Vec::new())]);
    let value = client.close_change("chg-1").expect("empty body closes");
    assert_eq!(value.to_string(), "{}");
}

/// Asserts a 409 response produces a conflict error with the expected message.
fn assert_conflict_message(fixture: &str, expected: &str) {
    let (client, _requests) = build_client(vec![error_fixture(409, fixture)]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("conflict reported");
    assert!(error.conflict);
    assert_eq!(error.message, expected);
}

/// Reports conflicts with joined, token-redacted detail.
#[test]
fn reports_conflict_with_detail() {
    assert_conflict_message(
        "conflict.json",
        "Otti change conflict (409 change_conflict) on POST /v1/changes: stale: [REDACTED] leaked: conflicts=[{\"id\":\"x\"}]",
    );
}

/// Formats floats in conflict dumps with `serde_json`.
#[test]
fn reports_float_conflict_like_python() {
    assert_conflict_message(
        "float_conflict.json",
        "Otti change conflict (409 change_conflict) on POST /v1/changes: bad: conflicts=[1e+16,1.0]",
    );
}

/// Rejects non-RFC-8259 NaN conflicts as non-JSON error bodies.
#[test]
fn reports_nan_conflict_like_python() {
    assert_conflict_message(
        "nan_conflict.json",
        "Otti change conflict (409 change_conflict) on POST /v1/changes: HTTP 409 non-JSON response",
    );
}

/// Redacts the token from generic HTTP error details.
#[test]
fn redacts_token_from_http_errors() {
    let (client, _requests) = build_client(vec![error_fixture(500, "http_error_token.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("http error reported");
    assert!(!error.conflict);
    assert_eq!(
        error.message,
        "Otti request POST /v1/changes failed with HTTP 500: token [REDACTED] bad"
    );
}

/// Describes non-JSON and empty error bodies.
#[test]
fn describes_non_json_error_bodies() {
    let (client, _requests) = build_client(vec![error_fixture(500, "error_boom.txt")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("http error reported");
    assert_eq!(
        error.message,
        "Otti request POST /v1/changes failed with HTTP 500: HTTP 500 non-JSON response"
    );

    let (client, _requests) =
        build_client(vec![crate::common::build_http_response(500, Vec::new())]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("http error reported");
    assert_eq!(
        error.message,
        "Otti request POST /v1/changes failed with HTTP 500: empty response body"
    );
}

/// Reports unreachable servers with the server address.
#[test]
fn reports_unreachable() {
    let (client, _requests) = build_client(vec![Err("connection refused".to_string())]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("unreachable reported");
    assert_eq!(
        error.message,
        "cannot reach Otti at https://otti.example: connection refused"
    );
}

/// Redacts the token from transport error text.
#[test]
fn redacts_token_from_transport_errors() {
    let (client, _requests) =
        build_client(vec![
            Err("dial failed with secret-token inside".to_string()),
        ]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("unreachable reported");
    assert_eq!(
        error.message,
        "cannot reach Otti at https://otti.example: dial failed with [REDACTED] inside"
    );
}

/// Reports invalid JSON via `serde_json`.
#[test]
fn reports_invalid_json_like_python() {
    for file_name in [
        "invalid_not_json.txt",
        "invalid_object_open.txt",
        "invalid_trailing_comma.txt",
        "invalid_extra_data.txt",
        "invalid_unterminated.txt",
    ] {
        assert_invalid_json_fixture(file_name);
    }
}

/// Reports invalid UTF-8 as invalid JSON.
#[test]
fn reports_invalid_utf8_like_python() {
    assert_invalid_json_fixture("invalid_utf8.txt");
}

/// Reports multi-byte invalid UTF-8 sequences as invalid JSON.
#[test]
fn reports_invalid_utf8_spans_like_python() {
    for file_name in [
        "invalid_utf8_continuation.txt",
        "invalid_utf8_truncated.txt",
    ] {
        assert_invalid_json_fixture(file_name);
    }
}

/// Reports a string ending right after a unicode escape as invalid JSON.
#[test]
fn reports_unterminated_unicode_escape_like_python() {
    assert_invalid_json_fixture("invalid_unterminated_unicode.txt");
}

/// Bounds parser recursion on deeply nested input instead of overflowing.
#[test]
fn bounds_deep_nesting() {
    let (client, _requests) = build_client(vec![ok_fixture("deep_nesting.txt")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("deep nesting rejected");
    assert!(
        error.message.starts_with(
            "Otti response for POST /v1/changes is not valid JSON: recursion limit exceeded"
        ),
        "message: {}",
        error.message
    );
}

/// Truncates long error details to one thousand characters.
#[test]
fn truncates_long_error_details() {
    let (client, _requests) = build_client(vec![error_fixture(500, "long_message.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("http error reported");
    let prefix = "Otti request POST /v1/changes failed with HTTP 500: ";
    assert!(error.message.starts_with(prefix));
    assert_eq!(error.message.len(), prefix.len() + 1000);
}

/// Redacts before truncating so no token prefix survives the boundary.
#[test]
fn redacts_token_before_truncation() {
    let (client, _requests) = build_client(vec![error_fixture(500, "truncate_straddle.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("http error reported");
    let prefix = "Otti request POST /v1/changes failed with HTTP 500: ";
    let detail = &error.message[prefix.len()..];
    assert_eq!(detail.chars().count(), 1000);
    assert!(detail.contains("[REDACTED]"), "detail: {detail}");
    assert!(!detail.contains("secret"), "detail: {detail}");
}

/// Keeps the bearer token out of debug output.
#[test]
fn redacts_token_in_debug() {
    let (client, _requests) = build_client(vec![ok_fixture("close_ok.json")]);
    let rendered = format!("{client:?}");
    assert!(
        !rendered.contains(test_keys::SCRIPTED_OTTI_TOKEN),
        "debug: {rendered}"
    );
    assert!(rendered.contains("<redacted>"), "debug: {rendered}");
}

/// Rejects unsupported methods in the ureq requester.
#[test]
fn ureq_requester_rejects_unknown_method() {
    let requester = UreqHttpRequester;
    let request = HttpRequest {
        method: "DELETE".to_string(),
        url: "https://otti.example/v1/changes".to_string(),
        token: "token".to_string(),
        body: Vec::new(),
        timeout_seconds: 1,
        headers: Vec::new(),
    };
    let error = requester.send(&request).expect_err("method rejected");
    assert_eq!(error, "unsupported HTTP method `DELETE`");
}
