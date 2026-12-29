#!/usr/bin/env python3
"""Confirm fresh Arena wall time on Linux, using independent synthetic PGO builds."""

import argparse
from contextlib import contextmanager
from datetime import UTC, datetime
from hashlib import sha256
import json
from math import isfinite
import os
from pathlib import Path
from statistics import fmean
import subprocess
import sys
from time import monotonic, sleep
from uuid import uuid4

import arena
import variation


PGO = Path(__file__).resolve().parents[1] / "pgo"
ARMS = ("baseline", "candidate")
# Historical measurements store only the input digest. The current pin
# binds both the inputs and the published native reports.
PIN = "0dd088221d2a36ce0479ee4652ca35a09a16cb97"
CORPUS = "976172edd79b686fc0b223165e532ddbbe0453815b124725d232fa498afec321"
SETTINGS = dict(CARGO_PROFILE_RELEASE_LTO="fat", CARGO_PROFILE_RELEASE_OPT_LEVEL="3",
                CARGO_PROFILE_RELEASE_CODEGEN_UNITS="1", CARGO_INCREMENTAL="0")


def source_id(root):
    files = ["Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain.toml"]
    files.extend(str(p.relative_to(root)) for p in (root / "src").rglob("*") if p.is_file())
    inputs = {name: arena.digest(root / name) for name in files}
    return sha256(json.dumps(inputs, sort_keys=True).encode()).hexdigest()


def recipe(root):
    return dict(settings=SETTINGS,
                rustc=subprocess.check_output(["rustc", "-vV"], cwd=root, text=True),
                builder=arena.digest(PGO / "build.sh"), generator=arena.digest(PGO / "workload.py"),
                arithmetic=arena.digest(PGO / "arithmetic.ndjson.gz"))


