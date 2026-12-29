# Agent instructions for otti-infra

## Layout

- One crate. `src/main.rs` only parses CLI arguments and delegates to library
  modules under `src/`.
- Constants: `src/constant.rs` (public module). Test-only values:
  `tests/it/common/constant.rs`.
- Schemas: `schema/*.schema.json` (kept aligned with `otti-platform`).
- Tests: one binary, `tests/it/main.rs`, with one file per area under `tests/it/`.
  `src/` holds no `#[cfg(test)]` or `#[test]`; CI enforces this.

## Test data

- `tests/data/`: synthetic instance configs, rendered outputs, and fake Otti
  fixtures.
- Fixtures are synthetic: no real hosts, domains, names, or secrets.
