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

/// One invalid deployment bundle error, like Python `BundleError`.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct BundleError(pub String);

impl BundleError {
    /// Builds one bundle error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// One invalid environment file error, like Python `EnvError`.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct EnvError(pub String);

impl EnvError {
    /// Builds one env error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// One SSH or remote command failure, like Python `TransportError`.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct TransportError(pub String);

impl TransportError {
    /// Builds one transport error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// One Otti HTTP API failure, like Python `OttiError`.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct OttiError {
    /// The operator-facing failure message.
    pub message: String,
    /// Whether Otti rejected a change with `409 change_conflict`.
    pub conflict: bool,
}

impl OttiError {
    /// Builds one Otti error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            conflict: false,
        }
    }

    /// Builds one change-conflict Otti error from its message.
    pub fn new_conflict(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            conflict: true,
        }
    }
}

/// One deployment target selection or remote apply failure, like Python `ApplyError`.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ApplyError(pub String);

impl ApplyError {
    /// Builds one apply error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl From<BundleError> for ApplyError {
    fn from(error: BundleError) -> Self {
        Self(error.0)
    }
}

impl From<EnvError> for ApplyError {
    fn from(error: EnvError) -> Self {
        Self(error.0)
    }
}

impl From<TransportError> for ApplyError {
    fn from(error: TransportError) -> Self {
        Self(error.0)
    }
}

impl From<OttiError> for ApplyError {
    fn from(error: OttiError) -> Self {
        Self(error.message)
    }
}

/// One render failure, preserving the config/output error category.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// An invalid-config error raised while rendering.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// An unsafe-or-unusable output error raised while rendering.
    #[error(transparent)]
    Output(#[from] OutputError),
}

/// One operation-log or content-address failure.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct OpLogError(pub String);

impl OpLogError {
    /// Builds one op log error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// One git synchronization failure.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct GitSyncError(pub String);

impl GitSyncError {
    /// Builds one git sync error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// One workflow dispatch or polling failure.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct WorkflowError(pub String);

impl WorkflowError {
    /// Builds one workflow error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// One drift watch or sweep failure.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct DriftError(pub String);

impl DriftError {
    /// Builds one drift error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// One service request handling or listener failure.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ServeError(pub String);

impl ServeError {
    /// Builds one serve error from its message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}
