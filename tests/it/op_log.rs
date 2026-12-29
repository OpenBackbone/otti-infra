//! Op log and content-address store through the public API.

use crate::common::constant as test_keys;
use otti_infra::constant as keys;
use otti_infra::op_log::{
    OpLog, OpLogEntry, OpLogRecord, build_content_address, get_content_address_path,
};
use serde_json::Value;
use std::path::PathBuf;

/// Builds the detail value every test record carries.
fn build_detail() -> Value {
    let mut object = serde_json::Map::new();
    object.insert(
        keys::TARGETS_KEY.to_string(),
        Value::Array(vec![Value::String(test_keys::DEMO_PROJECT.to_string())]),
    );
    Value::Object(object)
}

/// Builds one log record for the demo project apply.
fn build_record() -> OpLogRecord {
    OpLogRecord {
        timestamp: test_keys::OP_LOG_TEST_TIMESTAMP.to_string(),
        actor: test_keys::OP_LOG_TEST_ACTOR.to_string(),
        operation: keys::APPLY_COMMAND.to_string(),
        plan_id: None,
        reference: Some(test_keys::OP_LOG_TEST_REFERENCE.to_string()),
        result: test_keys::OP_LOG_TEST_RESULT.to_string(),
        detail: build_detail(),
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
    directory
        .join(test_keys::OP_LOG_TEST_STATE_DIRECTORY_NAME)
        .join(test_keys::OP_LOG_TEST_LOG_FILENAME)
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

/// Tampers one marker inside the first entry and rewrites the log.
fn tamper_first_entry_marker(
    directory: &std::path::Path,
    marker: &str,
    replacement: &str,
) -> (OpLog, PathBuf) {
    let (log, path, mut lines) = build_two_entry_lines(directory);
    let start = find_marker(&lines[0], marker);
    lines[0].replace_range(start..start + marker.len(), replacement);
    write_log_lines(&path, &lines);
    (log, path)
}

/// Asserts verification and append both report a first-entry hash mismatch.
fn assert_first_entry_hash_mismatch(log: &OpLog, path: &std::path::Path) {
    let error = log.verify_chain().expect_err("tamper detected");
    assert!(
        error.0.contains("hash mismatch at sequence 1"),
        "hash mismatch reported: {}",
        error.0
    );
    let message = assert_append_refused_preserves(log, path);
    assert!(
        message.contains("hash mismatch"),
        "append refused: {}",
        message
    );
}

/// Mutates the first entry object, rewrites the log and returns it.
fn mutate_first_entry(
    directory: &std::path::Path,
    mutate: impl Fn(&mut serde_json::Map<String, Value>),
) -> (OpLog, PathBuf) {
    let (log, path, mut lines) = build_two_entry_lines(directory);
    let mut value: Value = serde_json::from_str(&lines[0]).expect("entry parses");
    mutate(value.as_object_mut().expect("entry object"));
    lines[0] = serde_json::to_string(&value).expect("entry serializes");
    write_log_lines(&path, &lines);
    (log, path)
}

/// Asserts one refused append leaves the log file byte-identical.
fn assert_append_refused_preserves(log: &OpLog, path: &std::path::Path) -> String {
    let before = std::fs::read(path).expect("log reads");
    let error = log.append(&build_record()).expect_err("append refused");
    let after = std::fs::read(path).expect("log reads again");
    assert_eq!(after, before, "refused append preserves log bytes");
    error.0
}

/// Stores the test content and returns the store, address and artifact path.
fn store_test_content(directory: &std::path::Path) -> (PathBuf, String, PathBuf) {
    let store = directory.join(test_keys::OP_LOG_TEST_ARTIFACTS_DIRECTORY_NAME);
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
    assert_eq!(second.hash.len(), test_keys::OP_LOG_TEST_DIGEST_LENGTH);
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
    assert_eq!(entries[0].record.detail, build_detail());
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
    let (log, path) = tamper_first_entry_marker(
        directory.path(),
        test_keys::OP_LOG_TEST_RESULT,
        test_keys::OP_LOG_TEST_TAMPERED_RESULT,
    );
    assert_first_entry_hash_mismatch(&log, &path);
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
    let zeros = "0".repeat(test_keys::OP_LOG_TEST_DIGEST_LENGTH);
    lines[1].replace_range(start..start + test_keys::OP_LOG_TEST_DIGEST_LENGTH, &zeros);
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
    let (log, _) = mutate_first_entry(directory.path(), |object| {
        object.remove(keys::DETAIL_KEY);
    });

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
fn content_address_repairs_a_corrupted_artifact() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (store, address, path) = store_test_content(directory.path());
    std::fs::write(&path, test_keys::OP_LOG_TEST_CORRUPT_CONTENT).expect("artifact corrupts");

    let repaired =
        build_content_address(&store, test_keys::OP_LOG_TEST_CONTENT).expect("corruption repaired");
    assert_eq!(repaired, address);
    assert_eq!(
        std::fs::read(&path).expect("artifact reads"),
        test_keys::OP_LOG_TEST_CONTENT
    );
}

#[test]
fn read_entries_rejects_an_unterminated_final_line() {
    let directory = tempfile::tempdir().expect("tempdir");
    let log = OpLog::new(build_log_path(directory.path()));
    append_record(&log, &build_record());
    let path = build_log_path(directory.path());
    let mut bytes = std::fs::read(&path).expect("log reads");
    assert_eq!(bytes.last(), Some(&b'\n'));
    bytes.pop();
    std::fs::write(&path, &bytes).expect("log truncates");

    let error = log.verify_chain().expect_err("unterminated line detected");
    assert!(
        error.0.contains("invalid op log entry at line 1"),
        "line named: {}",
        error.0
    );
    assert!(
        error.0.contains(keys::OP_LOG_UNTERMINATED_LINE_MESSAGE),
        "reason named: {}",
        error.0
    );
    let message = assert_append_refused_preserves(&log, &path);
    assert!(
        message.contains(keys::OP_LOG_UNTERMINATED_LINE_MESSAGE),
        "append refused: {}",
        message
    );
}

#[test]
fn read_entries_rejects_an_unknown_entry_field() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (log, _) = mutate_first_entry(directory.path(), |object| {
        object.insert(
            test_keys::OP_LOG_TEST_UNKNOWN_FIELD.to_string(),
            Value::Number(1.into()),
        );
    });

    let error = log.read_entries().expect_err("unknown field rejected");
    assert!(
        error.0.contains("is not recognized"),
        "unknown field reported: {}",
        error.0
    );
    assert!(
        error.0.contains(test_keys::OP_LOG_TEST_UNKNOWN_FIELD),
        "field named: {}",
        error.0
    );
}

#[test]
fn read_entries_rejects_a_missing_null_plan_id() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (log, _) = mutate_first_entry(directory.path(), |object| {
        object.remove(keys::OP_LOG_PLAN_ID_KEY);
    });

    let error = log.read_entries().expect_err("missing plan_id rejected");
    assert!(
        error.0.contains(keys::OP_LOG_PLAN_ID_KEY),
        "field named: {}",
        error.0
    );
}

