//! Pure unified-diff helpers for comparing rendered and live file sets.
//!
//! Ported from otti-platform `platform/apply/apply.py`
//! (`decode_text_lines`, `unified_file_diff`, `old_files_for_diff`,
//! Apache-2.0): same diff text, same selection, same exclusions. The
//! SSH bundle transport around them stays with the apply milestone.
//!
//! The matcher below ports CPython's `difflib.SequenceMatcher` with no
//! junk heuristic (`isjunk=None`), including its autojunk popularity
//! rule, so hunk boundaries stay byte-identical to Python's.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::constant as keys;
use crate::render_emitters::build_templated_text;

/// Decodes file bytes for diffing, keeping each line's ending.
pub fn decode_text_lines(data: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(data);
    split_python_lines(&text)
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
    unified_diff_text(&old_lines, &new_lines, &from_file, &to_file)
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
        match (first_at, second_at) {
            (None, None) => {
                replaced.push_str(rest);
                break;
            }
            (Some(at), None) => {
                replaced.push_str(&rest[..at]);
                replaced.push_str(first_value);
                rest = &rest[at + first_name.len()..];
            }
            (Some(at), Some(other)) if at <= other => {
                replaced.push_str(&rest[..at]);
                replaced.push_str(first_value);
                rest = &rest[at + first_name.len()..];
            }
            (_, Some(at)) => {
                replaced.push_str(&rest[..at]);
                replaced.push_str(second_value);
                rest = &rest[at + second_name.len()..];
            }
        }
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

/// Returns the unified diff text of two line lists.
fn unified_diff_text(
    old_lines: &[String],
    new_lines: &[String],
    from_file: &str,
    to_file: &str,
) -> String {
    let matcher = SequenceMatcher::new(old_lines, new_lines);
    let groups = matcher.grouped_opcodes(keys::UNIFIED_DIFF_CONTEXT_LINES);
    let mut text = String::new();
    let mut started = false;
    for group in &groups {
        if !started {
            text.push_str(&build_templated_text(
                keys::DIFF_HEADER_FROM_FORMAT,
                &[("{from_file}", from_file)],
            ));
            text.push_str(&build_templated_text(
                keys::DIFF_HEADER_TO_FORMAT,
                &[("{to_file}", to_file)],
            ));
            started = true;
        }
        text.push_str(&diff_hunk_header(group));
        for opcode in group {
            push_diff_opcode_lines(&mut text, old_lines, new_lines, opcode);
        }
    }
    text
}

/// Returns the `@@ -a +b @@` header line of one opcode group.
fn diff_hunk_header(group: &[DiffOpcode]) -> String {
    let first = &group[0];
    let last = &group[group.len() - 1];
    build_templated_text(
        keys::DIFF_HUNK_HEADER_FORMAT,
        &[
            ("{a_range}", &format_diff_range(first.i1, last.i2)),
            ("{b_range}", &format_diff_range(first.j1, last.j2)),
        ],
    )
}

/// Formats one unified range the way Python `_format_range_unified` does.
fn format_diff_range(start: usize, stop: usize) -> String {
    let beginning = start + 1;
    let length = stop - start;
    if length == 1 {
        return beginning.to_string();
    }
    let shown = if length == 0 {
        beginning - 1
    } else {
        beginning
    };
    format!("{}{}{}", shown, keys::VIA_SEPARATOR, length)
}

/// Appends the prefixed lines of one opcode to a diff text.
fn push_diff_opcode_lines(
    text: &mut String,
    old_lines: &[String],
    new_lines: &[String],
    opcode: &DiffOpcode,
) {
    match opcode.tag {
        DiffTag::Equal => {
            push_prefixed_lines(
                text,
                &old_lines[opcode.i1..opcode.i2],
                keys::DIFF_LINE_PREFIX_SPACE,
            );
        }
        DiffTag::Delete => {
            push_prefixed_lines(text, &old_lines[opcode.i1..opcode.i2], keys::NEGATIVE_SIGN);
        }
        DiffTag::Insert => {
            push_prefixed_lines(text, &new_lines[opcode.j1..opcode.j2], keys::POSITIVE_SIGN);
        }
        DiffTag::Replace => {
            push_prefixed_lines(text, &old_lines[opcode.i1..opcode.i2], keys::NEGATIVE_SIGN);
            push_prefixed_lines(text, &new_lines[opcode.j1..opcode.j2], keys::POSITIVE_SIGN);
        }
    }
}

/// Appends lines behind one diff prefix, endings untouched.
fn push_prefixed_lines(text: &mut String, lines: &[String], prefix: &str) {
    for line in lines {
        text.push_str(prefix);
        text.push_str(line);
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

/// One opcode kind of a line comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffTag {
    /// Lines present on both sides.
    Equal,
    /// Lines replaced by different lines.
    Replace,
    /// Lines only on the old side.
    Delete,
    /// Lines only on the new side.
    Insert,
}

/// One opcode of a line comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DiffOpcode {
    /// The opcode kind.
    tag: DiffTag,
    /// First old line of the span.
    i1: usize,
    /// One past the last old line of the span.
    i2: usize,
    /// First new line of the span.
    j1: usize,
    /// One past the last new line of the span.
    j2: usize,
}

/// CPython `difflib.SequenceMatcher` (no junk heuristic) over two line lists.
struct SequenceMatcher<'a> {
    /// Old lines.
    a: &'a [String],
    /// New lines.
    b: &'a [String],
    /// New-line positions by line, popular lines excluded.
    b2j: HashMap<String, Vec<usize>>,
}

