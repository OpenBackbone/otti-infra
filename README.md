# otti-infra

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

Milestone 1 implements config load/validate + topology/target resolution,
ported from the Python engine in
[otti-platform](https://github.com/OpenBackbone/otti-platform) (Apache-2.0).
Verified against the Python engine on `config.example`, the minimal fixture,
and a real instance config: identical validate accept/reject (including error
messages) and identical `--list-targets` JSON. Render emitters,
apply/teardown, and the HTTP `serve` mode follow in subsequent milestones.

## Build and test

```sh
cargo test
cargo run -- validate --config <instance-config-dir>
cargo run -- list-targets --config <instance-config-dir> --all-workloads
```

## License

Apache-2.0. See `LICENSE`. The JSON schemas in `schema/` and the synthetic
fixtures under `tests/data/` are ported from otti-platform (Apache-2.0).
