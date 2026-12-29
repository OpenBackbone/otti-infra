//! Append-only, hash-chained operation log and content-addressed artifacts.
//!
//! The auditable state record of the service: one JSON line per operation,
//! each entry hashing the previous entry, plus content addressed by its
//! SHA-256. Hashes only — secrets never enter either store.

use crate::apply::get_strerror_text;
use crate::constant as keys;
use crate::error::OpLogError;
use crate::render_emitters::build_templated_text;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// One operation to append to the log, before sequencing and hashing.
#[derive(Debug, Clone, PartialEq)]
pub struct OpLogRecord {
    /// Operation time as an RFC 3339 timestamp supplied by the caller.
    pub timestamp: String,
    /// Actor that requested the operation.
    pub actor: String,
    /// Operation name, such as `apply` or `teardown`.
    pub operation: String,
    /// Plan the operation executed, when it came from an apply plan.
    pub plan_id: Option<String>,
    /// Git reference the operation ran against, when any.
    pub reference: Option<String>,
    /// Outcome of the operation, such as `accepted` or `succeeded`.
    pub result: String,
    /// Free-form operation detail.
    ///
    /// The caller must store only hashes, names and labels here: the log
    /// persists this value verbatim and cannot detect a secret the caller
    /// puts in it, so enforcing hashes-only is the caller's duty (the
    /// serve layer builds details from target labels and content
    /// addresses only).
    pub detail: Value,
}

/// One sequenced, hash-chained entry of the operation log.
#[derive(Debug, Clone, PartialEq)]
pub struct OpLogEntry {
    /// Position of the entry in the log, starting at 1.
    pub sequence: u64,
    /// Hash of the previous entry, or of the empty string for the first.
    pub previous_hash: String,
    /// Hash of this entry, covering the record and the chain position.
    pub hash: String,
    /// The operation record this entry sequenced.
    pub record: OpLogRecord,
}

/// Last verified tail of the log and the file stamp it was verified at.
#[derive(Debug)]
struct OpLogTail {
    /// Byte length of the verified log file.
    length: u64,
    /// Modification time of the verified log file, when available.
    modified: Option<SystemTime>,
    /// Sequence number of the last verified entry.
    sequence: u64,
    /// Hash of the last verified entry.
    hash: String,
}

/// The operation log file and the chain it appends to.
///
/// One service process owns the log: appends are serialized through an
/// internal lock so concurrent callers cannot both extend the same tail
/// entry. Cross-process writers are not supported, and the lock covers
/// one instance only: construct exactly one `OpLog` per log path and
/// share that instance (the serve state owns the single instance), never
/// independent instances for the same path.
#[derive(Debug)]
pub struct OpLog {
    /// Path of the JSON-lines log file.
    pub path: PathBuf,
    /// Serializes appends and caches the last verified chain tail.
    lock: std::sync::Mutex<Option<OpLogTail>>,
}

impl OpLog {
    /// Opens the log at one path; the file is created on first append.
    ///
    /// Construct exactly one instance per path and share it: separate
    /// instances for one path are not serialized against each other.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: std::sync::Mutex::new(None),
        }
    }

    /// Appends one record, sequencing and chaining it onto the last entry.
    ///
    /// Fails closed when the existing log cannot be read or its chain does
    /// not verify, so a tampered log is never extended. The verified tail
    /// is cached by file stamp, so steady appends only write the new line
    /// while an externally changed log is read and verified again.
    pub fn append(&self, record: &OpLogRecord) -> Result<OpLogEntry, OpLogError> {
        let mut cache = self.lock_log();
        ensure_parent_directory(&self.path)?;
        let stamp = get_file_stamp(&self.path)?;
        let cached_tail = match (stamp, cache.as_ref()) {
            (Some((length, modified)), Some(tail))
                if tail.length == length && tail.modified == modified =>
            {
                Some((tail.sequence, tail.hash.clone()))
            }
            _ => None,
        };
        let (sequence, previous_hash) = match cached_tail {
            Some((last_sequence, last_hash)) => (last_sequence + 1, last_hash),
            None => {
                let entries = read_entries_from_path(&self.path)?;
                verify_entries(&self.path.display().to_string(), &entries)?;
                match entries.last() {
                    Some(last) => (last.sequence + 1, last.hash.clone()),
                    None => (1, keys::OP_LOG_FIRST_PREVIOUS_HASH.to_string()),
                }
            }
        };
        let hash = build_entry_hash(sequence, &previous_hash, record)?;
        let entry = OpLogEntry {
            sequence,
            previous_hash: previous_hash.clone(),
            hash: hash.clone(),
            record: record.clone(),
        };
        let line = serialize_entry_value(&build_entry_value(
            sequence,
            &previous_hash,
            Some(&hash),
            record,
        ))?;
        write_entry_line(&self.path, &line)?;
        *cache = match get_file_stamp(&self.path) {
            Ok(Some((length, modified))) => Some(OpLogTail {
                length,
                modified,
                sequence,
                hash,
            }),
            _ => None,
        };
        Ok(entry)
    }

    /// Reads every entry of the log in sequence order.
    pub fn read_entries(&self) -> Result<Vec<OpLogEntry>, OpLogError> {
        let _guard = self.lock_log();
        read_entries_from_path(&self.path)
    }

    /// Verifies the sequence numbers and hash chain of the whole log.
    pub fn verify_chain(&self) -> Result<(), OpLogError> {
        let _guard = self.lock_log();
        let entries = read_entries_from_path(&self.path)?;
        verify_entries(&self.path.display().to_string(), &entries)
    }

    /// Locks the log for one read-verify-write operation.
    ///
    /// A poisoned lock still guards the log: the guarded operation only
    /// touches the file, so the guard is recovered instead of failing.
    fn lock_log(&self) -> std::sync::MutexGuard<'_, Option<OpLogTail>> {
        match self.lock.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// Returns the length and modification time of one existing log file.
