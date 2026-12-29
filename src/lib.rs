//! Declared-infra engine and service: config, topology, render, apply, serve.

/// Instance config loading and validation.
pub mod config;
/// Every fixed key, name and format of one instance config.
pub mod constant;
/// Pure unified-diff helpers over rendered and live file sets.
pub mod diff;
/// Operator-facing config errors.
pub mod error;
/// Core render emitters: SSH, deploy, routes, probes and Otti agents.
pub mod render_emitters;
/// Ingress render emitters: Caddy, Traefik, Authelia and Compose overrides.
pub mod render_ingress;
/// Workload render emitters: env files, Compose overrides and observability.
pub mod render_workloads;
/// Deployment target resolution from a validated config.
pub mod topology;
