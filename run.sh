#!/usr/bin/env bash
# Runs $BUILD, then $TEST, recording time, peak memory and disk. Logs go to ../out.
set -uo pipefail
out="$GITHUB_WORKSPACE/out"; mkdir -p "$out"; export OUT="$out"
git rev-parse HEAD | tee "$out/commit.txt"
sample() {
  local peak=0 swap=0 used s
  while sleep 3; do
    read -r used s < <(free -m | awk '/^Mem/{u=$3} /^Swap/{print u, $3}')
    ((used > peak)) && peak=$used; ((s > swap)) && swap=$s
    echo "$peak $swap" > "$out/peak-$1.txt"
  done
}
stage() {
  local name=$1 cmd=$2 start rc=0 pid
  [ -n "$cmd" ] || return 0
  sample "$name" & pid=$!
  start=$(date +%s)
  bash -euo pipefail -c "$cmd" 2>&1 | tee "$out/$name.log"; rc=$?
  kill "$pid"; wait "$pid" 2>/dev/null
  read -r ram swap < "$out/peak-$name.txt" || true
  echo "$name: exit $rc, $(( $(date +%s) - start )) s, peak RAM ${ram:-?} MB, peak swap ${swap:-?} MB, disk $(df -h --output=used,avail / | tail -1 | xargs)" \
    | tee -a "$out/summary.txt" "$GITHUB_STEP_SUMMARY"
  return "$rc"
}
stage build "$BUILD" && stage test "$TEST"
