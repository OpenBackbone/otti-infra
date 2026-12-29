//! Integration tests for the Otti HTTP client.

use crate::common::constant as test_keys;
use otti_infra::otti_client::{
    HttpRequest, HttpRequester, HttpResponse, OttiClient, UreqHttpRequester,
};
use std::cell::RefCell;
use std::rc::Rc;

/// A scripted requester that records requests and replays responses.
struct FakeRequester {
    requests: Rc<RefCell<Vec<HttpRequest>>>,
    outcomes: RefCell<Vec<Result<HttpResponse, String>>>,
}

impl HttpRequester for FakeRequester {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        self.requests.borrow_mut().push(request.clone());
        let mut outcomes = self.outcomes.borrow_mut();
        if outcomes.is_empty() {
            return Err("no scripted response".to_string());
        }
        outcomes.remove(0)
    }
}

/// Builds a client over a fake requester.
fn build_client(
    outcomes: Vec<Result<HttpResponse, String>>,
) -> (OttiClient, Rc<RefCell<Vec<HttpRequest>>>) {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let requester = FakeRequester {
        requests: Rc::clone(&requests),
        outcomes: RefCell::new(outcomes),
    };
    let client = OttiClient::with_requester(
        "https://otti.example/",
        "secret-token",
        30,
        Box::new(requester),
    )
    .expect("client builds");
    (client, requests)
}

/// Builds one response with a raw body.
fn response_with(status: u16, body: Vec<u8>) -> Result<HttpResponse, String> {
    Ok(HttpResponse { status, body })
}

/// Builds one success response from a fixture file.
fn ok_fixture(file_name: &str) -> Result<HttpResponse, String> {
    response_with(200, read_case_bytes(file_name))
}

/// Builds one error response from a fixture file.
fn error_fixture(status: u16, file_name: &str) -> Result<HttpResponse, String> {
    response_with(status, read_case_bytes(file_name))
}

/// Reads one client case fixture by file name as bytes.
fn read_case_bytes(file_name: &str) -> Vec<u8> {
    let path = crate::common::constant::fixture_directory(test_keys::OTTI_CLIENT_CASES_NAME)
        .join(file_name);
    std::fs::read(&path).expect("client case reads")
}

/// Rejects an empty server URL and an empty token.
#[test]
fn rejects_empty_server_and_token() {
    let empty_server = OttiClient::with_requester(
        "",
        "token",
        30,
        Box::new(FakeRequester {
            requests: Rc::new(RefCell::new(Vec::new())),
            outcomes: RefCell::new(Vec::new()),
        }),
    )
    .expect_err("empty server rejected");
    assert_eq!(empty_server.message, "Otti server URL is required");
    let empty_token = OttiClient::with_requester(
        "https://otti.example",
        "",
        30,
        Box::new(FakeRequester {
            requests: Rc::new(RefCell::new(Vec::new())),
            outcomes: RefCell::new(Vec::new()),
        }),
    )
    .expect_err("empty token rejected");
    assert_eq!(empty_token.message, "Otti write token is required");
}

/// Opens a change and sends the Python-shaped JSON body.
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
    let sent = requests.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].url, "https://otti.example/v1/changes");
    assert_eq!(sent[0].token, "secret-token");
    assert_eq!(sent[0].timeout_seconds, 30);
    assert_eq!(
        String::from_utf8(sent[0].body.clone()).expect("body is text"),
        "{\"intent\": \"homelab apply (abc1234)\", \"actor\": \"homelab-apply\", \"touches\": [\"alpha\"]}"
    );
}

