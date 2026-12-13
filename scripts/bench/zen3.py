#!/usr/bin/env python3
"""Render the pinned Zen 3 comparison from fresh whole-run measurements."""

import argparse
from collections import defaultdict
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
TASKS = {"arena": "Arena", "grh": "GRH", "ns": "NS"}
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


def groups(data):
    trials = defaultdict(list)
    seen = set()
    check(data["original"] == FORK and data["current"] != FORK, "wrong branch point")
    for rev in (data["original"], data["current"]):
        check(re.fullmatch("[0-9a-f]{40}", rev), "invalid revision")
    for row in data["trials"]:
        task, rev = row["task"], row["revision"]
        check(rev in (data["original"], data["current"]) and task in TASKS, "unexpected trial")
        budget = 96 if task == "grh" else 16
        key = task, rev, row["block"]
        check(key not in seen, "duplicate trial")
        seen.add(key)
        check(row["input"] == data["inputs"][task], "mixed inputs")
        check(row["budget"] == budget and row["period"] == 0.05, "mixed protocols")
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
    return trials


def render(data):
    trials = groups(data)
    lines = [
        START, "## Zen 3 benchmarks", "",
        "Ryzen 9 5900X on Windows, PGO and fat LTO. "
        f"Fork `{FORK[:7]}` and measured branch `{data['current'][:7]}`. "
        "Means ± 95% CI across fresh runs.", "",
        "| Workload | Revision | Result | Runs | Wall (s) | Instructions (T) | Peak (GiB) | Median (GiB) |",
        "| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    for task, label in TASKS.items():
        for role in ("original", "current"):
            rows = trials[task, data[role]]
            if rows:
                check(len({r["binary"] for r in rows}) == 1, "mixed images")
                check(len({r["resource_profile"] for r in rows}) == 1, "mixed resource profiles")
                if task == "arena":
                    result = "278/278"
                else:
                    states = {(r["report"]["outcome"], r["report"]["code"]) for r in rows}
                    check(len(states) == 1, "different final results")
                    result = states.pop()[0]
            else:
                result = "pending"
            values = [interval([r[k] for r in rows], unit, digits)
                      for k, unit, digits in (("seconds", 1, 1), ("instructions", 1e12, 3),
                                              ("peak", GIB, 2), ("median", GIB, 2))]
            lines.append("| " + " | ".join([label, data[role][:7], result, str(len(rows)), *values]) + " |")
    lines.extend([
        "", "Managed limits are 96 GiB for GRH and 16 GiB elsewhere. "
        "Working sets are sampled every 50 ms for medians and the Arena peak. NS and GRH use OS peaks. "
        "Instructions include system work during checker time slices. "
        "A decline measures time to stop. One run has no interval. "
        "[Method](scripts/bench/README.md#zen-3-comparison) · "
        f"[Runs]({EVIDENCE.as_posix()})", END,
    ])
    return "\n".join(lines)


def update(text, section):
    check(text.count(START) == text.count(END) == 1, "expected one benchmark section")
    before, _, rest = text.partition(START)
    _, sep, after = rest.partition(END)
    check(sep, "misordered markers")
    return before + section + after


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="refresh the README section")
    args = parser.parse_args()
    path = ROOT / "README.md"
    current = path.read_text()
    updated = update(current, render(json.loads((ROOT / EVIDENCE).read_bytes())))
    if args.write:
        path.write_text(updated)
    elif updated != current:
        raise SystemExit("refresh README.md with scripts/bench/zen3.py --write")


if __name__ == "__main__":
    main()
