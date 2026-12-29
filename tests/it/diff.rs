//! Pure unified-diff helpers tested against fixture cases.

use std::collections::{BTreeMap, HashSet};

use otti_infra::constant as keys;
use otti_infra::diff;

use crate::common;

/// Builds file bytes from one text value.
fn bytes(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// Reads the generated `unified_file_diff` fixture cases.
fn read_diff_cases() -> serde_json::Value {
    let path = common::constant::fixture_directory(common::constant::DIFF_CASES_NAME);
    let text = std::fs::read_to_string(&path).expect("diff cases fixture exists");
    serde_json::from_str(&text).expect("diff cases fixture is JSON")
}

/// Matches every generated unified diff case.
#[test]
fn matches_python_diff_fixture_cases() {
    let cases = read_diff_cases();
    let mut mismatches = Vec::new();
    for case in cases.as_array().expect("case list") {
        let path = case["path"].as_str().expect("case path");
        let old_data = case["old"].as_str().map(bytes);
        let new_data = case["new"].as_str().map(bytes);
        let rendered = diff::unified_file_diff(path, old_data.as_deref(), new_data.as_deref());
        let expected = case["diff"].as_str().expect("case diff");
        if rendered != expected {
            mismatches.push(format!(
                "case {}:\n  got:      {rendered:?}\n  expected: {expected:?}",
                case["name"]
            ));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// Splits lines on Python's line boundaries, keeping endings.
#[test]
fn decodes_lines_on_python_boundaries() {
    assert_eq!(
        diff::decode_text_lines(b"a\r\nb\rc\n"),
        ["a\r\n", "b\r", "c\n"]
    );
    assert_eq!(
        diff::decode_text_lines("a\u{2028}b".as_bytes()),
        ["a\u{2028}", "b"]
    );
    assert!(diff::decode_text_lines(b"").is_empty());
}

/// Replaces invalid UTF-8 bytes like Python's `errors="replace"`.
#[test]
fn replaces_invalid_utf8_like_python() {
    assert_eq!(diff::decode_text_lines(b"a\xff\n"), ["a\u{fffd}\n"]);
}

/// Reports NUL-bearing content as a binary diff.
#[test]
fn reports_binary_files() {
    assert_eq!(
        diff::unified_file_diff("x.bin", Some(b"\0a"), Some(b"b")),
        "Binary files a/x.bin and b/x.bin differ\n"
    );
}

/// Returns no diff for two missing or two identical sides.
#[test]
fn returns_empty_diff_for_absent_or_identical_sides() {
    assert_eq!(diff::unified_file_diff("x.txt", None, None), "");
    assert_eq!(
        diff::unified_file_diff("x.txt", Some(b"same"), Some(b"same")),
        ""
    );
}

/// Builds one current-files map with manifest, secret and staged entries.
fn current_files() -> BTreeMap<String, Vec<u8>> {
    let mut current = BTreeMap::new();
    current.insert(
        keys::MANAGED_MANIFEST_FILENAME.to_string(),
        bytes("a.txt\n.env\n.stage.old\nmissing.txt\n\n b.txt \n"),
    );
    current.insert("a.txt".to_string(), bytes("a"));
    current.insert("b.txt".to_string(), bytes("b"));
    current.insert(
        keys::OUTPUT_WORKLOAD_ENV_FILENAME.to_string(),
        bytes("secret"),
    );
    current.insert(".stage.new".to_string(), bytes("staged"));
    current.insert("other.txt".to_string(), bytes("other"));
    current
}

/// Selects manifest-listed files, excluding secrets and staged paths.
#[test]
fn selects_manifest_files_excluding_secrets() {
    let selected = diff::old_files_for_diff(&current_files(), None);
    assert_eq!(
        selected.get("a.txt").map(Vec::as_slice),
        Some(bytes("a").as_slice())
    );
    assert_eq!(
        selected.get("b.txt").map(Vec::as_slice),
        Some(bytes("b").as_slice())
    );
    assert_eq!(selected.len(), 2);
}

/// Falls back to the current set when no manifest was managed.
#[test]
fn falls_back_without_manifest() {
    let mut current = current_files();
    current.remove(keys::MANAGED_MANIFEST_FILENAME);
    let all = diff::old_files_for_diff(&current, None);
    assert_eq!(all.len(), 3);
    assert!(all.contains_key("other.txt"));
    let only_a: HashSet<String> = HashSet::from(["a.txt".to_string()]);
    let filtered = diff::old_files_for_diff(&current, Some(&only_a));
    assert_eq!(filtered.len(), 1);
    assert!(filtered.contains_key("a.txt"));
}

/// Keeps a literal `{to_file}` filename spelling inside a binary diff.
#[test]
fn keeps_placeholder_spelling_in_binary_labels() {
    assert_eq!(
        diff::unified_file_diff("weird/{to_file}.txt", Some(b"\0a"), Some(b"b")),
        "Binary files a/weird/{to_file}.txt and b/weird/{to_file}.txt differ\n"
    );
}
