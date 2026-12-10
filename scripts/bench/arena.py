#!/usr/bin/env python3
"""Measure fresh Kefir checks against a Lean Kernel Arena results.json."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import csv
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from time import monotonic


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def counters(path, events):
    counts = {}
    coverage = {}
    with path.open() as stream:
        for row in csv.reader(stream, delimiter=";"):
            if len(row) < 5 or row[2] not in events:
                continue
            counts[row[2]] = int(row[0])
            coverage[row[2]] = float(row[4])
    if counts.keys() != set(events) or min(coverage.values()) <= 0:
        raise ValueError(f"missing perf counters for {events}: {path.read_text()}")
    return counts, coverage


def check(case, reference, args, events):
    name = case["name"]
    command = [str(args.checker), "--axiom-policy=allow-all-declared-axioms"]
    if args.single_pass:
        command.append("--single-pass")
    if args.proof_threads is not None:
        command.append(f"--proof-threads={args.proof_threads}")
    env = {**os.environ, "IN": str(args.exports / (name + ".ndjson")), "LC_ALL": "C"}
    with tempfile.TemporaryDirectory() as directory:
        stat = Path(directory) / "stat"
        if events:
            command = ["perf", "stat", "--no-big-num", "-x", ";", "-o", str(stat),
                       "-e", ",".join(events), "--", *command]
        start = monotonic()
        run = subprocess.run(command, env=env, capture_output=True)
        seconds = monotonic() - start
        if run.returncode != reference["exit_code"]:
            raise ValueError(f"{name}: exit {run.returncode}, expected {reference['exit_code']}: "
                             f"{run.stderr.decode(errors='replace')}")
        actual = json.loads(run.stdout)
        expected = json.loads(reference["stdout"])
        for field in ("build", "specification"):
            actual.pop(field)
            expected.pop(field)
        accounting_changes = {}
        for field in ("work_charged", "peak_live_capacity_bytes"):
            previous = expected["accounting"][field]
            current = actual["accounting"][field]
            if current != previous:
                accounting_changes[field] = [previous, current]
                if args.allow_accounting_changes:
                    expected["accounting"][field] = current
        if actual != expected:
            raise ValueError(f"{name}: report differs from Arena\nexpected {expected}\nactual {actual}")
        counts, coverage = counters(stat, events) if events else ({}, {})
    return dict(name=name, outcome=actual["outcome"], seconds=seconds, counts=counts,
                coverage_percent=coverage, accounting_changes=accounting_changes)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exports", type=Path, required=True, help="directory of <case name>.ndjson files")
    parser.add_argument("--results", type=Path, required=True, help="published Arena results.json")
    parser.add_argument("--checker", type=Path, required=True)
    parser.add_argument("--case", action="append", help="select a named case (default: full Arena)")
    parser.add_argument("--jobs", type=int, default=1, help="number of independent checker processes")
    parser.add_argument("--events", default="", help="comma-separated perf hardware count events")
    parser.add_argument("--proof-threads", type=int, choices=range(1, 9), metavar="N",
                        help="number of proof workers per checker process")
    parser.add_argument("--single-pass", action="store_true", help="pass --single-pass to the checker")
    parser.add_argument("--allow-accounting-changes", action="store_true",
                        help="record differences in charged work and peak capacity")
    parser.add_argument("--output", type=Path, help="write the summary and per-case counts as JSON")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    args.checker = args.checker.resolve(strict=True)
    events = args.events.split(",") if args.events else []
    arena = json.loads(args.results.read_bytes())
    inputs = {case["name"]: case for case in arena["tests"]}
    refs = {r["test"]: r for r in arena["results"] if r["checker"] == "kefir"}
    if len(inputs) != len(arena["tests"]) or inputs.keys() != refs.keys():
        parser.error("Arena must contain a Kefir reference for each distinct input")
    names = args.case if args.case is not None else list(inputs)
    if len(set(names)) != len(names) or set(names) - inputs.keys():
        parser.error("unknown or duplicate case")
    cases = sorted((inputs[n] for n in names), key=lambda case: -case["size"])
    binary_hash = digest(args.checker)
    start = monotonic()
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        results = list(pool.map(lambda c: check(c, refs[c["name"]], args, events), cases))
    elapsed = monotonic() - start
    # Verify corpus identity after timing so the runner itself never warms inputs.
    verify = monotonic()
    for case in cases:
        path = args.exports / (case["name"] + ".ndjson")
        if path.stat().st_size != case["size"] or digest(path) != case["sha256"]:
            raise ValueError(f"{path}: export differs from Arena")
    verification = monotonic() - verify
    counts = Counter()
    for row in results:
        counts.update(row["counts"])
    summary = dict(arena=arena["meta"]["git_revision"], checker_sha256=binary_hash,
                   cases=len(results), jobs=args.jobs, single_pass=args.single_pass, proof_threads=args.proof_threads, verification_seconds=verification,
                   elapsed_seconds=elapsed, outcomes=Counter(r["outcome"] for r in results),
                   counts=counts, accounting_changed=sum(bool(r["accounting_changes"]) for r in results),
                   minimum_coverage_percent={e: min(r["coverage_percent"][e] for r in results) for e in events})
    if args.output:
        args.output.write_text(json.dumps({**summary, "results": results}, indent=2) + "\n")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(str(error))
