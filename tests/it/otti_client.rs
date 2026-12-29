//! Integration tests for the Otti HTTP client.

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

/// Builds one success response with a JSON body.
fn ok_json(body: &str) -> Result<HttpResponse, String> {
    Ok(HttpResponse {
        status: 200,
        body: body.as_bytes().to_vec(),
    })
}

/// Builds one error response with a raw body.
fn error_response(status: u16, body: &str) -> Result<HttpResponse, String> {
    Ok(HttpResponse {
        status,
        body: body.as_bytes().to_vec(),
    })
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
    let (client, requests) = build_client(vec![ok_json("{\"id\":\"chg-1\"}")]);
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
    let (client, requests) = build_client(vec![ok_json("{\"id\":\"x\"}")]);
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
    let (client, _requests) = build_client(vec![ok_json("{\"change\":{\"id\":\"nested-7\"}}")]);
    let id = client
        .open_change("intent", "actor", &[])
        .expect("open succeeds");
    assert_eq!(id, "nested-7");
}

/// Rejects non-object and id-less open responses.
#[test]
fn rejects_bad_open_responses() {
    let (client, _requests) = build_client(vec![ok_json("[1,2]")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("array response rejected");
    assert_eq!(
        error.message,
        "Otti open change response must be a JSON object"
    );

    let (client, _requests) = build_client(vec![ok_json("{\"change\":{}}")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("missing id rejected");
    assert_eq!(
        error.message,
        "Otti open change response did not include a change id"
    );

    let (client, _requests) = build_client(vec![ok_json("{\"id\":\"  \"}")]);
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
    let (client, requests) = build_client(vec![ok_json("{}")]);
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
    let (client, _requests) = build_client(vec![Ok(HttpResponse {
        status: 204,
        body: Vec::new(),
    })]);
    let value = client.close_change("chg-1").expect("empty body closes");
    assert_eq!(value.to_string(), "{}");
}

/// Reports conflicts with joined, token-redacted detail.
#[test]
fn reports_conflict_with_detail() {
    let (client, _requests) = build_client(vec![error_response(
        409,
        "{\"error\":\"stale\",\"conflicts\":[{\"id\":\"x\"}],\"message\":\"secret-token leaked\"}",
    )]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("conflict reported");
    assert!(error.conflict);
    assert_eq!(
        error.message,
        "Otti change conflict (409 change_conflict) on POST /v1/changes: stale: [REDACTED] leaked: conflicts=[{\"id\":\"x\"}]"
    );
}

/// Redacts the token from generic HTTP error details.
#[test]
fn redacts_token_from_http_errors() {
    let (client, _requests) = build_client(vec![error_response(
        500,
        "{\"message\":\"token secret-token bad\"}",
    )]);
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
    let (client, _requests) = build_client(vec![error_response(500, "boom")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("http error reported");
    assert_eq!(
        error.message,
        "Otti request POST /v1/changes failed with HTTP 500: HTTP 500 non-JSON response"
    );

    let (client, _requests) = build_client(vec![error_response(500, "")]);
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

/// Reports invalid JSON in a successful response.
#[test]
fn reports_invalid_json_success() {
    let (client, _requests) = build_client(vec![ok_json("not json")]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("invalid json reported");
    assert!(
        error
            .message
            .starts_with("Otti response for POST /v1/changes is not valid JSON:"),
        "message: {}",
        error.message
    );
}

/// Truncates long error details to one thousand characters.
#[test]
fn truncates_long_error_details() {
    let long = "x".repeat(1500);
    let body = format!("{{\"message\":\"{long}\"}}");
    let (client, _requests) = build_client(vec![error_response(500, &body)]);
    let error = client
        .open_change("intent", "actor", &[])
        .expect_err("http error reported");
    let prefix = "Otti request POST /v1/changes failed with HTTP 500: ";
    assert!(error.message.starts_with(prefix));
    assert_eq!(error.message.len(), prefix.len() + 1000);
}

/// Keeps the bearer token out of debug output.
#[test]
fn redacts_token_in_debug() {
    let (client, _requests) = build_client(vec![ok_json("{}")]);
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