def build(root, dest):
    # A fresh target per invocation also prevents profraw from a previous
    # training run from contributing to this merge.
    dest.mkdir()
    before, config = source_id(root), recipe(root)
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("CARGO_PROFILE_RELEASE_", "KEFIR_PGO_"))
           and k not in ("RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "LLVM_PROFILE_FILE")}
    env.update(SETTINGS, CARGO_TARGET_DIR=str(dest.resolve()), KEFIR_PGO_RECEIPT="1")
    subprocess.run(["sh", PGO / "build.sh", "--synthetic"], cwd=root, env=env, check=True)
    if source_id(root) != before or recipe(root) != config:
        raise ValueError("source or recipe changed while building")
    hashes = {name: digest for digest, name in
              (line.split() for line in (dest / "pgo/training.sha256").read_text().splitlines())}
    profile = hashes.pop("merged.profdata")
    if set(hashes) != {"training.ndjson", "invalid.ndjson", "arithmetic.ndjson"}:
        raise ValueError("missing synthetic training digests")
    return dict(build_id=uuid4().hex, source=before, recipe=config, training=hashes,
                profile=profile, image=arena.digest(dest / "pgo/kefir"))


def build_pair(args):
    args.output.mkdir(parents=True)
    order = ARMS[::-1] if args.candidate_first else ARMS
    builds = {arm: build(getattr(args, arm), args.output / arm) for arm in order}
    (args.output / "builds.json").write_text(json.dumps(builds, indent=2) + "\n")


# One ordinary, unpinned CPU competitor. EOF on the pipe ends the load
# even if the parent exits unexpectedly. No checker process is wrapped.
RIVAL = """
import select, sys, time
start = time.process_time()
print('ready', flush=True)
while not select.select([sys.stdin], [], [], 0)[0]:
    sum(range(100000))
print(time.process_time() - start)
"""


@contextmanager
def competition(population):
    load = {"rival_cpu_seconds": 0.0}
    if population == "idle":
        yield load
        return
    with subprocess.Popen([sys.executable, "-I", "-S", "-c", RIVAL],
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as rival:
        if rival.stdout.readline() != "ready\n":
            raise ValueError("CPU competitor failed to start")
        # Reap after arena.measure takes its second RUSAGE_CHILDREN sample.
        try:
            yield load
        finally:
            # Close the input pipe and drain the service report on failure too.
            early_exit = rival.poll() is not None
            out, _ = rival.communicate()
        if early_exit or rival.returncode:
            raise ValueError("CPU competitor exited during measurement")
        load["rival_cpu_seconds"] = float(out)


def other_cpus(run):
    return variation.other_cpu_seconds(run) / run["elapsed_seconds"]


def load_ok(run):
    load = run["load_condition"]
    rival = run["rival_cpu_seconds"] / run["elapsed_seconds"]
    if load["population"] == "idle":
        correct = rival == 0
    else:
        correct = load["population"] == "contention" and 0.5 <= rival <= 1.01
    return correct and abs(other_cpus(run)) <= load["max_other_cpus"]


def inputs(data):
    revision = data["meta"]["git_revision"]
    if revision in arena.PUBLICATIONS_514:
        cases, refs = arena.workload(data, arena_514=True)
        return cases, refs, arena.PUBLICATIONS_514[revision][1]
    cases, refs = arena.workload(data)
    members = sorted((c["name"], c["size"], c["sha256"]) for c in cases)
    if data["meta"]["git_revision"] != PIN or sha256(json.dumps(members).encode()).hexdigest() != CORPUS:
        raise ValueError("use the pinned 514-export or historical 278-export Arena corpus")
    return cases, refs, CORPUS


def measure(args):
    if args.output.exists():
        raise ValueError("choose a new batch file")
    if args.pairs < 1 or not 0 < args.max_other_cpus <= 0.5:
        raise ValueError("use positive pairs and an unrelated CPU allowance in (0, 0.5]")
    data = json.loads(args.results.read_bytes())
    cases, refs, corpus = inputs(data)
    builds = json.loads((args.builds / "builds.json").read_bytes())
    paths = {name: (args.builds / name / "pgo/kefir").resolve(strict=True) for name in ARMS}
    options = argparse.Namespace(
        baseline=paths["baseline"], checker=paths["candidate"], exports=args.exports,
        allow_accounting_changes=True, proof_threads=None, arena_514=corpus != CORPUS,
        jobs=None, pairs=args.pairs,
        candidate_first=args.candidate_first, also=[], concurrency=[], system_events="",
        allocator_env=args.allocator_env, baseline_allocator_env=args.allocator_env)
    condition = dict(population=args.population, max_other_cpus=args.max_other_cpus)
    if args.population == "contention":
        condition.update(competitor=sha256(RIVAL.encode()).hexdigest(), python=sys.version)

    def direct(opts, cases, refs, events, image, data):
        arm = next(name for name in paths if paths[name] == opts.checker)
        if image != builds[arm]["image"]:
            raise ValueError(f"{arm} executable differs from its build receipt")
        with competition(args.population) as load:
            run = arena.measure(opts, cases, refs, events, image, data)
        run.update(load, load_condition=condition, build_id=builds[arm]["build_id"])
        print(f'{arm} other CPUs {other_cpus(run):.3f}', file=sys.stderr)
        return run

    start, busy = monotonic(), arena.host_busy_seconds()
    if busy is None:
        raise ValueError("Linux host CPU accounting is required")
    sleep(3)
    before = (arena.host_busy_seconds() - busy) / (monotonic() - start)
    if not 0 <= before <= args.max_other_cpus:
        raise ValueError(f"host already busy ({before:.3f} CPUs), no checks started")
    started = datetime.now(UTC).isoformat()
    batch, _ = arena.compare(options, cases, refs, [], data, run_one=direct)
    eligible = all(load_ok(t[arm]) for t in batch["trials"] for arm in ARMS)
    batch.update(started=started, builds=builds, corpus=corpus, preflight_cpus=before, eligible=eligible)
    with args.output.open("x") as stream:
        json.dump(batch, stream, indent=2)
        stream.write("\n")
    if not eligible:
        raise ValueError("load outside plan, retained the whole batch for diagnostics only")


def check_run(run, build, reference, published, corpus):
    if run["build_id"] != build["build_id"] or run["checker_sha256"] != build["image"]:
        raise ValueError("wrong build for this run")
    if (run["counts"] or run.get("system_counters") or run.get("trace_pids")
            or run.get("interval_ms") or run.get("cache_stats_enabled")
            or run["proof_threads"] is not None or run.get("single_pass")):
        raise ValueError("expected direct production checks")
    config = ("arena", "environment", "cpus", "jobs", "file_scheduling", "resource_profile", "load_condition")
    if published:
        if run["file_scheduling"] == "single-process":
            if run["jobs"] != 1 or run["process"]["process_exit"] != max(v[1] for v in published.values()):
                raise ValueError("wrong Arena process exit or count")
            observed = {r["name"]: r["outcome"] for r in run["results"]}
            published = {k: v[0] for k, v in published.items()}
        else:
            observed = {r["name"]: (r["outcome"], r.get("exit_code")) for r in run["results"]}
        receipt = run.get("reference", {})
        if (arena.PUBLICATIONS_514.get(run["arena"]) != (receipt.get("revision"), corpus)
                or receipt.get("oracle_sha256") != corpus or run["cases"] != 514
                or len(run["results"]) != len(published) or observed != published
                or run["outcomes"] != {"accept": 273, "reject": 225, "input_error": 16}
                or run["resource_profile"] not in arena.LOCAL_PROFILES_514):
            raise ValueError("expected all 514 published Arena results")
    elif run["arena"] != PIN or run["cases"] != 278 or run["outcomes"] != {"accept": 162, "reject": 116}:
        raise ValueError("expected the historical 278-export suite")
    if published:
        config = tuple(k for k in config if k != "resource_profile")
    if any(run[k] != reference[k] for k in config):
        raise ValueError("population, corpus or checker configuration changed")
    times = (run["elapsed_seconds"], run["child_cpu_seconds"])
    if any(not isfinite(t) or t <= 0 for t in times) or not load_ok(run):
        raise ValueError("invalid timing or load outside the plan")


def results(run):
    # Repetitions must use the same profile. Since revision 27 the costs
    # can vary with scheduling. Keep the measurements in the receipts.
    profile = run["resource_profile"]
    variable = (*[p for n, p in arena.STANDARD_PROFILES.items() if n >= 27],
                *arena.ZEN3_PROFILES.values())
    ignore = arena.VARIABLE_COSTS if profile in variable else ()
    return profile, [(r["name"], r["outcome"], {k: v for k, v in r["accounting_changes"].items() if k not in ignore})
                     for r in run["results"]]


def summarize(batches):
    """Average repeats within each build before estimating the paired effect."""
    seen_builds, seen_runs = set(), set()
    if not batches or any(not batch["trials"] for batch in batches):
        raise ValueError("expected at least one fresh pair per build")
    first = batches[0]
    published = None
    if first["corpus"] != CORPUS:
        if first["corpus"] not in {digest for _, digest in arena.PUBLICATIONS_514.values()}:
            raise ValueError("corpus differs from the pinned Arena exports")
        # All supported 514-case publications agree on outcomes and exits.
        _, refs = arena.workload(json.loads(arena.PINNED_RESULTS.read_bytes()), arena_514=True)
        published = {name: (json.loads(r["stdout"])["outcome"], r["exit_code"]) for name, r in refs.items()}
    anchor = first["builds"]["baseline"]
    reference = first["trials"][0]["baseline"]
    condition = reference["load_condition"]
    limit = condition["max_other_cpus"]
    if not 0 < limit <= 0.5 or anchor["recipe"]["settings"] != SETTINGS:
        raise ValueError("unexpected CPU allowance or production recipe")
    expected = {arm: results(first["trials"][0][arm]) for arm in ARMS}
    samples = {key: [] for key in ("elapsed_seconds", "child_cpu_seconds", "rival_cpu_seconds", "other_busy_cpus")}
    fixed = []
    for batch in batches:
        if batch["corpus"] != first["corpus"]:
            raise ValueError("corpus differs from the pinned Arena exports")
        if not batch["eligible"] or not 0 <= batch["preflight_cpus"] <= limit:
            raise ValueError("batch outside the planned load")
        trials = batch["trials"]
        if len(trials) != len(first["trials"]):
            raise ValueError("repeat counts differ between builds")
        if any(set(t["order"]) != set(ARMS) or len(t["order"]) != 2 or
               (i and t["order"] != trials[i - 1]["order"][::-1]) for i, t in enumerate(trials)):
            raise ValueError("expected alternating order within each batch")
        for arm in ARMS:
            b = batch["builds"][arm]
            if (b["source"] != first["builds"][arm]["source"] or b["recipe"] != anchor["recipe"]
                    or b["training"] != anchor["training"]):
                raise ValueError("source, recipe or training inputs changed")
            if not b["build_id"] or b["build_id"] in seen_builds:
                raise ValueError("a build appears more than once")
            seen_builds.add(b["build_id"])
            for t in trials:
                r = t[arm]
                if not r["run_id"] or r["run_id"] in seen_runs:
                    raise ValueError("a run appears more than once")
                seen_runs.add(r["run_id"])
                check_run(r, b, reference, published, batch["corpus"])
                if results(r) != expected[arm]:
                    raise ValueError("verdict or resource accounting changed within an arm")
        blocks = [tuple(t[k] for k in ARMS) for t in trials]
        elapsed = variation.summarize(blocks)["suite"]["elapsed_seconds"]
        fixed.append(dict(started=batch["started"], order=[t["order"] for t in trials], **elapsed))
        for key in samples:
            samples[key].append(tuple(fmean(other_cpus(t[k]) if key == "other_busy_cpus" else t[k][key]
                                            for t in trials) for k in ARMS))

    def distinct(field):
        return {arm: len({batch["builds"][arm][field] for batch in batches}) for arm in ARMS}

    return dict(arena=reference["arena"], cases=reference["cases"],
                load_condition=condition, independent_build_pairs=len(batches),
                sources={k: first["builds"][k]["source"] for k in ARMS},
                pairs_per_build=len(first["trials"]), distinct_images=distinct("image"),
                distinct_profiles=distinct("profile"), fixed_image_seconds=fixed,
                across_builds={k: variation.estimate(pairs) for k, pairs in samples.items()})


def report(args):
    result = summarize([json.loads(path.read_bytes()) for path in args.batches])
    print(json.dumps(result, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True)
    make = commands.add_parser("build", help="train a fresh pair of optimized checkers")
    for arm in ARMS:
        make.add_argument("--" + arm, type=Path, required=True, help="Kefir source directory")
    make.add_argument("--candidate-first", action="store_true")
    make.add_argument("--output", type=Path, required=True, help="new directory for this build pair")
    make.set_defaults(run=build_pair)
    bench = commands.add_parser("measure", help="time a build pair directly on the full Arena suite")
    bench.add_argument("--builds", type=Path, required=True)
    bench.add_argument("--exports", type=Path, required=True)
    bench.add_argument("--results", type=Path, default=arena.PINNED_RESULTS,
                       help="defaults to the published 514-export reference")
    bench.add_argument("--population", choices=("idle", "contention"), required=True)
    bench.add_argument("--pairs", type=int, default=2)
    bench.add_argument("--candidate-first", action="store_true")
    bench.add_argument("--allocator-env", type=arena.allocator_setting, action="append", default=[])
    bench.add_argument("--max-other-cpus", type=float, default=0.2)
    bench.add_argument("--output", type=Path, required=True)
    bench.set_defaults(run=measure)
    analyze = commands.add_parser("report", help="combine independently rebuilt pairs for one population")
    analyze.add_argument("batches", type=Path, nargs="+")
    analyze.set_defaults(run=report)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
