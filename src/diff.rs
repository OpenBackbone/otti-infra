//! Pure unified-diff helpers for comparing rendered and live file sets.
//!
//! Ported from otti-platform `platform/apply/apply.py`
//! (`decode_text_lines`, `unified_file_diff`, `old_files_for_diff`,
//! Apache-2.0): same diff text, same selection, same exclusions. The
//! SSH bundle transport around them stays with the apply milestone.

use std::collections::{BTreeMap, HashSet};

/// Decodes file bytes for diffing, keeping each line's ending.
pub fn decode_text_lines(_data: &[u8]) -> Vec<String> {
    todo!()
}

/// Returns a unified diff for one added, removed or modified file.
pub fn unified_file_diff(
    _path: &str,
    _old_data: Option<&[u8]>,
    _new_data: Option<&[u8]>,
) -> String {
    todo!()
}

/// Selects the previously managed files to compare, excluding host secrets.
pub fn old_files_for_diff(
    _current_files: &BTreeMap<String, Vec<u8>>,
    _new_paths: Option<&HashSet<String>>,
) -> BTreeMap<String, Vec<u8>> {
    todo!()
}
