#!/usr/bin/env python3
"""Write jobs.json for one ref: python3 -I start.py REF[+BASE_SHA] PRESET [PRESET...]  (then commit and push).

REF is a branch or a full commit hash. With +BASE_SHA, that commit is merged into it on the runner first.

Presets: cli, integration, engine-lib, kernel-lib, blend-lib, offset, ops, solidcore-release, goldens,
rows:FOLDER (build the CLI, run scripts/FOLDER/*.json), app-test:FILTER (integration tests by name).
"""
import json, os, re, subprocess, sys

SC = "--manifest-path solidcore/Cargo.toml --profile goldens"
APP = "cargo test --profile ci -p solidcraft-engine"
CLI = "cargo build --profile ci -p solidcraft-cli -j 4"
SUITES = {"kernel-lib": "-p solidcore-kernel --lib", "blend-lib": "-p solidcore-blend --lib",
          "offset": "-p solidcore-offset", "ops": "-p solidcore-ops"}


def job(ref, merge, group, preset):
    kind, _, arg = preset.partition(":")
    if arg and not re.fullmatch(r"[A-Za-z0-9_.:-]+", arg):
        sys.exit(f"bad argument: {arg}")
    up = vk = False
    if kind in SUITES:
        c = f"cargo test {SC} {SUITES[kind]}"
        build, test, up = f"{c} --no-run -j 3", f"{c} --no-fail-fast", True
    elif kind == "solidcore-release":
        c = "cargo test --manifest-path solidcore/Cargo.toml --release -p solidcore"
        build, test, up = f"{c} --no-run -j 2", f"{c} --no-fail-fast", True
    elif kind == "cli":
        build, test = CLI, "strip -o $OUT/solidcraft-cli target/ci/solidcraft-cli"
    elif kind == "rows":
        if not os.path.isdir(f"scripts/{arg}"):
            sys.exit(f"no folder scripts/{arg}")
        build, test = CLI, f"strip -o $OUT/solidcraft-cli target/ci/solidcraft-cli; bash $GITHUB_WORKSPACE/lab/rows.sh $GITHUB_WORKSPACE/lab/scripts/{arg}"
    elif kind in ("integration", "app-test"):
        c = f"{APP} --test integration"
        build, test, vk = f"{c} --no-run -j 2", f"{c} --no-fail-fast" + (f" -- {arg}" if arg else ""), True
    elif kind == "engine-lib":
        build, test, vk = f"{APP} --lib --no-run -j 1", f"{APP} --lib --no-fail-fast", True
    elif kind == "goldens":
        build = "cd solidcore && cargo build --profile goldens -p goldens -j 3"
        test = ("cd solidcore && mkdir head && cp crates/goldens/expected/known_failing.json head/ && rc=0; "
                "bin/goldens/goldens --all --bless --soundness --goldens-dir head --jobs 0 --no-report || rc=$?; "
                "cp -r head $OUT/; exit $rc")
        up = True
    else:
        sys.exit(f"unknown preset: {preset}")
    name = re.sub(r"[^A-Za-z0-9_.-]", "-", preset)
    return dict(name=name, ref=ref, merge=merge, group=group, build=build, test=test, upstream=up, vulkan=vk)


if len(sys.argv) < 3:
    sys.exit(__doc__)
group, _, base = sys.argv[1].partition("+")
sha = group
if not re.fullmatch("[0-9a-f]{40}", group):
    out = subprocess.run(["git", "ls-remote", "origin", f"refs/heads/{group}"], capture_output=True, text=True).stdout
    sha = out.split("\t")[0] or sys.exit(f"no branch {group}")
if base and not re.fullmatch("[0-9a-f]{40}", base):
    sys.exit("the base must be a full commit hash")
print(group, sha)
with open("jobs.json", "w") as f:
    json.dump([job(sha, base, group, p) for p in sys.argv[2:]], f, indent=1)