///
/// A missing file reads as no stamp, matching an empty log.
fn get_file_stamp(path: &Path) -> Result<Option<(u64, Option<SystemTime>)>, OpLogError> {
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(Some((metadata.len(), metadata.modified().ok()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(build_path_error(keys::OP_LOG_READ_MESSAGE, path, &error)),
    }
}

/// Stores content under its SHA-256 address and returns the address.
///
/// Storing the same content twice returns the same address without
/// rewriting an intact artifact; a regular artifact whose bytes no longer
/// hash to its address is repaired atomically instead of failing forever.
pub fn build_content_address(directory: &Path, content: &[u8]) -> Result<String, OpLogError> {
    std::fs::create_dir_all(directory).map_err(|error| {
        build_path_error(keys::CANNOT_CREATE_DIRECTORY_MESSAGE, directory, &error)
    })?;
    let address = build_hex_digest(content);
    let path = get_content_address_path(directory, &address);
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => write_content_artifact(&mut file, path.as_path(), content, &address),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            repair_or_verify_content(&path, content, &address)
        }
        Err(error) => Err(build_path_error(
            keys::OP_LOG_CONTENT_WRITE_MESSAGE,
            &path,
            &error,
        )),
    }
}

/// Returns the path content with one address is (or would be) stored at.
pub fn get_content_address_path(directory: &Path, address: &str) -> PathBuf {
    directory.join(address)
}

/// Builds one io failure error naming its path and OS error text.
fn build_path_error(template: &str, path: &Path, error: &std::io::Error) -> OpLogError {
    OpLogError::new(build_templated_text(
        template,
        &[
            (keys::PATH_PLACEHOLDER, &path.display().to_string()),
            (keys::ERROR_PLACEHOLDER, &get_strerror_text(error)),
        ],
    ))
}

/// Returns the lowercase hex SHA-256 digest of one byte string.
pub(crate) fn build_hex_digest(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{:02x}", byte));
    }
    hex
}

/// Builds the JSON value of one entry, with its hash when one is given.
///
/// The hash covers this value without the hash field, so verification
/// rebuilds the same value from the parsed entry.
fn build_entry_value(
    sequence: u64,
    previous_hash: &str,
    hash: Option<&str>,
    record: &OpLogRecord,
) -> Value {
    let mut object = Map::new();
    object.insert(
        keys::OP_LOG_SEQUENCE_KEY.to_string(),
        Value::Number(sequence.into()),
    );
    object.insert(
        keys::OP_LOG_PREVIOUS_HASH_KEY.to_string(),
        Value::String(previous_hash.to_string()),
    );
    if let Some(hash) = hash {
        object.insert(
            keys::OP_LOG_HASH_KEY.to_string(),
            Value::String(hash.to_string()),
        );
    }
    object.insert(
        keys::OP_LOG_TIMESTAMP_KEY.to_string(),
        Value::String(record.timestamp.clone()),
    );
    object.insert(
        keys::ACTOR_KEY.to_string(),
        Value::String(record.actor.clone()),
    );
    object.insert(
        keys::OP_LOG_OPERATION_KEY.to_string(),
        Value::String(record.operation.clone()),
    );
    object.insert(
        keys::OP_LOG_PLAN_ID_KEY.to_string(),
        build_optional_string_value(record.plan_id.as_deref()),
    );
    object.insert(
        keys::OP_LOG_REFERENCE_KEY.to_string(),
        build_optional_string_value(record.reference.as_deref()),
    );
    object.insert(
        keys::OP_LOG_RESULT_KEY.to_string(),
        Value::String(record.result.clone()),
    );
    object.insert(keys::DETAIL_KEY.to_string(), record.detail.clone());
    Value::Object(object)
}

