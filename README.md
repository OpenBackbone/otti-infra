<p align="center">
  <img src="assets/otti-infra.png" width="128" height="128" alt="otti-infra">
</p>

<h1 align="center">otti-infra</h1>

Declared-infra control plane over [Otti](https://github.com/OpenBackbone/otti):
one Rust binary that is both the HTTP service agents and CI operate through and
the render/apply engine the configured git host's deploy workflows run.

The service computes declared topology from a pinned git ref of an instance
config repository, validates and renders it, diffs revisions, and applies
changes by dispatching the instance's configured deploy workflow. Git stays
the config store; the service is the source of truth for operating the infra
and records every operation. Manual changes on hosts are break-glass only and
surface as drift.

## Status

Implements the declared-infra engine ported from the Python engine in
[otti-platform](https://github.com/OpenBackbone/otti-platform) (Apache-2.0):
config load/validate and topology/target resolution, render emitters, bundle
and SSH transport with apply/teardown, diff, and the HTTP `serve` mode
(git-synced topology/validate/diff/status APIs, plan-bound apply dispatch
through the instance's deploy workflow, hash-chained op log, and tiered drift
detection). Config validation and `--list-targets` are verified against the
Python engine on `config.example`, the minimal fixture, and a real instance
config for identical accept/reject behavior (including error messages) and
target JSON.

## Build and test

```sh
cargo test
cargo run -- validate --config <instance-config-dir>
cargo run -- list-targets --config <instance-config-dir> --all-workloads
```

## License

Apache-2.0. See `LICENSE`. The JSON schemas in `schema/` and the synthetic
fixtures under `tests/data/` are ported from otti-platform (Apache-2.0).
