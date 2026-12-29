//! Op log and content-address store through the public API.

use crate::common::constant as test_keys;
use otti_infra::constant as keys;
use otti_infra::op_log::{
    OpLog, OpLogEntry, OpLogRecord, build_content_address, get_content_address_path,
};
use std::path::PathBuf;

/// Builds one log record for the demo project apply.
fn build_record() -> OpLogRecord {
    OpLogRecord {
        timestamp: test_keys::OP_LOG_TEST_TIMESTAMP.to_string(),
        actor: test_keys::OP_LOG_TEST_ACTOR.to_string(),
        operation: keys::APPLY_COMMAND.to_string(),
        plan_id: None,
        reference: Some(test_keys::OP_LOG_TEST_REFERENCE.to_string()),
        result: test_keys::OP_LOG_TEST_RESULT.to_string(),
        detail: serde_json::json!({"targets": [test_keys::DEMO_PROJECT]}),
    }
}

/// Builds one planned log record for the demo project apply.
fn build_planned_record() -> OpLogRecord {
    OpLogRecord {
        plan_id: Some(test_keys::OP_LOG_TEST_PLAN_ID.to_string()),
        ..build_record()
    }
}

/// Returns the log path inside one not-yet-created state directory.
fn build_log_path(directory: &std::path::Path) -> PathBuf {
    directory.join("state").join("ops.jsonl")
}

/// Appends one record and returns its entry.
fn append_record(log: &OpLog, record: &OpLogRecord) -> OpLogEntry {
    log.append(record).expect("op log appends")
}

/// Returns every line of the log file at one path.
fn read_log_lines(path: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .expect("log reads")
        .lines()
        .map(str::to_string)
        .collect()
}

/// Rewrites the log file from its lines.
fn write_log_lines(path: &std::path::Path, lines: &[String]) {
    let mut text = lines.join(keys::LINE_ENDING);
    text.push_str(keys::LINE_ENDING);
    std::fs::write(path, text).expect("log rewrites");
}

/// Returns the index of a marker inside one line, asserting it is present.
fn find_marker(line: &str, marker: &str) -> usize {
    line.find(marker).expect("marker present")
}

/// Appends two entries to one fresh log and returns the log and entries.
fn build_two_entry_log(directory: &std::path::Path) -> (OpLog, OpLogEntry, OpLogEntry) {
    let log = OpLog::new(build_log_path(directory));
    let first = append_record(&log, &build_record());
    let second = append_record(&log, &build_planned_record());
    (log, first, second)
}

/// Builds a two-entry log and returns it with its path and file lines.
fn build_two_entry_lines(directory: &std::path::Path) -> (OpLog, PathBuf, Vec<String>) {
    let (log, _, _) = build_two_entry_log(directory);
    let path = build_log_path(directory);
    let lines = read_log_lines(&path);
    (log, path, lines)
}

/// Stores the test content and returns the store, address and artifact path.
fn store_test_content(directory: &std::path::Path) -> (PathBuf, String, PathBuf) {
    let store = directory.join("artifacts");
    let address =
        build_content_address(&store, test_keys::OP_LOG_TEST_CONTENT).expect("content stores");
    let path = get_content_address_path(&store, &address);
    (store, address, path)
}

#[test]
fn appends_records_and_reads_entries_back_in_sequence() {
    let directory = tempfile::tempdir().expect("tempdir");
    let log = OpLog::new(build_log_path(directory.path()));
    let first = append_record(&log, &build_record());
    let second = append_record(&log, &build_planned_record());

    assert_eq!(first.sequence, 1);
    assert_eq!(first.previous_hash, keys::OP_LOG_FIRST_PREVIOUS_HASH);
    assert_eq!(first.hash, test_keys::OP_LOG_TEST_FIRST_HASH);
    assert_eq!(second.sequence, 2);
    assert_eq!(second.previous_hash, first.hash);
    assert_eq!(second.hash.len(), 64);
    assert!(
        second
            .hash
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );

    let entries = log.read_entries().expect("entries read");
    assert_eq!(entries, vec![first, second]);
    assert_eq!(
        entries[1].record.plan_id.as_deref(),
        Some(test_keys::OP_LOG_TEST_PLAN_ID)
    );
    assert_eq!(
        entries[0].record.detail,
        serde_json::json!({"targets": [test_keys::DEMO_PROJECT]})
    );
    log.verify_chain().expect("chain verifies");
}

#[test]
fn missing_log_reads_as_empty_and_verifies() {
    let directory = tempfile::tempdir().expect("tempdir");
    let log = OpLog::new(build_log_path(directory.path()));
    assert!(log.read_entries().expect("empty reads").is_empty());
    log.verify_chain().expect("empty chain verifies");
}

