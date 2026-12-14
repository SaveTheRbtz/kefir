#!/usr/bin/env python3
"""Render the pinned Zen 3 comparison from fresh whole-run measurements."""

import argparse
from collections import defaultdict
from datetime import datetime
import json
from math import isfinite
from pathlib import Path
import re

from variation import sample

ROOT = Path(__file__).resolve().parents[2]
EVIDENCE = Path("scripts/bench/evidence/zen3.json")
START = "<!-- zen3:start -->"
END = "<!-- zen3:end -->"
FORK = "1f97d53babb48aca46f3d17bd309da23c978d17e"
TASKS = {"arena": "Arena", "ns": "NS", "grh": "GRH"}
GIB = 1 << 30


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def interval(values, unit, digits):
    """Use the whole check, never an individual time sample, as a replicate."""
    if not values or None in values:
        return "—"
    check(all(isfinite(v) and v > 0 for v in values), "invalid observation")
    mean, _, ci = sample([v / unit for v in values])
    if ci is None:
        return f"{mean:.{digits}f}"
    radius = ci[1] - mean
    if 0 < radius < 0.5 * 10 ** -digits:
        return f"{mean:.{digits}f} ± <{10 ** -digits:.{digits}f}"
    return f"{mean:.{digits}f} ± {radius:.{digits}f}"


def revisions(data):
    current = data["current"]
    if isinstance(current, str):  # Single-build Windows snapshot
        current = dict.fromkeys(TASKS, current)
    check(data["original"] == FORK and set(current) == set(TASKS), "wrong branch point or tasks")
    for rev in current.values():
        check(rev != FORK and re.fullmatch("[0-9a-f]{40}", rev), "invalid revision")
    return current


def groups(data):
    current = revisions(data)
    trials = defaultdict(list)
    stops = {}
    seen = set()
    for i, row in enumerate(data["trials"] + data.get("timeouts", [])):
        task, rev = row["task"], row["revision"]
        check(task in TASKS and rev in (FORK, current[task]), "unexpected trial")
        budget = 96 if task == "grh" else 16
        key = task, rev, row["block"]
        check(key not in seen, "duplicate trial")
        seen.add(key)
        check(row["input"] == data["inputs"][task], "mixed inputs")
        check(row["budget"] == budget, "mixed budgets")
        binary = data["images"][row["binary"]]
        check(binary["source"] == row["source"] and binary["revision"] == rev
              and binary["budget"] == budget, "wrong binary")
        check(binary["mode"] == "pgo" and binary["lto"] == "fat" and binary["opt_level"] == 3
              and binary["cpu"] == "znver3" and binary["profile_sha256"]
              and binary["features"] == ([] if rev == FORK else ["short-graph-hash", "large-graph-cache"]),
              "unqualified build")
        check(binary["codegen_units"] == 1 and binary["overflow_checks"]
              and binary["target"] == "x86_64-pc-windows-msvc"
              and binary["allocator"] == "Windows system"
              and re.fullmatch(r"[A-Fa-f0-9]{64}", binary["profile_sha256"]),
              "wrong codegen, target or profile")
        if i >= len(data["trials"]):
            check(task == "grh" and row["status"] == "timeout" and row["exit_code"] != 0
                  and (task, rev) not in stops, "ambiguous timeout")
            start, last, end = (datetime.fromisoformat(row[k])
                                for k in ("started", "last_sample", "runner_exit"))
            check(start.tzinfo and start < last <= end, "invalid timeout interval")
            check(all(t["binary"] == row["binary"] and t["block"] < row["block"]
                      and datetime.fromisoformat(t["utc"]) < start
                      for t in trials[task, rev]), "inconsistent trials before timeout")
            stops[task, rev] = int((last - start).total_seconds())
            continue
        check(row["period"] == 0.05, "mixed protocols")
        options = ["--axiom-policy=allow-all-declared-axioms"]
        if task != "arena" and rev != FORK:
            options.append("--single-pass")
        check(row["options"] == options and row["jobs"] == ([2, 22] if task == "arena" else [1, 0]),
              "different arguments or file scheduling")
        check(0 < row["median"] <= row["peak"] and row["samples"] >= 2, "invalid memory series")
        processes = 278 if task == "arena" else 1
        if row["instructions"] is not None:
            check(not (row["trace_lost"] or row["buffers_lost"] or row["gaps"])
                  and row["matched"] == processes, "incomplete counter coverage")
        check(not row["mismatches"], "Arena report mismatch")
        if task == "arena":
            check(row["outcomes"] == {"accept": 162, "reject": 116}, "incomplete Arena")
        else:
            report = row["report"]
            check(row["outcomes"] == {report["outcome"]: 1}, "wrong outcome")
            check(report["outcome"] in ("accept", "reject", "decline"), "nonterminal result")
            if report["outcome"] == "accept":
                check(int(report["accounting"]["input_bytes"]) == data["bytes"][task], "short input")
        trials[task, rev].append(row)
    return trials, stops