/// Escapes non-ASCII body text like Python ensure_ascii dumps.
#[test]
fn escapes_non_ascii_like_python() {
    let (client, requests) = build_client(vec![ok_fixture("open_id.json")]);
    client
        .open_change("caf\u{e9} \u{1f600}", "actor", &[])
        .expect("open succeeds");
    let sent = requests.borrow();
    let body = String::from_utf8(sent[0].body.clone()).expect("body is text");
    assert!(
        body.contains("caf\\u00e9 \\ud83d\\ude00"),
        "ascii-escaped body: {body}"
    );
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

/// Stringifies a container id like Python str().
#[test]
fn opens_container_id_as_python_str() {
    let (client, _requests) = build_client(vec![ok_fixture("open_container_id.json")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "[True, None]");
}

/// Rejects a BOM-prefixed body like Python text-mode json.loads.
#[test]
fn rejects_bom_prefixed_body_like_python() {
    let (client, _requests) = build_client(vec![ok_fixture("bom_open.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("bom body rejected");
    assert_eq!(
        error.message,
        "Otti response for POST /v1/changes is not valid JSON: Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)"
    );
}

/// Accepts Python-only numeric literals and big integers as ids.
#[test]
fn opens_python_numeric_ids() {
    let (client, _requests) = build_client(vec![ok_fixture("open_nan_id.json")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "nan");

    let (client, _requests) = build_client(vec![ok_fixture("open_infinity_id.json")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "inf");

    let (client, _requests) = build_client(vec![ok_fixture("open_bigint_id.json")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "123456789012345678901234567890");
}

/// Renders a halfway float digit case with Python ties-to-even rounding.
#[test]
fn opens_tie_float_id_like_python() {
    let (client, _requests) = build_client(vec![ok_fixture("open_tie_float_id.json")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "1000000000000000.2");
}

/// Renders a power-of-two float id with the shorter neighbor digits.
#[test]
fn opens_power_of_two_id_like_python() {
    let (client, _requests) = build_client(vec![ok_fixture("open_power_of_two_id.json")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "5.960464477539063e-08");
}

/// Rejects an integer beyond the Python conversion digit limit.
#[test]
fn rejects_oversized_integer_like_python() {
    let (client, _requests) = build_client(vec![ok_fixture("huge_int_id.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("oversized integer rejected");
    assert_eq!(
        error.message,
        "Otti response for POST /v1/changes is not valid JSON: Exceeds the limit (4300 digits) for integer string conversion: value has 5000 digits; use sys.set_int_max_str_digits() to increase the limit"
    );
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
    let sent = requests.borrow();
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
    let (client, _requests) = build_client(vec![response_with(204, Vec::new())]);
    let value = client.close_change("chg-1").expect("empty body closes");
    assert_eq!(value.to_string(), "{}");
}

/// Reports conflicts with joined, token-redacted detail.
#[test]
fn reports_conflict_with_detail() {
    let (client, _requests) = build_client(vec![error_fixture(409, "conflict.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("conflict reported");
    assert!(error.conflict);
    assert_eq!(
        error.message,
        "Otti change conflict (409 change_conflict) on POST /v1/changes: stale: [REDACTED] leaked: conflicts=[{\"id\":\"x\"}]"
    );
}

/// Formats floats in conflict dumps like Python json.
#[test]
fn reports_float_conflict_like_python() {
    let (client, _requests) = build_client(vec![error_fixture(409, "float_conflict.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("conflict reported");
    assert!(error.conflict);
    assert_eq!(
        error.message,
        "Otti change conflict (409 change_conflict) on POST /v1/changes: bad: conflicts=[1e+16,1.0]"
    );
}

/// Formats NaN in conflict dumps like Python json.
#[test]
fn reports_nan_conflict_like_python() {
    let (client, _requests) = build_client(vec![error_fixture(409, "nan_conflict.json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("conflict reported");
    assert!(error.conflict);
    assert_eq!(
        error.message,
        "Otti change conflict (409 change_conflict) on POST /v1/changes: bad: conflicts=[NaN]"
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

    let (client, _requests) = build_client(vec![response_with(500, Vec::new())]);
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

/// Reports invalid JSON with Python decoder wording and positions.
#[test]
fn reports_invalid_json_like_python() {
    let cases = [
        (
            "invalid_not_json.txt",
            "Expecting value: line 1 column 1 (char 0)",
        ),
        (
            "invalid_object_open.txt",
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        (
            "invalid_trailing_comma.txt",
            "Illegal trailing comma before end of array: line 1 column 3 (char 2)",
        ),
        (
            "invalid_extra_data.txt",
            "Extra data: line 1 column 9 (char 8)",
        ),
        (
            "invalid_unterminated.txt",
            "Unterminated string starting at: line 1 column 1 (char 0)",
        ),
    ];
    for (file_name, suffix) in cases {
        let (client, _requests) = build_client(vec![ok_fixture(file_name)]);
        let error = client
            .open_change("intent", "actor", &[])
            .expect_err("invalid json reported");
        assert_eq!(
            error.message,
            format!("Otti response for POST /v1/changes is not valid JSON: {suffix}"),
            "case {file_name}"
        );
    }
}

/// Reports invalid UTF-8 with Python decoder wording.
#[test]
fn reports_invalid_utf8_like_python() {
    let (client, _requests) = build_client(vec![ok_fixture("invalid_utf8.txt")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("invalid utf8 reported");
    assert_eq!(
        error.message,
        "Otti response for POST /v1/changes is not valid JSON: 'utf-8' codec can't decode byte 0xff in position 0: invalid start byte"
    );
}

/// Reports multi-byte utf-8 spans like the CPython decoder.
#[test]
fn reports_invalid_utf8_spans_like_python() {
    let (client, _requests) = build_client(vec![ok_fixture("invalid_utf8_continuation.txt")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("invalid utf8 reported");
    assert_eq!(
        error.message,
        "Otti response for POST /v1/changes is not valid JSON: 'utf-8' codec can't decode bytes in position 0-1: invalid continuation byte"
    );

    let (client, _requests) = build_client(vec![ok_fixture("invalid_utf8_truncated.txt")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("invalid utf8 reported");
    assert_eq!(
        error.message,
        "Otti response for POST /v1/changes is not valid JSON: 'utf-8' codec can't decode bytes in position 0-1: unexpected end of data"
    );
}

/// Reports a string ending right after a unicode escape like CPython.
#[test]
fn reports_unterminated_unicode_escape_like_python() {
    let (client, _requests) = build_client(vec![ok_fixture("invalid_unterminated_unicode.txt")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("invalid escape reported");
    assert_eq!(
        error.message,
        "Otti response for POST /v1/changes is not valid JSON: Invalid \\uXXXX escape: line 1 column 6 (char 5)"
    );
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
            "Otti response for POST /v1/changes is not valid JSON: maximum recursion depth exceeded"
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
    assert!(!rendered.contains("secret-token"), "debug: {rendered}");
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
    };
    let error = requester.send(&request).expect_err("method rejected");
    assert_eq!(error, "unsupported HTTP method `DELETE`");
}
