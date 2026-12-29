//! Rendered output collection and safe output writing.

use crate::constant as keys;
use crate::error::OutputError;
use crate::text::build_templated_text;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// Rendered artifacts keyed by repository-relative output path.
pub type RenderedOutputs = BTreeMap<String, String>;

/// Merges emitter outputs, rejecting duplicate output paths.
pub fn add_outputs(
    outputs: &mut RenderedOutputs,
    additions: &RenderedOutputs,
) -> Result<(), OutputError> {
    let duplicates: Vec<&String> = additions
        .keys()
        .filter(|path| outputs.contains_key(path.as_str()))
        .collect();
    if let Some(duplicate) = duplicates.first() {
        return Err(OutputError::new(build_templated_text(
            keys::DUPLICATE_EMITTER_OUTPUT_MESSAGE,
            &[("{}", duplicate.as_str())],
        )));
    }
    outputs.extend(
        additions
            .iter()
            .map(|(path, text)| (path.clone(), text.clone())),
    );
    Ok(())
}

/// Returns one path as display text for an output error message.
fn path_text(path: &Path) -> String {
    path.display().to_string()
}

/// Fails with one templated output path message.
fn fail_output_path(message: &str, path: &Path) -> OutputError {
    OutputError::new(build_templated_text(
        message,
        &[("{path}", &path_text(path))],
    ))
}

/// Fails with one templated output path and error message.
fn fail_output_path_error(message: &str, path: &Path, error: &str) -> OutputError {
    OutputError::new(build_templated_text(
        message,
        &[("{path}", &path_text(path)), ("{error}", error)],
    ))
}

/// Checks the output directory itself before any file is written.
fn check_output_directory(
    outputs: &RenderedOutputs,
    out_directory: &Path,
) -> Result<(), OutputError> {
    if out_directory.is_symlink() {
        return Err(fail_output_path(
            keys::OUTPUT_PATH_SYMLINK_MESSAGE,
            out_directory,
        ));
    }
    if !out_directory.exists() {
        match std::fs::create_dir_all(out_directory) {
            Ok(()) => {}
            Err(error) => {
                return Err(fail_output_path_error(
                    keys::CANNOT_CREATE_OUTPUT_DIRECTORY_MESSAGE,
                    out_directory,
                    &error.to_string(),
                ));
            }
        }
        return Ok(());
    }
    if !out_directory.is_dir() {
        return Err(fail_output_path(
            keys::OUTPUT_PATH_NOT_DIRECTORY_MESSAGE,
            out_directory,
        ));
    }
    for relative_path in outputs.keys() {
        check_output_path_components(out_directory, relative_path)?;
    }
    let mut entries = match std::fs::read_dir(out_directory) {
        Ok(entries) => entries,
        Err(error) => {
            return Err(fail_output_path_error(
                keys::PATH_ERROR_MESSAGE,
                out_directory,
                &error.to_string(),
            ));
        }
    };
    if entries.next().is_some() {
        return Err(fail_output_path(
            keys::OUTPUT_DIRECTORY_NOT_EMPTY_MESSAGE,
            out_directory,
        ));
    }
    Ok(())
}

/// Checks every existing component of one output path for symlinks.
fn check_output_path_components(
    out_directory: &Path,
    relative_path: &str,
) -> Result<(), OutputError> {
    let mut candidate = out_directory.to_path_buf();
    for component in Path::new(relative_path).components() {
        if component == Component::CurDir {
            continue;
        }
        candidate.push(component);
        if candidate.is_symlink() {
            return Err(fail_output_path(
                keys::OUTPUT_PATH_SYMLINK_MESSAGE,
                &candidate,
            ));
        }
    }
    Ok(())
}

