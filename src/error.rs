//! Errors reported to the operator, with messages matching the Python engine.

/// One invalid-config error with its operator-facing message.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ConfigError(pub String);

impl ConfigError {
    /// Builds one config error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Builds one config error; the inline form of `fail` in the Python engine.
pub fn fail(message: impl Into<String>) -> ConfigError {
    ConfigError::new(message)
}

/// One unsafe-or-unusable render output error, like Python `OutputError`.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct OutputError(pub String);

impl OutputError {
    /// Builds one output error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}
