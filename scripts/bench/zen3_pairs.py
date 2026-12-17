#!/usr/bin/env python3
"""Compare two working Zen 3 revisions on identical sets of exports."""

import argparse
from collections import defaultdict
import csv
from math import fsum, isfinite
from pathlib import Path
import re
from statistics import mean

from variation import estimate
from zen3 import GIB, check


METRICS = {
    "seconds": (fsum, 1, 2),
    "instructions": (sum, 10**12, 4),
    "peak_bytes": (mean, GIB, 2),
    "median_bytes": (mean, GIB, 2),
}


def pairs(rows, before, after):
    """Validate the compact export of the Windows receipts and index pairs."""
    check(before != after, "need two revisions")
    images, inputs, counts = {}, {}, {}
    cases = defaultdict(lambda: defaultdict(dict))
    for r in rows:
        repo, name = r["repo"], r["case"]
        revision = r["revision"]
        check(revision in (before, after), "unexpected revision")
        for field in ("input", "image"):
            check(re.fullmatch("[a-fA-F0-9]{64}", r[field]), f"invalid {field} hash")
        check(inputs.setdefault(name, (repo, r["input"])) == (repo, r["input"]), f"mixed inputs for {name}")
        # Only the original GRH workload uses the 96 GiB binaries.
        key = revision, repo == "grh"
        check(images.setdefault(key, r["image"]) == r["image"], "mixed binaries")
        block = int(r["block"])
        pair = cases[repo][name].setdefault(block, {})
        check(block >= 1 and revision not in pair, "duplicate or invalid block")
        pair[revision] = r
        outcome = r["outcome"]
        check(outcome in ("accept", "matched", "decline", "reject", "timeout"), "unexpected outcome")
        check((outcome == "matched") == (repo == "arena"), "only Arena can match a suite")
        if outcome == "accept":
            n = int(r["declarations"])
            check(n > 0 and n == counts.setdefault(name, n), f"different declaration counts for {name}")
        if outcome in ("accept", "matched"):
            for field in METRICS:
                if field == "instructions" and not r[field]:
                    continue
                check(isfinite(float(r[field])) and float(r[field]) > 0, f"invalid {field}")
            check(float(r["median_bytes"]) <= float(r["peak_bytes"]), "invalid working set")
    for group in cases.values():
        for name, blocks in group.items():
            for pair in blocks.values():
                check(len(pair) == 2 and {r["slot"] for r in pair.values()} == {"1", "2"},
                      f"incomplete pair for {name}")
                check(pair[before]["image"] != pair[after]["image"], "identical images")
    return cases


def summarize(group, before, after):
    """A replicate is one whole pass through the common successful cases."""
    included, excluded = {}, {}
    for name, blocks in group.items():
        states = {r["outcome"] for pair in blocks.values() for r in pair.values()}
        if states <= {"accept", "matched"}:
            included[name] = blocks
        else:
            excluded[name] = sorted(states)
    if not included:
        return excluded, [], {}
    common = sorted(set.intersection(*(set(blocks) for blocks in included.values())))
    check(common, "no common complete block")
    results = {}
    for field, (aggregate, unit, _) in METRICS.items():
        observations = []
        for block in common:
            trials = [blocks[block] for blocks in included.values()]
            if any(not r[field] for t in trials for r in t.values()):
                break
            parse = int if field == "instructions" else float
            observations.append(tuple(aggregate(parse(t[arm][field]) for t in trials) / unit
                                      for arm in (before, after)))
        else:
            results[field] = estimate(observations)
    return excluded, common, results


def cell(field, results):
    if field not in results:
        return "—"
    s = results[field]
    digits = METRICS[field][2]
    value = f"{s['baseline_mean']:.{digits}f} → {s['candidate_mean']:.{digits}f}"
    if s["change_percent_ci95"]:
        lo, hi = s["change_percent_ci95"]
        value += f" ({s['change_percent']:+.2f}% [{lo:+.2f}, {hi:+.2f}])"
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path)
    parser.add_argument("before", help="full revision or unique prefix")
    parser.add_argument("after", help="full revision or unique prefix")
    args = parser.parse_args()
    with args.csv.open(newline="") as fp:
        rows = list(csv.DictReader(fp))
    revisions = {r["revision"] for r in rows}

    def resolve(prefix):
        matches = [v for v in revisions if v.startswith(prefix)]
        check(len(matches) == 1, f"expected one revision starting with {prefix}")
        return matches[0]

    before, after = resolve(args.before), resolve(args.after)
    groups = pairs(rows, before, after)
    print(f"`{before[:7]}` → `{after[:7]}`. Paired changes show 95% intervals.\n")
    print("| Workload | Used / paired | Blocks | Total s | Total T instructions | Mean peak GiB | Mean median GiB |")
    print("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    skipped = []
    for repo, group in groups.items():
        excluded, common, results = summarize(group, before, after)
        counts = f"{len(group) - len(excluded)}/{len(group)}"
        cells = [repo, counts, str(len(common)), *(cell(field, results) for field in METRICS)]
        print("| " + " | ".join(cells) + " |")
        skipped.extend(f"- {repo} / {name} ({', '.join(states)})" for name, states in excluded.items())
    if skipped:
        print("\nExcluded from totals\n")
        print("\n".join(skipped))


if __name__ == "__main__":
    main()
