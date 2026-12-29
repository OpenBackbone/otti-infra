//! Declared-infra engine and service: config, topology, render, apply, serve.

/// Deployment orchestration: apply and SSH diff over target bundles.
pub mod apply;
/// Per-target deployment bundles assembled from sources and rendered outputs.
pub mod bundle;
/// Instance config loading and validation.
pub mod config;
/// Every fixed key, name and format of one instance config.
pub mod constant;
/// Pure unified-diff helpers over rendered and live file sets.
pub mod diff;
/// Tiered drift detection between declared topology and the Otti graph.
pub mod drift;
mod env_file;
/// Operator-facing config errors.
pub mod error;
/// Git synchronization of the instance repository the service operates on.
pub mod git_sync;
/// Shared HTTP request/response types, ureq requester, and URL/redaction helpers.
pub mod http;
/// Append-only, hash-chained operation log and content-addressed artifacts.
pub mod op_log;
/// Minimal Otti HTTP client for deployment change records.
pub mod otti_client;
/// Local process spawning and timeout-aware pipe I/O.
pub mod process;
/// Core render emitters: SSH, deploy, routes, probes and Otti agents.
pub use render::emitters as render_emitters;
mod render;
/// Ingress render emitters: Caddy, Traefik, Authelia and Compose overrides.
pub use render::ingress as render_ingress;
/// Workload render emitters: env files, Compose overrides and observability.
pub use render::workloads as render_workloads;
/// HTTP service mode: declared-topology API and async apply dispatch.
pub mod serve;
/// SSH transport, deterministic bundle staging and remote command helpers.
pub mod ssh_transport;
/// First-class workload teardown with an explicit data disposition.
pub mod teardown;
/// Shared text, template, whitespace, repr and OS error helpers.
pub mod text;
/// Deployment target resolution from a validated config.
pub mod topology;
/// Dispatch of the instance repository's deploy workflows over HTTP.
pub mod workflow;
