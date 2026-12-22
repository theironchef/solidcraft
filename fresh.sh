#!/usr/bin/env bash
# After a restored cache: make cargo rebuild exactly the files that differ from the commit the cache was built on.
# cargo compares file times, and a checkout makes every file new. So every file gets an old time, except the changed ones.
set -euo pipefail
stamp=$1/.fork-build-base
[ -f "$stamp" ] || { echo "no cache: full build"; exit 0; }
base=$(cat "$stamp")
git fetch -q --depth 1 origin "$base"
git diff --no-renames --name-only -z "$base" HEAD > /tmp/changed
echo "cache built on $base; $(tr -cd '\0' < /tmp/changed | wc -c) files differ"
skip=()
if tr '\0' '\n' < /tmp/changed | grep -q 'upstream-pin'; then skip=(-o -path ./solidcore/upstream -prune); fi
find . \( -path ./.git -o -path ./target -o -path ./solidcore/target \) -prune "${skip[@]}" -o -print0 \
  | xargs -0 touch -h -d 2001-01-01
while IFS= read -r -d '' f; do
  if [ -e "$f" ]; then touch "$f"; gone=0; else gone=1; fi
  d=$(dirname "$f")
  while [ ! -d "$d" ]; do d=$(dirname "$d"); done
  touch "$d"
  if [ $gone = 1 ]; then   # a deleted file: rebuild the package it was in
    while [ "$d" != . ] && [ ! -f "$d/Cargo.toml" ]; do d=$(dirname "$d"); done
    touch "$d/Cargo.toml"
  fi
done < /tmp/changed