impl<'a> SequenceMatcher<'a> {
    /// Builds a matcher, chaining new lines and dropping popular ones.
    fn new(a: &'a [String], b: &'a [String]) -> Self {
        let popular = popular_diff_lines(b);
        let mut b2j: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, line) in b.iter().enumerate() {
            if !popular.contains(line) {
                b2j.entry(line.clone()).or_default().push(index);
            }
        }
        SequenceMatcher { a, b, b2j }
    }

    /// Returns the longest matching block inside one window.
    fn find_longest_match(
        &self,
        alo: usize,
        ahi: usize,
        blo: usize,
        bhi: usize,
    ) -> (usize, usize, usize) {
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for i in alo..ahi {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = self.b2j.get(&self.a[i]) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let size = if j == 0 {
                        1
                    } else {
                        j2len.get(&(j - 1)).copied().unwrap_or(0) + 1
                    };
                    newj2len.insert(j, size);
                    if size > bestsize {
                        besti = i + 1 - size;
                        bestj = j + 1 - size;
                        bestsize = size;
                    }
                }
            }
            j2len = newj2len;
        }
        while besti > alo && bestj > blo && self.a[besti - 1] == self.b[bestj - 1] {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi
            && bestj + bestsize < bhi
            && self.a[besti + bestsize] == self.b[bestj + bestsize]
        {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    }

    /// Returns the matching blocks, collapsed and sentinel-terminated.
    fn matching_blocks(&self) -> Vec<(usize, usize, usize)> {
        let mut blocks = Vec::new();
        let mut stack = vec![(0, self.a.len(), 0, self.b.len())];
        while let Some((alo, ahi, blo, bhi)) = stack.pop() {
            let (i, j, k) = self.find_longest_match(alo, ahi, blo, bhi);
            if k > 0 {
                blocks.push((i, j, k));
                if alo < i && blo < j {
                    stack.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    stack.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        blocks.sort_unstable();
        collapse_matching_blocks(blocks, self.a.len(), self.b.len())
    }

    /// Returns the opcodes of the whole comparison.
    fn opcodes(&self) -> Vec<DiffOpcode> {
        opcodes_from_blocks(&self.matching_blocks())
    }

    /// Returns opcodes grouped for unified output with `context` lines kept.
    fn grouped_opcodes(&self, context: usize) -> Vec<Vec<DiffOpcode>> {
        let mut codes = self.opcodes();
        if codes.is_empty() {
            codes.push(DiffOpcode {
                tag: DiffTag::Equal,
                i1: 0,
                i2: 1,
                j1: 0,
                j2: 1,
            });
        }
        trim_first_equal_opcode(&mut codes, context);
        trim_last_equal_opcode(&mut codes, context);
        group_diff_opcodes(codes, context)
    }
}

/// Returns the popular new lines CPython's autojunk rule excludes.
fn popular_diff_lines(b: &[String]) -> HashSet<String> {
    let mut popular = HashSet::new();
    if b.len() < keys::DIFF_AUTOJUNK_MINIMUM_LENGTH {
        return popular;
    }
    let mut counts: HashMap<&String, usize> = HashMap::new();
    for line in b {
        *counts.entry(line).or_default() += 1;
    }
    let threshold = b.len() / keys::DIFF_AUTOJUNK_DIVISOR + 1;
    for (line, count) in counts {
        if count > threshold {
            popular.insert(line.clone());
        }
    }
    popular
}

/// Collapses adjacent matching blocks and appends the end sentinel.
fn collapse_matching_blocks(
    blocks: Vec<(usize, usize, usize)>,
    a_len: usize,
    b_len: usize,
) -> Vec<(usize, usize, usize)> {
    let mut collapsed = Vec::new();
    let (mut ci, mut cj, mut ck) = (0, 0, 0);
    for (i, j, k) in blocks {
        if ci + ck == i && cj + ck == j {
            ck += k;
        } else {
            if ck > 0 {
                collapsed.push((ci, cj, ck));
            }
            ci = i;
            cj = j;
            ck = k;
        }
    }
    if ck > 0 {
        collapsed.push((ci, cj, ck));
    }
    collapsed.push((a_len, b_len, 0));
    collapsed
}

/// Derives opcodes from matching blocks, sentinel included.
fn opcodes_from_blocks(blocks: &[(usize, usize, usize)]) -> Vec<DiffOpcode> {
    let mut opcodes = Vec::new();
    let (mut ai, mut bi) = (0, 0);
    for &(i, j, k) in blocks {
        let tag = match (ai < i, bi < j) {
            (true, true) => Some(DiffTag::Replace),
            (true, false) => Some(DiffTag::Delete),
            (false, true) => Some(DiffTag::Insert),
            (false, false) => None,
        };
        if let Some(tag) = tag {
            opcodes.push(DiffOpcode {
                tag,
                i1: ai,
                i2: i,
                j1: bi,
                j2: j,
            });
        }
        ai = i + k;
        bi = j + k;
        if k > 0 {
            opcodes.push(DiffOpcode {
                tag: DiffTag::Equal,
                i1: i,
                i2: ai,
                j1: j,
                j2: bi,
            });
        }
    }
    opcodes
}

/// Trims the leading equal opcode down to its last `context` lines.
fn trim_first_equal_opcode(codes: &mut [DiffOpcode], context: usize) {
    if let Some(first) = codes
        .first_mut()
        .filter(|first| first.tag == DiffTag::Equal)
    {
        first.i1 = first.i1.max(first.i2.saturating_sub(context));
        first.j1 = first.j1.max(first.j2.saturating_sub(context));
    }
}

/// Trims the trailing equal opcode down to its first `context` lines.
fn trim_last_equal_opcode(codes: &mut [DiffOpcode], context: usize) {
    if let Some(last) = codes.last_mut().filter(|last| last.tag == DiffTag::Equal) {
        last.i2 = last.i2.min(last.i1 + context);
        last.j2 = last.j2.min(last.j1 + context);
    }
}

/// Groups opcodes into hunks, splitting long equal runs in the middle.
fn group_diff_opcodes(codes: Vec<DiffOpcode>, context: usize) -> Vec<Vec<DiffOpcode>> {
    let mut groups = Vec::new();
    let mut group: Vec<DiffOpcode> = Vec::new();
    for mut opcode in codes {
        if opcode.tag == DiffTag::Equal && opcode.i2 - opcode.i1 > 2 * context {
            let head = DiffOpcode {
                tag: DiffTag::Equal,
                i1: opcode.i1,
                i2: (opcode.i1 + context).min(opcode.i2),
                j1: opcode.j1,
                j2: (opcode.j1 + context).min(opcode.j2),
            };
            group.push(head);
            groups.push(std::mem::take(&mut group));
            opcode.i1 = opcode.i1.max(opcode.i2.saturating_sub(context));
            opcode.j1 = opcode.j1.max(opcode.j2.saturating_sub(context));
        }
        group.push(opcode);
    }
    let lone_equal = group.len() == 1 && group[0].tag == DiffTag::Equal;
    if !group.is_empty() && !lone_equal {
        groups.push(group);
    }
    groups
}
