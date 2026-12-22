#!/usr/bin/env python3
"""Write jobs.json for one ref: python3 -I start.py REF PRESET [PRESET...]  (then commit and push).

Presets: cli, integration, engine-lib, kernel-lib, blend-lib, offset, ops, goldens,
rows:FOLDER (build the CLI, run scripts/FOLDER/*.json), app-test:FILTER (integration tests by name).
"""
import json, os, re, sys

SC = "--manifest-path solidcore/Cargo.toml --profile goldens"
APP = "cargo test --profile ci -p solidcraft-engine"
CLI = "cargo build --profile ci -p solidcraft-cli -j 2"
SUITES = {"kernel-lib": "-p solidcore-kernel --lib", "blend-lib": "-p solidcore-blend --lib",
          "offset": "-p solidcore-offset", "ops": "-p solidcore-ops"}


def job(ref, preset):
    kind, _, arg = preset.partition(":")
    if arg and not re.fullmatch(r"[A-Za-z0-9_.:-]+", arg):
        sys.exit(f"bad argument: {arg}")
    up = vk = False
    if kind in SUITES:
        c = f"cargo test {SC} {SUITES[kind]}"
        build, test, up = f"{c} --no-run -j 3", f"{c} --no-fail-fast", True
    elif kind == "cli":
        build, test = CLI, "cp target/ci/solidcraft-cli $OUT/"
    elif kind == "rows":
        if not os.path.isdir(f"scripts/{arg}"):
            sys.exit(f"no folder scripts/{arg}")
        build, test = CLI, f"bash $GITHUB_WORKSPACE/lab/rows.sh $GITHUB_WORKSPACE/lab/scripts/{arg}"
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
    return dict(name=name, ref=ref, build=build, test=test, upstream=up, vulkan=vk)


if len(sys.argv) < 3:
    sys.exit(__doc__)
with open("jobs.json", "w") as f:
    json.dump([job(sys.argv[1], p) for p in sys.argv[2:]], f, indent=1)
