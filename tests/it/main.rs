//! The one integration test binary: one module per public API area.

mod apply;
mod bundle;
mod cli;
mod common;
mod config;
mod diff;
mod drift;
mod git_sync;
mod op_log;
mod otti_client;
mod render_emitters;
mod render_ingress;
mod render_workloads;
mod serve;
mod ssh_transport;
mod teardown;
mod topology;
mod workflow;
