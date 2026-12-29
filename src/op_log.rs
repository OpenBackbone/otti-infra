//! Append-only, hash-chained operation log and content-addressed artifacts.
//!
//! The auditable state record of the service: one JSON line per operation,
//! each entry hashing the previous entry, plus content addressed by its
//! SHA-256. Hashes only — secrets never enter either store.

use crate::error::OpLogError;
use serde_json::Value;
use std::path::{Path, PathBuf};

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
    /// Free-form operation detail; hashes and names only, never secrets.
    pub detail: Value,
}

/// One sequenced, hash-chained entry of the operation log.
#[derive(Debug, Clone, PartialEq)]
pub struct OpLogEntry {
    /// Position of the entry in the log, starting at 1.
    pub sequence: u64,
    /// Hash of the previous entry, or of the empty string for the first.
    pub previous_hash: String,
    /// Hash of this entry, covering every other field.
    pub hash: String,
    /// Operation time as an RFC 3339 timestamp.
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
    /// Free-form operation detail; hashes and names only, never secrets.
    pub detail: Value,
}

/// The operation log file and the chain it appends to.
#[derive(Debug, Clone)]
pub struct OpLog {
    /// Path of the JSON-lines log file.
    pub path: PathBuf,
}

impl OpLog {
    /// Opens the log at one path; the file is created on first append.
    pub fn new(_path: PathBuf) -> Self {
        todo!("op log construction")
    }

    /// Appends one record, sequencing and chaining it onto the last entry.
    pub fn append(&self, _record: &OpLogRecord) -> Result<OpLogEntry, OpLogError> {
        todo!("op log append")
    }

    /// Reads every entry of the log in sequence order.
    pub fn read_entries(&self) -> Result<Vec<OpLogEntry>, OpLogError> {
        todo!("op log read")
    }

    /// Verifies the sequence numbers and hash chain of the whole log.
    pub fn verify_chain(&self) -> Result<(), OpLogError> {
        todo!("op log verify")
    }
}

/// Stores content under its SHA-256 address and returns the address.
pub fn build_content_address(_directory: &Path, _content: &[u8]) -> Result<String, OpLogError> {
    todo!("content-addressed store")
}

/// Returns the path content with one address is (or would be) stored at.
pub fn get_content_address_path(_directory: &Path, _address: &str) -> PathBuf {
    todo!("content address path")
}