def render(data):
    trials, stops = groups(data)
    lines = [
        START, "## Zen 3 benchmarks", "",
        "Ryzen 9 5900X on Windows, PGO and fat LTO. "
        f"Each workload lists fork `{FORK[:7]}` then the measured branch revision. "
        "Means ± 95% CI across completed runs.", "",
        "| Workload | Revision | Result | Runs | Wall (s) | Instructions (T) | Peak (GiB) | Median (GiB) |",
        "| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    for task, label in TASKS.items():
        for rev in (FORK, revisions(data)[task]):
            rows = trials[task, rev]
            if not rows and (task, rev) in stops:
                elapsed = stops[task, rev]
                lines.append(f"| {label} | {rev[:7]} | timeout | 0 | ≥{elapsed:,} | — | — | — |")
                continue
            if rows:
                check(len({r["binary"] for r in rows}) == 1, "mixed images")
                check(len({r["resource_profile"] for r in rows}) == 1, "mixed resource profiles")
                if task == "arena":
                    result = "278/278"
                else:
                    states = {(r["report"]["outcome"], r["report"]["code"]) for r in rows}
                    check(len(states) == 1, "different final results")
                    result, code = states.pop()
                    if result == "decline" and code == "resource.storage":
                        result = "decline (storage)"
                    if (task, rev) in stops:
                        result += f" + timeout ≥{stops[task, rev]:,} s"
            else:
                result = "pending"
            values = [interval([r[k] for r in rows], unit, digits)
                      for k, unit, digits in (("seconds", 1, 1), ("instructions", 1e12, 3),
                                              ("peak", GIB, 2), ("median", GIB, 2))]
            lines.append("| " + " | ".join([label, rev[:7], result, str(len(rows)), *values]) + " |")
    lines.extend([
        "", "Managed limits are 96 GiB for GRH and 16 GiB elsewhere. "
        "Working sets are sampled every 50 ms for medians and the Arena peak. NS and GRH use OS peaks. "
        "Instructions include system work during checker time slices. "
        "A decline measures time to refusal. A timeout gives a lower bound. One run has no interval. "
        "[Method](scripts/bench/README.md#zen-3-comparison) · "
        f"[Runs]({EVIDENCE.as_posix()})", END,
    ])
    return "\n".join(lines)


def merge(data, snapshot, task):
    """Replace only the arms reported in this workload's latest snapshot."""
    check(all(data[k][task] == snapshot[k][task] for k in ("inputs", "bytes")), "input changed")
    current = revisions(data).copy()
    incoming = revisions(snapshot)
    trials = [r for r in snapshot["trials"] if r["task"] == task]
    stops = [r for r in snapshot.get("timeouts", []) if r["task"] == task]
    fresh = trials + stops
    check(fresh and all(r["revision"] in (FORK, incoming[task]) for r in fresh), "unexpected series")
    changed = {FORK if r["revision"] == FORK else current[task] for r in fresh}

    def replaced(row):
        return row["task"] == task and row["revision"] in changed

    def start(r):
        return datetime.fromisoformat(r["started"] if r.get("status") == "timeout" else r["utc"])

    for rev in changed:
        before = {start(r) for r in data["trials"] + data.get("timeouts", [])
                  if replaced(r) and r["revision"] == rev}
        after = {start(r) for r in fresh
                 if (r["revision"] == FORK) == (rev == FORK)}
        check(not before or before <= after or min(after) > max(before), "stale snapshot")
    if current[task] in changed:
        current[task] = incoming[task]
    images = data["images"].copy()
    for row in fresh:
        key = row["binary"]
        image = snapshot["images"][key]
        check(images.setdefault(key, image) == image, "conflicting build receipts")
    result = dict(data, current=current, images=images,
                  trials=[r for r in data["trials"] if not replaced(r)] + trials,
                  timeouts=[r for r in data.get("timeouts", []) if not replaced(r)] + stops)
    render(result)
    return result


def update(text, section):
    check(text.count(START) == text.count(END) == 1, "expected one benchmark section")
    before, _, rest = text.partition(START)
    _, sep, after = rest.partition(END)
    check(sep, "misordered markers")
    return before + section + after


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="refresh the README section")
    parser.add_argument("--import-task", nargs=2, metavar=("TASK", "SNAPSHOT"))
    args = parser.parse_args()
    path = ROOT / "README.md"
    current = path.read_text()
    evidence = ROOT / EVIDENCE
    data = json.loads(evidence.read_bytes())
    if args.import_task:
        task, source = args.import_task
        if not args.write or task not in TASKS:
            parser.error("--import-task needs --write and a valid workload")
        data = merge(data, json.loads(Path(source).read_bytes()), task)
    updated = update(current, render(data))
    if args.write:
        if args.import_task:
            evidence.write_text(json.dumps(data, indent=2) + "\n")
        path.write_text(updated)
    elif updated != current:
        raise SystemExit("refresh README.md with scripts/bench/zen3.py --write")


if __name__ == "__main__":
    main()
