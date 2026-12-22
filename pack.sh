#!/usr/bin/env bash
# Before saving a cache: drop the big programs (they are linked again anyway) and record the commit.
set -euo pipefail
find "$1" -type f -executable -size +20M ! -name '*.so' -delete
git rev-parse HEAD > "$1/.fork-build-base"
du -sh "$1"; du -sh "$1"/*/incremental 2>/dev/null || true
