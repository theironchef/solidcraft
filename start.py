#!/usr/bin/env python3
"""Write jobs.json for one ref: python3 -I start.py REF[+BASE_SHA] PRESET [PRESET...]  (then commit and push).

REF is a branch or a full commit hash. With +BASE_SHA, that commit is merged into it on the runner first.
warm-core and warm-app save a build of REF (use main); app starts from the newest saved one (--fresh: from nothing);
--cache does the same for the kernel checks.

Presets: cli, integration, engine-lib[:FILTER], kernel-lib, blend-lib, offset, ops, solidcore-release, goldens,
rows:FOLDER (build the CLI, run scripts/FOLDER/*.json), app[:FOLDER] (CLI, rows and integration tests in one job), app-test:FILTER (integration tests by name).
"""
import json, os, re, subprocess, sys

SC = "--manifest-path solidcore/Cargo.toml --profile goldens"
APP = "cargo test --profile ci -p solidcraft-engine"
CLI = "cargo build --profile ci -p solidcraft-cli -j 4"
SUITES = {"kernel-lib": "-p solidcore-kernel --lib", "blend-lib": "-p solidcore-blend --lib",
          "offset": "-p solidcore-offset", "ops": "-p solidcore-ops"}


APPS = "-p solidcraft-cli -p solidcraft-engine --bin solidcraft-cli --test integration"
APP_BUILD = f"cargo test --profile ci {APPS} --no-run -j 4"  # one selection, so the saved build always fits
GOLD = "(cd solidcore && cargo build --profile goldens -p goldens -j 4 --target-dir target)"


def job(ref, merge, group, preset):
    kind, _, arg = preset.partition(":")
    if arg and not re.fullmatch(r"[A-Za-z0-9_.:-]+", arg):
        sys.exit(f"bad argument: {arg}")
    up = vk = False
    if kind in SUITES:
        c = f"cargo test {SC} {SUITES[kind]}"
        build, test, up = f"{c} --no-run -j 4", f"{c} --no-fail-fast", True
    elif kind == "solidcore-release":
        c = "cargo test --manifest-path solidcore/Cargo.toml --release -p solidcore"
        build, test, up = f"{c} --no-run -j 4", f"{c} --no-fail-fast", True
    elif kind == "cli":
        build, test = CLI, "strip -o $OUT/solidcraft-cli target/ci/solidcraft-cli"
    elif kind == "rows":
        if not os.path.isdir(f"scripts/{arg}"):
            sys.exit(f"no folder scripts/{arg}")
        build, test = CLI, f"strip -o $OUT/solidcraft-cli target/ci/solidcraft-cli; bash $GITHUB_WORKSPACE/lab/rows.sh $GITHUB_WORKSPACE/lab/scripts/{arg}"
    elif kind in ("integration", "app-test"):
        c = f"{APP} --test integration"
        build, test, vk = f"{c} --no-run -j 4", f"{c} --no-fail-fast" + (f" -- {arg}" if arg else ""), True
    elif kind == "app":  # the command line app and the integration tests in one job, and row scripts
        build, vk = APP_BUILD, True
        test = "strip -o $OUT/solidcraft-cli target/ci/solidcraft-cli; "
        if arg:
            test += f"bash $GITHUB_WORKSPACE/lab/rows.sh $GITHUB_WORKSPACE/lab/scripts/{arg}; "
        test += "cargo test --profile ci -p solidcraft-cli -p solidcraft-engine --test integration --no-fail-fast"
    elif kind == "warm-core":
        build = "; ".join([f"cargo test {SC} {x} --no-run -j 4" for x in SUITES.values()] + [GOLD])
        test, up = "", True
    elif kind == "warm-app":
        build, test, vk = APP_BUILD, "", True
    elif kind == "engine-lib":
        # the test program needs one compile job for its memory; everything under it can use four
        build = f"cargo build --profile ci --locked -p solidcraft-engine -j 4 && {APP} --locked --lib --no-run -j 1"
        test, vk = f"{APP} --locked --lib --no-fail-fast" + (f" -- {arg}" if arg else ""), True
    elif kind == "goldens":
        build = "cd solidcore && cargo build --profile goldens -p goldens -j 4 --target-dir target"
        test = ("cd solidcore && mkdir head && cp crates/goldens/expected/known_failing.json head/ && rc=0; "
                "target/goldens/goldens --all --bless --soundness --goldens-dir head --jobs 0 --no-report || rc=$?; "
                "cp -r head $OUT/; exit $rc")
        up = True
    else:
        sys.exit(f"unknown preset: {preset}")
    name = re.sub(r"[^A-Za-z0-9_.-]", "-", preset)
    core = kind in SUITES or kind in ("goldens", "warm-core")
    cache = ("core" if core else "app" if kind in ("app", "warm-app", "engine-lib") else "") if CACHE or (kind in ("app", "engine-lib") and not FRESH) else ""
    if cache and INC:
        cache += "inc"
        name += "-inc"
    return dict(cache=cache, save=kind.startswith("warm-"), incremental=INC, target="solidcore/target" if core else "target", name=name, ref=ref, merge=merge, group=group, build=build, test=test, upstream=up, vulkan=vk)


if len(sys.argv) < 3:
    sys.exit(__doc__)
INC = "--inc" in sys.argv      # incremental compilation, with its own saved build
FRESH = "--fresh" in sys.argv  # build "app" from nothing
CACHE = INC or "--cache" in sys.argv or any(a.startswith("warm-") for a in sys.argv)
sys.argv = [a for a in sys.argv if a not in ("--inc", "--cache", "--fresh")]
group, _, base = sys.argv[1].partition("+")
sha = group
if not re.fullmatch("[0-9a-f]{40}", group):
    out = subprocess.run(["git", "ls-remote", "origin", f"refs/heads/{group}"], capture_output=True, text=True).stdout
    sha = out.split("\t")[0] or sys.exit(f"no branch {group}")
if base and not re.fullmatch("[0-9a-f]{40}", base):
    sys.exit("the base must be a full commit hash")
print(group, sha)
with open("jobs.json", "w") as f:
    json.dump([job(sha, base, ("cached-" if CACHE else "") + group, p) for p in sys.argv[2:]], f, indent=1)