#[test]
fn verify_chain_detects_tampered_record_detail() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (log, path, mut lines) = build_two_entry_lines(directory.path());
    let start = find_marker(&lines[0], test_keys::OP_LOG_TEST_RESULT);
    lines[0].replace_range(start..start + test_keys::OP_LOG_TEST_RESULT.len(), "failed");
    write_log_lines(&path, &lines);

    let error = log.verify_chain().expect_err("tamper detected");
    assert!(
        error.0.contains("hash mismatch at sequence 1"),
        "hash mismatch reported: {}",
        error.0
    );
    let error = log
        .append(&build_record())
        .expect_err("append refuses a broken chain");
    assert!(
        error.0.contains("hash mismatch"),
        "append refused: {}",
        error.0
    );
}

#[test]
fn verify_chain_detects_deleted_middle_entry() {
    let directory = tempfile::tempdir().expect("tempdir");
    let log = OpLog::new(build_log_path(directory.path()));
    append_record(&log, &build_record());
    append_record(&log, &build_planned_record());
    append_record(&log, &build_record());
    let path = build_log_path(directory.path());
    let mut lines = read_log_lines(&path);
    lines.remove(1);
    write_log_lines(&path, &lines);

    let error = log.verify_chain().expect_err("gap detected");
    assert!(
        error.0.contains("sequence mismatch: expected 2, found 3"),
        "sequence gap reported: {}",
        error.0
    );
}

#[test]
fn verify_chain_detects_broken_previous_hash_link() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (log, path, mut lines) = build_two_entry_lines(directory.path());
    let link = format!(
        "{}{}{}{}",
        keys::DOUBLE_QUOTE,
        keys::OP_LOG_PREVIOUS_HASH_KEY,
        keys::DOUBLE_QUOTE,
        keys::JSON_COMPACT_COLON_SEPARATOR
    );
    let start = find_marker(&lines[1], &link) + link.len() + keys::DOUBLE_QUOTE.len();
    let zeros = "0".repeat(64);
    lines[1].replace_range(start..start + 64, &zeros);
    write_log_lines(&path, &lines);

    let error = log.verify_chain().expect_err("broken link detected");
    assert!(
        error.0.contains("previous hash mismatch at sequence 2"),
        "link break reported: {}",
        error.0
    );
}

#[test]
fn read_entries_rejects_a_line_that_is_not_json() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = build_log_path(directory.path());
    std::fs::create_dir_all(path.parent().expect("parent")).expect("parent creates");
    std::fs::write(&path, "not json\n").expect("log writes");
    let log = OpLog::new(path);

    let error = log.read_entries().expect_err("bad line rejected");
    assert!(
        error.0.contains("invalid op log entry at line 1"),
        "bad line reported: {}",
        error.0
    );
}

#[test]
fn read_entries_rejects_an_entry_missing_a_field() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (log, path, mut lines) = build_two_entry_lines(directory.path());
    let mut value: serde_json::Value = serde_json::from_str(&lines[0]).expect("entry parses");
    value
        .as_object_mut()
        .expect("entry object")
        .remove(keys::DETAIL_KEY);
    lines[0] = serde_json::to_string(&value).expect("entry serializes");
    write_log_lines(&path, &lines);

    let error = log.read_entries().expect_err("missing field rejected");
    assert!(
        error.0.contains("invalid op log entry at line 1"),
        "missing field reported: {}",
        error.0
    );
    assert!(
        error.0.contains(keys::DETAIL_KEY),
        "field named: {}",
        error.0
    );
}

#[test]
fn content_address_stores_content_once_under_its_digest() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (store, address, path) = store_test_content(directory.path());
    assert_eq!(address, test_keys::OP_LOG_TEST_CONTENT_ADDRESS);

    assert_eq!(path, store.join(test_keys::OP_LOG_TEST_CONTENT_ADDRESS));
    assert_eq!(
        std::fs::read(&path).expect("artifact reads"),
        test_keys::OP_LOG_TEST_CONTENT
    );

    let again = build_content_address(&store, test_keys::OP_LOG_TEST_CONTENT)
        .expect("content stores again");
    assert_eq!(again, address);
    let other = build_content_address(&store, b"other-bytes").expect("other content stores");
    assert_ne!(other, address);
}

#[test]
fn content_address_detects_a_corrupted_artifact() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (store, _, path) = store_test_content(directory.path());
    std::fs::write(&path, b"corrupted").expect("artifact corrupts");

    let error = build_content_address(&store, test_keys::OP_LOG_TEST_CONTENT)
        .expect_err("corruption detected");
    assert!(
        error.0.contains("does not match its content address"),
        "conflict reported: {}",
        error.0
    );
}
