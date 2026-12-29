//! Shared text, template, whitespace, repr and OS error helpers.

use crate::constant as keys;
use std::path::{Component, Path, PathBuf};

/// Applies named replacements to a Python-style format template.
///
/// Replacement scans the template once, left to right: inserted values are
/// never rescanned, so a value containing placeholder text stays literal.
pub(crate) fn build_templated_text(template: &str, replacements: &[(&str, &str)]) -> String {
    let mut text = String::with_capacity(template.len());
    let mut position = 0;
    while position < template.len() {
        let rest = &template[position..];
        let matched = replacements
            .iter()
            .filter(|(placeholder, _)| !placeholder.is_empty() && rest.starts_with(placeholder))
            .max_by_key(|(placeholder, _)| placeholder.len());
        match matched {
            Some((placeholder, value)) => {
                text.push_str(value);
                position += placeholder.len();
            }
            None => {
                let character = rest.chars().next().expect("non-empty rest");
                text.push(character);
                position += character.len_utf8();
            }
        }
    }
    text
}

/// Returns whether one character is whitespace under Python `str.isspace`.
pub(crate) fn is_python_whitespace(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// Strips Python-whitespace characters from both ends of one text.
pub(crate) fn strip_python_whitespace(value: &str) -> &str {
    value.trim_matches(is_python_whitespace)
}

/// Strips Python-whitespace characters from the start of one text.
pub(crate) fn trim_start_python_whitespace(value: &str) -> &str {
    value.trim_start_matches(is_python_whitespace)
}

/// Strips Python-whitespace characters from the end of one text.
pub(crate) fn trim_end_python_whitespace(value: &str) -> &str {
    value.trim_end_matches(is_python_whitespace)
}

/// Returns the OS error text of one io error, without the Rust suffix.
pub(crate) fn get_strerror_text(error: &std::io::Error) -> String {
    let text = error.to_string();
    match text.rfind(keys::IO_OS_ERROR_TEXT_PREFIX) {
        Some(position) => text[..position].to_string(),
        None => text,
    }
}

/// Renders one string the way Python's repr() would.
pub(crate) fn build_python_string_repr(text: &str) -> String {
    // Python repr() picks double quotes when the value has a single
    // quote and no double quote; otherwise it single-quotes.
    let quote = match (text.contains('\''), text.contains('"')) {
        (true, false) => '"',
        _ => '\'',
    };
    let mut repr = String::new();
    repr.push(quote);
    for character in text.chars() {
        match character {
            '\\' => {
                repr.push('\\');
                repr.push('\\');
            }
            '\n' => repr.push_str(keys::BYTE_ESCAPE_NEWLINE),
            '\r' => repr.push_str(keys::BYTE_ESCAPE_CARRIAGE),
            '\t' => repr.push_str(keys::BYTE_ESCAPE_TAB),
            character if character == quote => {
                repr.push('\\');
                repr.push(character);
            }
            character if is_python_printable(character) => repr.push(character),
            character => append_python_escape(&mut repr, character),
        }
    }
    repr.push(quote);
    repr
}

/// Returns whether Python's `repr` prints one character literally.
fn is_python_printable(character: char) -> bool {
    let codepoint = character as u32;
    let is_nonprintable_range = keys::PYTHON_NONPRINTABLE_RANGES
        .iter()
        .any(|(start, end)| codepoint >= *start && codepoint <= *end);
    character == ' '
        || (!character.is_control() && !character.is_whitespace() && !is_nonprintable_range)
}

/// Appends one non-printable character in Python's escape form for its range.
fn append_python_escape(repr: &mut String, character: char) {
    let codepoint = character as u32;
    let escaped = match codepoint {
        value if value < keys::PYTHON_HEX_ESCAPE_LIMIT => {
            format!("{}{:02x}", keys::BYTE_ESCAPE_HEX_PREFIX, value)
        }
        value if value < keys::PYTHON_UNICODE_ESCAPE_LIMIT => {
            format!("{}{:04x}", keys::BYTE_ESCAPE_UNICODE_PREFIX, value)
        }
        value => format!("{}{:08x}", keys::BYTE_ESCAPE_LONG_UNICODE_PREFIX, value),
    };
    repr.push_str(&escaped);
}

/// Returns the `pathlib.Path` spelling of one CLI path for display.
///
/// Rebuilding from components drops `.` segments and trailing separators,
/// matching what Python prints for the same command-line paths.
pub fn get_normalized_display_path(path: &Path) -> String {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::RootDir => normalized.push(keys::PATH_SEPARATOR),
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::ParentDir => normalized.push(Component::ParentDir.as_os_str()),
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        keys::DOT.to_string()
    } else {
        normalized.display().to_string()
    }
}