/// Creates the parent directories of one output path, refusing symlinks.
fn ensure_output_parents(out_directory: &Path, relative_path: &Path) -> Result<(), OutputError> {
    let mut parent = out_directory.to_path_buf();
    let parent_relative = relative_path.parent().unwrap_or(Path::new(""));
    for component in parent_relative.components() {
        if component == Component::CurDir {
            continue;
        }
        parent.push(component);
        if parent.is_symlink() {
            return Err(fail_output_path(
                keys::REFUSING_SYMLINK_WRITE_MESSAGE,
                &parent,
            ));
        }
        match parent.exists() {
            true if !parent.is_dir() => {
                return Err(fail_output_path(
                    keys::OUTPUT_PATH_NOT_DIRECTORY_MESSAGE,
                    &parent,
                ));
            }
            true => {}
            false => {
                if let Err(error) = std::fs::create_dir(&parent) {
                    return Err(fail_output_path_error(
                        keys::CANNOT_CREATE_DIRECTORY_MESSAGE,
                        &parent,
                        &error.to_string(),
                    ));
                }
            }
        }
        if parent.is_symlink() || !parent.is_dir() {
            return Err(fail_output_path(
                keys::OUTPUT_PATH_NOT_DIRECTORY_MESSAGE,
                &parent,
            ));
        }
    }
    Ok(())
}

/// Returns whether one relative output path is unsafe to write.
fn is_invalid_output_path(relative_path: &Path) -> bool {
    let mut has_normal = false;
    for component in relative_path.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    !has_normal
}

/// Returns the Python-normalized form of one relative output path.
///
/// Mirrors `pathlib.Path`: `.` segments and trailing separators vanish,
/// leaving only the normal components Python would join and open.
fn get_normalized_relative_path(relative_path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in relative_path.components() {
        if let Component::Normal(part) = component {
            normalized.push(part);
        }
    }
    normalized
}

/// Returns the `pathlib.Path` normalization of the output directory.
///
/// Rebuilding from components drops trailing separators, which would
/// otherwise make `is_symlink` dereference a link instead of seeing it.
fn normalize_output_directory(path: &Path) -> PathBuf {
    let normalized: PathBuf = path
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect();
    if normalized.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        normalized
    }
}

/// Writes one rendered output file without overwriting anything.
fn write_one_output(
    out_directory: &Path,
    relative_path: &str,
    text: &str,
) -> Result<(), OutputError> {
    let relative = Path::new(relative_path);
    if is_invalid_output_path(relative) {
        return Err(OutputError::new(build_templated_text(
            keys::INVALID_OUTPUT_PATH_MESSAGE,
            &[
                ("{path}", &path_text(out_directory)),
                ("{relative_path}", relative_path),
            ],
        )));
    }
    ensure_output_parents(out_directory, relative)?;
    let path = out_directory.join(get_normalized_relative_path(relative));
    if path.is_symlink() {
        return Err(fail_output_path(keys::OUTPUT_PATH_SYMLINK_MESSAGE, &path));
    }
    let mut stream = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(stream) => stream,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(fail_output_path(keys::OUTPUT_PATH_EXISTS_MESSAGE, &path));
        }
        Err(error) => {
            return Err(fail_output_path_error(
                keys::CANNOT_WRITE_OUTPUT_MESSAGE,
                &path,
                &error.to_string(),
            ));
        }
    };
    match stream.write_all(text.as_bytes()) {
        Ok(()) => Ok(()),
        Err(error) => Err(fail_output_path_error(
            keys::CANNOT_WRITE_OUTPUT_MESSAGE,
            &path,
            &error.to_string(),
        )),
    }
}

/// Writes rendered outputs into a new or empty non-symlink directory.
pub fn write_outputs(
    outputs: &RenderedOutputs,
    out_directory: &Path,
) -> Result<Vec<String>, OutputError> {
    let out_directory = normalize_output_directory(out_directory);
    check_output_directory(outputs, &out_directory)?;
    if out_directory.is_symlink() || !out_directory.is_dir() {
        return Err(fail_output_path(
            keys::OUTPUT_PATH_NOT_DIRECTORY_MESSAGE,
            &out_directory,
        ));
    }
    let mut written = Vec::new();
    for (relative_path, text) in outputs {
        write_one_output(&out_directory, relative_path, text)?;
        written.push(relative_path.clone());
    }
    Ok(written)
}