/// Builds the JSON value of one optional string field.
fn build_optional_string_value(value: Option<&str>) -> Value {
    match value {
        Some(value) => Value::String(value.to_string()),
        None => Value::Null,
    }
}

/// Returns the hash of one entry payload: sequence, link and record.
fn build_entry_hash(
    sequence: u64,
    previous_hash: &str,
    record: &OpLogRecord,
) -> Result<String, OpLogError> {
    let payload = serialize_entry_value(&build_entry_value(sequence, previous_hash, None, record))?;
    Ok(build_hex_digest(payload.as_bytes()))
}

/// Serializes one entry value to its compact JSON line text.
fn serialize_entry_value(value: &Value) -> Result<String, OpLogError> {
    serde_json::to_string(value).map_err(|error| {
        OpLogError::new(build_templated_text(
            keys::OP_LOG_SERIALIZE_MESSAGE,
            &[(keys::ERROR_PLACEHOLDER, &error.to_string())],
        ))
    })
}

/// Appends one serialized entry line to the log file.
fn write_entry_line(path: &Path, line: &str) -> Result<(), OpLogError> {
    let write_error =
        |error: std::io::Error| build_path_error(keys::OP_LOG_WRITE_MESSAGE, path, &error);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(write_error)?;
    let text = format!("{}{}", line, keys::LINE_ENDING);
    file.write_all(text.as_bytes()).map_err(write_error)?;
    file.flush().map_err(write_error)
}

/// Creates the parent directory of the log file when it has one.
fn ensure_parent_directory(path: &Path) -> Result<(), OpLogError> {
    let parent = match path.parent() {
        Some(parent) => parent,
        None => return Ok(()),
    };
    match parent.as_os_str().is_empty() {
        true => Ok(()),
        false => std::fs::create_dir_all(parent).map_err(|error| {
            build_path_error(keys::CANNOT_CREATE_DIRECTORY_MESSAGE, parent, &error)
        }),
    }
}

/// Reads and parses every entry of the log file at one path.
///
/// A missing log file reads as an empty log; blank lines are skipped.
fn read_entries_from_path(path: &Path) -> Result<Vec<OpLogEntry>, OpLogError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(build_path_error(keys::OP_LOG_READ_MESSAGE, path, &error)),
    };
    match text.is_empty() || text.ends_with(keys::LINE_ENDING) {
        true => {}
        false => {
            let line_number = text.lines().count();
            return Err(build_invalid_line_error(
                path,
                line_number,
                keys::OP_LOG_UNTERMINATED_LINE_MESSAGE,
            ));
        }
    }
    let mut entries = Vec::new();
    for (index, line) in text.lines().enumerate() {
        match line.is_empty() {
            true => {}
            false => entries.push(parse_entry_line(path, index + 1, line)?),
        }
    }
    Ok(entries)
}

/// Builds the error of one unparsable op log line.
fn build_invalid_line_error(path: &Path, line_number: usize, message: &str) -> OpLogError {
    OpLogError::new(build_templated_text(
        keys::OP_LOG_INVALID_LINE_MESSAGE,
        &[
            (keys::PATH_PLACEHOLDER, &path.display().to_string()),
            (keys::JSON_ERROR_LINE_PLACEHOLDER, &line_number.to_string()),
            (keys::ERROR_PLACEHOLDER, message),
        ],
    ))
}

/// Parses one JSON-lines entry, naming its file line in any failure.
fn parse_entry_line(path: &Path, line_number: usize, line: &str) -> Result<OpLogEntry, OpLogError> {
    let invalid_line = |message: String| build_invalid_line_error(path, line_number, &message);
    let value: Value =
        serde_json::from_str(line).map_err(|error| invalid_line(error.to_string()))?;
    parse_entry_value(&value).map_err(|error| invalid_line(error.0))
}