#[test]
fn verify_chain_detects_tampered_nested_detail() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (log, path) = tamper_first_entry_marker(
        directory.path(),
        test_keys::DEMO_PROJECT,
        test_keys::OP_LOG_TEST_TAMPERED_TARGET,
    );
    assert_first_entry_hash_mismatch(&log, &path);
}

#[test]
fn concurrent_appends_serialize_into_one_consecutive_chain() {
    let directory = tempfile::tempdir().expect("tempdir");
    let log = OpLog::new(build_log_path(directory.path()));
    let thread_count = test_keys::OP_LOG_TEST_THREAD_COUNT;
    let appends_per_thread = test_keys::OP_LOG_TEST_APPENDS_PER_THREAD;
    std::thread::scope(|scope| {
        for _ in 0..thread_count {
            scope.spawn(|| {
                for _ in 0..appends_per_thread {
                    append_record(&log, &build_record());
                }
            });
        }
    });

    let entries = log.read_entries().expect("entries read");
    assert_eq!(entries.len(), thread_count * appends_per_thread);
    for (index, entry) in entries.iter().enumerate() {
        assert_eq!(
            entry.sequence,
            u64::try_from(index + 1).expect("sequence fits")
        );
    }
    log.verify_chain().expect("chain verifies");
}

/// Creates one symlink content artifact and returns the store and target.
fn build_symlink_artifact(directory: &std::path::Path) -> (PathBuf, PathBuf) {
    let store = directory.join(test_keys::OP_LOG_TEST_ARTIFACTS_DIRECTORY_NAME);
    std::fs::create_dir_all(&store).expect("store creates");
    let target = directory.join(test_keys::OP_LOG_TEST_ELSEWHERE_NAME);
    let artifact = store.join(test_keys::OP_LOG_TEST_CONTENT_ADDRESS);
    std::os::unix::fs::symlink(&target, &artifact).expect("symlink creates");
    (store, target)
}

#[test]
fn content_address_refuses_a_dangling_symlink_artifact() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (store, target) = build_symlink_artifact(directory.path());

    let error = build_content_address(&store, test_keys::OP_LOG_TEST_CONTENT)
        .expect_err("dangling artifact refused");
    assert!(
        error.0.contains("content artifact is not a regular file"),
        "non-regular artifact reported: {}",
        error.0
    );
    assert!(!target.exists(), "symlink target stays uncreated");
}

#[test]
fn content_address_refuses_a_symlink_to_matching_content() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (store, target) = build_symlink_artifact(directory.path());
    std::fs::write(&target, test_keys::OP_LOG_TEST_CONTENT).expect("target writes");

    let error = build_content_address(&store, test_keys::OP_LOG_TEST_CONTENT)
        .expect_err("symlink artifact refused");
    assert!(
        error.0.contains("content artifact is not a regular file"),
        "non-regular artifact reported: {}",
        error.0
    );
    assert_eq!(
        std::fs::read(&target).expect("target reads"),
        test_keys::OP_LOG_TEST_CONTENT
    );
}

#[test]
fn append_detects_same_length_tamper_with_restored_mtime() {
    let directory = tempfile::tempdir().expect("tempdir");
    let (log, path, mut lines) = build_two_entry_lines(directory.path());
    let original_length = std::fs::metadata(&path).expect("metadata reads").len();
    let original_modified = std::fs::metadata(&path)
        .expect("metadata reads")
        .modified()
        .expect("mtime available");
    std::thread::sleep(std::time::Duration::from_millis(
        test_keys::OP_LOG_TEST_CTIME_SETTLE_MILLIS,
    ));
    let marker = test_keys::OP_LOG_TEST_TIMESTAMP;
    let start = find_marker(&lines[0], marker);
    let replacement = test_keys::OP_LOG_TEST_TAMPERED_TIMESTAMP;
    lines[0].replace_range(start..start + replacement.len(), replacement);
    write_log_lines(&path, &lines);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("log opens");
    file.set_times(std::fs::FileTimes::new().set_modified(original_modified))
        .expect("mtime restored");
    let rewritten = std::fs::metadata(&path).expect("metadata reads");
    assert_eq!(rewritten.len(), original_length);
    assert_eq!(
        rewritten.modified().expect("mtime available"),
        original_modified
    );

    let message = assert_append_refused_preserves(&log, &path);
    assert!(
        message.contains("hash mismatch"),
        "tamper refused: {}",
        message
    );
}
