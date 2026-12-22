#!/usr/bin/env bash
# Runs every command script in a folder with the built CLI. A refused script is a result, not a job failure.
set -uo pipefail
for f in "$1"/*.json; do
  echo "== $(basename "$f")"
  timeout 600 target/ci/solidcraft-cli run "$f"; echo "exit $?"
done