/// Parses one entry from its JSON value, requiring every record field.
fn parse_entry_value(value: &Value) -> Result<OpLogEntry, OpLogError> {
    let object = match value.as_object() {
        Some(object) => object,
        None => return Err(OpLogError::new(keys::OP_LOG_NOT_OBJECT_MESSAGE)),
    };
    verify_entry_fields(object)?;
    let sequence = match object.get(keys::OP_LOG_SEQUENCE_KEY) {
        Some(Value::Number(number)) => match number.as_u64() {
            Some(sequence) => sequence,
            None => return Err(build_invalid_field_error(keys::OP_LOG_SEQUENCE_KEY)),
        },
        _ => return Err(build_invalid_field_error(keys::OP_LOG_SEQUENCE_KEY)),
    };
    let record = OpLogRecord {
        timestamp: parse_required_string_field(object, keys::OP_LOG_TIMESTAMP_KEY)?,
        actor: parse_required_string_field(object, keys::ACTOR_KEY)?,
        operation: parse_required_string_field(object, keys::OP_LOG_OPERATION_KEY)?,
        plan_id: parse_optional_string_field(object, keys::OP_LOG_PLAN_ID_KEY)?,
        reference: parse_optional_string_field(object, keys::OP_LOG_REFERENCE_KEY)?,
        result: parse_required_string_field(object, keys::OP_LOG_RESULT_KEY)?,
        detail: match object.get(keys::DETAIL_KEY) {
            Some(detail) => detail.clone(),
            None => return Err(build_invalid_field_error(keys::DETAIL_KEY)),
        },
    };
    Ok(OpLogEntry {
        sequence,
        previous_hash: parse_required_string_field(object, keys::OP_LOG_PREVIOUS_HASH_KEY)?,
        hash: parse_required_string_field(object, keys::OP_LOG_HASH_KEY)?,
        record,
    })
}

/// Builds the error of one missing or mistyped entry field.
fn build_invalid_field_error(field: &str) -> OpLogError {
    OpLogError::new(build_templated_text(
        keys::OP_LOG_INVALID_FIELD_MESSAGE,
        &[(keys::FIELD_PLACEHOLDER, field)],
    ))
}

/// Rejects entry fields outside the accepted entry schema.
fn verify_entry_fields(object: &Map<String, Value>) -> Result<(), OpLogError> {
    for field in object.keys() {
        match keys::OP_LOG_ENTRY_FIELDS.contains(&field.as_str()) {
            true => {}
            false => {
                return Err(OpLogError::new(build_templated_text(
                    keys::OP_LOG_UNKNOWN_FIELD_MESSAGE,
                    &[(keys::FIELD_PLACEHOLDER, field)],
                )));
            }
        }
    }
    Ok(())
}

/// Returns one required string field of an entry object.
fn parse_required_string_field(
    object: &Map<String, Value>,
    key: &str,
) -> Result<String, OpLogError> {
    match object.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(build_invalid_field_error(key)),
    }
}

