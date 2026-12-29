//! Pure unified-diff helpers for comparing rendered and live file sets.
//!
//! Ported from otti-platform `platform/apply/apply.py`
//! (`decode_text_lines`, `unified_file_diff`, `old_files_for_diff`,
//! Apache-2.0) using the `similar` crate for unified diff computation.

use std::collections::{BTreeMap, HashSet};

use similar::TextDiff;

use crate::constant as keys;
use crate::text::build_templated_text;

/// Decodes file bytes for diffing, keeping each line's ending.
pub fn decode_text_lines(data: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(data);
    split_python_lines(&text)
}

/// Splits changed-path stdin text on the Python engine's line boundaries.
///
/// Python `splitlines` also breaks on a bare carriage return, which Rust
/// `str::lines` misses; the empty pieces a `\r\n` pair yields are filtered
/// out during changed-path normalization.
pub fn split_changed_lines(text: &str) -> Vec<String> {
    text.split(|character: char| keys::CHANGED_PATH_LINE_BREAKS.contains(&character))
        .map(str::to_string)
        .collect()
}

/// Splits text the way Python `str.splitlines(True)` does.
fn split_python_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut characters = text.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        if !keys::CHANGED_PATH_LINE_BREAKS.contains(&character) {
            continue;
        }
        let mut end = index + character.len_utf8();
        if character == '\r' && matches!(characters.peek(), Some((_, '\n'))) {
            characters.next();
            end += 1;
        }
        lines.push(text[start..end].to_string());
        start = end;
    }
    if start < text.len() {
        lines.push(text[start..].to_string());
    }
    lines
}

/// Returns a unified diff for one added, removed or modified file.
pub fn unified_file_diff(path: &str, old_data: Option<&[u8]>, new_data: Option<&[u8]>) -> String {
    if old_data.is_none() && new_data.is_none() {
        return String::new();
    }
    if matches!((old_data, new_data), (Some(old_bytes), Some(new_bytes)) if old_bytes == new_bytes)
    {
        return String::new();
    }
    let from_file = diff_file_label(path, old_data, keys::DIFF_FROM_FILE_FORMAT);
    let to_file = diff_file_label(path, new_data, keys::DIFF_TO_FILE_FORMAT);
    if is_binary_diff_data(old_data) || is_binary_diff_data(new_data) {
        return replace_diff_placeholders(
            keys::DIFF_BINARY_FORMAT,
            "{from_file}",
            &from_file,
            "{to_file}",
            &to_file,
        );
    }
    let old_lines = old_data.map_or_else(Vec::new, decode_text_lines);
    let new_lines = new_data.map_or_else(Vec::new, decode_text_lines);
    let old_refs: Vec<&str> = old_lines.iter().map(String::as_str).collect();
    let new_refs: Vec<&str> = new_lines.iter().map(String::as_str).collect();
    TextDiff::configure()
        .newline_terminated(true)
        .diff_slices(&old_refs, &new_refs)
        .unified_diff()
        .context_radius(keys::UNIFIED_DIFF_CONTEXT_LINES)
        .header(&from_file, &to_file)
        .missing_newline_hint(false)
        .to_string()
}

/// Replaces two placeholders in one pass, so values stay literal.
///
/// Sequential replacement would also rewrite placeholder spellings that
/// arrive inside the first value, unlike Python's f-string interpolation.
fn replace_diff_placeholders(
    template: &str,
    first_name: &str,
    first_value: &str,
    second_name: &str,
    second_value: &str,
) -> String {
    let mut replaced = String::new();
    let mut rest = template;
    loop {
        let first_at = rest.find(first_name);
        let second_at = rest.find(second_name);
        let (at, name, value) = match (first_at, second_at) {
            (None, None) => {
                replaced.push_str(rest);
                break;
            }
            (Some(at), None) => (at, first_name, first_value),
            (Some(at), Some(other)) if at <= other => (at, first_name, first_value),
            (_, Some(at)) => (at, second_name, second_value),
        };
        replaced.push_str(&rest[..at]);
        replaced.push_str(value);
        rest = &rest[at + name.len()..];
    }
    replaced
}

/// Returns whether diff input bytes hold a NUL byte.
fn is_binary_diff_data(data: Option<&[u8]>) -> bool {
    data.is_some_and(|bytes| bytes.contains(&0))
}

/// Returns the `a/` or `b/` label of one diff side, or `/dev/null`.
fn diff_file_label(path: &str, data: Option<&[u8]>, template: &str) -> String {
    match data {
        Some(_) => build_templated_text(template, &[("{path}", path)]),
        None => keys::DEV_NULL_PATH.to_string(),
    }
}

/// Selects the previously managed files to compare, excluding host secrets.
pub fn old_files_for_diff(
    current_files: &BTreeMap<String, Vec<u8>>,
    new_paths: Option<&HashSet<String>>,
) -> BTreeMap<String, Vec<u8>> {
    let mut current = current_files.clone();
    let manifest_data = current.remove(keys::MANAGED_MANIFEST_FILENAME);
    current.remove(keys::OUTPUT_WORKLOAD_ENV_FILENAME);
    current.retain(|path, _| !path.starts_with(keys::STAGE_PREFIX));
    match manifest_data {
        None => match new_paths {
            None => current,
            Some(paths) => current
                .into_iter()
                .filter(|(path, _)| paths.contains(path))
                .collect(),
        },
        Some(manifest) => old_files_from_manifest(&manifest, &current),
    }
}

/// Selects manifest-listed files still present in the current set.
fn old_files_from_manifest(
    manifest_data: &[u8],
    current: &BTreeMap<String, Vec<u8>>,
) -> BTreeMap<String, Vec<u8>> {
    let text = String::from_utf8_lossy(manifest_data);
    let mut old_files = BTreeMap::new();
    for raw_line in
        text.split(|character: char| keys::CHANGED_PATH_LINE_BREAKS.contains(&character))
    {
        let path = raw_line.trim_matches(|character: char| {
            character.is_whitespace() || keys::CHANGED_PATH_LINE_BREAKS.contains(&character)
        });
        if path.is_empty() {
            continue;
        }
        if let Some(data) = current.get(path) {
            old_files.insert(path.to_string(), data.clone());
        }
    }
    old_files
}
