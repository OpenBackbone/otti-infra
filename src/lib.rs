//! Declared-infra engine and service: config, topology, render, apply, serve.

/// Instance config loading and validation.
pub mod config;
/// Every fixed key, name and format of one instance config.
pub mod constant;
/// Operator-facing config errors.
pub mod error;
/// Deployment target resolution from a validated config.
pub mod topology;