/// Returns one optional string field of an entry object.
///
/// The field must be present: a string reads as some, null as none, and
/// any other type (or a missing field) is invalid.
fn parse_optional_string_field(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, OpLogError> {
    match object.get(key) {
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(Value::Null) => Ok(None),
        _ => Err(build_invalid_field_error(key)),
    }
}

/// Verifies sequence order, previous-hash links and entry hashes.
fn verify_entries(path: &str, entries: &[OpLogEntry]) -> Result<(), OpLogError> {
    let mut expected_previous_hash = keys::OP_LOG_FIRST_PREVIOUS_HASH.to_string();
    for (expected_sequence, entry) in (1_u64..).zip(entries.iter()) {
        verify_entry(path, entry, expected_sequence, &expected_previous_hash)?;
        expected_previous_hash = entry.hash.clone();
    }
    Ok(())
}

/// Verifies one entry against its expected sequence and previous hash.
fn verify_entry(
    path: &str,
    entry: &OpLogEntry,
    expected_sequence: u64,
    expected_previous_hash: &str,
) -> Result<(), OpLogError> {
    match entry.sequence == expected_sequence {
        true => {}
        false => {
            return Err(build_sequence_mismatch_error(
                path,
                expected_sequence,
                entry.sequence,
            ));
        }
    }
    match entry.previous_hash == expected_previous_hash {
        true => {}
        false => {
            return Err(build_link_mismatch_error(
                keys::OP_LOG_PREVIOUS_HASH_MISMATCH_MESSAGE,
                path,
                entry.sequence,
            ));
        }
    }
    let computed_hash = build_entry_hash(entry.sequence, &entry.previous_hash, &entry.record)?;
    match computed_hash == entry.hash {
        true => Ok(()),
        false => Err(build_link_mismatch_error(
            keys::OP_LOG_HASH_MISMATCH_MESSAGE,
            path,
            entry.sequence,
        )),
    }
}

/// Builds the error of a non-consecutive op log sequence.
fn build_sequence_mismatch_error(path: &str, expected: u64, actual: u64) -> OpLogError {
    OpLogError::new(build_templated_text(
        keys::OP_LOG_SEQUENCE_MISMATCH_MESSAGE,
        &[
            (keys::PATH_PLACEHOLDER, path),
            (keys::EXPECTED_PLACEHOLDER, &expected.to_string()),
            (keys::ACTUAL_PLACEHOLDER, &actual.to_string()),
        ],
    ))
}

/// Builds the error of one entry failing its chain link check.
fn build_link_mismatch_error(template: &str, path: &str, sequence: u64) -> OpLogError {
    OpLogError::new(build_templated_text(
        template,
        &[
            (keys::PATH_PLACEHOLDER, path),
            (keys::SEQUENCE_PLACEHOLDER, &sequence.to_string()),
        ],
    ))
}

/// Returns the address when the stored artifact still hashes to it.
fn verify_stored_content(path: &Path, address: &str) -> Result<String, OpLogError> {
    let stored = std::fs::read(path)
        .map_err(|error| build_path_error(keys::OP_LOG_CONTENT_READ_MESSAGE, path, &error))?;
    match build_hex_digest(&stored) == address {
        true => Ok(address.to_string()),
        false => Err(OpLogError::new(build_templated_text(
            keys::OP_LOG_CONTENT_CONFLICT_MESSAGE,
            &[(keys::PATH_PLACEHOLDER, &path.display().to_string())],
        ))),
    }
}

/// Returns the address of intact stored content, repairing a corrupt file.
///
/// Only regular files are repaired: symlinks and other non-regular entries
/// are reported as read conflicts so a repair never follows a link.
fn repair_or_verify_content(
    path: &Path,
    content: &[u8],
    address: &str,
) -> Result<String, OpLogError> {
    match verify_stored_content(path, address) {
        Ok(stored) => Ok(stored),
        Err(error) => match is_regular_file(path) {
            true => replace_content_artifact(path, content, address),
            false => Err(error),
        },
    }
}

/// Returns whether one path names an existing regular file without links.
fn is_regular_file(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata.file_type().is_file(),
        Err(_error) => false,
    }
}

/// Atomically replaces one corrupt content artifact with correct bytes.
fn replace_content_artifact(
    path: &Path,
    content: &[u8],
    address: &str,
) -> Result<String, OpLogError> {
    for attempt in 0..keys::OP_LOG_CONTENT_TEMP_ATTEMPTS {
        let temp_name = format!(
            "{}{}{}{}",
            address,
            keys::OP_LOG_CONTENT_TEMP_SUFFIX,
            std::process::id(),
            attempt
        );
        let temp_path = path.with_file_name(temp_name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(mut file) => {
                let written = write_content_artifact(&mut file, path, content, address);
                if let Err(error) = written {
                    let _ = std::fs::remove_file(&temp_path);
                    return Err(error);
                }
                if let Err(error) = std::fs::rename(&temp_path, path) {
                    let _ = std::fs::remove_file(&temp_path);
                    return Err(build_path_error(
                        keys::OP_LOG_CONTENT_WRITE_MESSAGE,
                        path,
                        &error,
                    ));
                }
                return Ok(address.to_string());
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(build_path_error(
                    keys::OP_LOG_CONTENT_WRITE_MESSAGE,
                    path,
                    &error,
                ));
            }
        }
    }
    Err(build_path_error(
        keys::OP_LOG_CONTENT_WRITE_MESSAGE,
        path,
        &std::io::Error::from(std::io::ErrorKind::AlreadyExists),
    ))
}

/// Writes and flushes one content artifact and returns its address.
///
/// The caller created the file exclusively, so a dangling symlink or a
/// racing artifact is verified instead of overwritten.
fn write_content_artifact(
    file: &mut std::fs::File,
    path: &Path,
    content: &[u8],
    address: &str,
) -> Result<String, OpLogError> {
    let write_failed =
        |error: std::io::Error| build_path_error(keys::OP_LOG_CONTENT_WRITE_MESSAGE, path, &error);
    file.write_all(content).map_err(write_failed)?;
    file.flush().map_err(write_failed)?;
    file.sync_all().map_err(write_failed)?;
    Ok(address.to_string())
}
