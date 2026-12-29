#!/usr/bin/env bash
set -euo pipefail

# Smoke-tests the built otti-infra container image passed as $1.
image="$1"
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
fixture_dir="${repo_root}/tests/data/config.example"

docker run --rm "$image" --help >/dev/null
docker run --rm -v "${fixture_dir}:/config:ro" "$image" validate --config /config
targets="$(docker run --rm -v "${fixture_dir}:/config:ro" "$image" list-targets --config /config --all-workloads)"
printf '%s\n' "$targets" | grep -q '"kind": "workload"'
