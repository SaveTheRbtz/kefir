#!/usr/bin/env python3
"""Reproduce the Intel Arena review from the published paired observations."""

from collections import Counter, defaultdict
import csv
from math import fsum, isclose
from pathlib import Path

from variation import estimate, summarize_change, target_margin

SHARES = (0.01, 0.05, 0.1)


def evidence(name):
    with (Path(__file__).parent / "evidence" / f"{name}.csv").open(newline="") as f:
        yield from csv.DictReader(f)


def experiments():
    axes = {row["experiment"]: row["axis"]
            for source in ("retrospective-effects", "retrospective-later")
            for row in evidence(source)}
    axes.update({"1365B": "schedule", "1377B": "primitive", "1379B": "schedule",
                 "1380B": "schedule", "1390B": "schedule", "1397B": "layout"})
    groups = defaultdict(lambda: defaultdict(dict))
    for source, single in (("retrospective-runs", None), ("value-bindings-arena", "1065"),
                           ("value-scope-arena", "1116"), ("value-graph-trials", None),
                           ("retrospective-replay", None), ("value-graph-integrated", "1350"),
                           ("retrospective-recheck-arena", None)):
        for row in evidence(source):
            group = single or row.get("group") or row["experiment"]
            block, arm = row["block"], row["arm"]
            # The first archive assigns a stable number to observations reused
            # across groups. The two later tables both include group 1214.
            key = row.get("run") or (group, block, arm)
            # Instructions and RSS are used only as ratios within a group.
            observation = dict(key=key, wall=float(row["wall_s"]), cpu=float(row["cpu_s"]),
                               ins=row.get("ins_g", row.get("instructions", row.get("ins"))),
                               peak=row.get("peak_gib", row.get("peak_rss_kib", row.get("peak_kib"))))
            if groups[group][block].setdefault(arm, observation) != observation:
                raise ValueError(f"conflicting observation in {group} {block} {arm}")

    pairs = {}
    for group, blocks in groups.items():
        arms = next(iter(blocks.values())).keys()
        if "A" not in arms or len(blocks) < 2 or any(x.keys() != arms for x in blocks.values()):
            raise ValueError(f"incomplete blocks in {group}")
        for arm in sorted(arms - {"A"}):
            pairs[group + arm] = [(x["A"], x[arm]) for x in blocks.values()]
    if pairs.keys() != axes.keys():
        raise ValueError(f"unmatched labels or observations: {pairs.keys() ^ axes.keys()}")
    return axes, pairs


def at_control_rate(blocks):
    """Price each candidate's instructions at its own control's CPU cost.

    Counts may be in billions or individual instructions. Use only ratios
    within a pair. The residual includes any CPU time outside the counter.
    """
    priced, residual = [], []
    for before, after in blocks:
        if not before["ins"] or not after["ins"]:
            return None
        ratio = float(after["ins"]) / float(before["ins"])
        predicted = before["cpu"] * ratio
        priced.append((before["cpu"], predicted))
        residual.append(after["cpu"] - predicted)
    return priced, summarize_change(residual)


def margin(samples, target, fraction):
    lo, hi = target_margin(samples, target, fraction)["mean_ci95"]
    return "clear" if lo > 0 else "short" if hi < 0 else "uncertain"


def review(axes, pairs):
    # Split each run's cost among the comparisons that use it. Keep the
    # entire observation in every paired estimate, including shared controls.
    uses = Counter(x["key"] for blocks in pairs.values() for pair in blocks for x in pair)
    durations = {}
    for name, blocks in pairs.items():
        result = dict(name=name, axis=axes[name], seconds=0.0)
        for pair in blocks:
            for x in pair:
                if durations.setdefault(x["key"], x["wall"]) != x["wall"]:
                    raise ValueError("a reused observation has conflicting durations")
                result["seconds"] += x["wall"] / uses[x["key"]]
        for metric in ("ins", "cpu", "wall", "peak"):
            if any(not x[metric] for pair in blocks for x in pair):
                result[metric] = None
                continue
            samples = [(float(a[metric]), float(b[metric])) for a, b in blocks]
            low, high = estimate(samples)["change_percent_ci95"]
            result[metric] = "lower" if high < 0 else "higher" if low > 0 else "uncertain"
            if metric in ("cpu", "wall"):
                target = 480 if metric == "cpu" else 60
                result[metric + "_margin"] = margin(samples, target, 0.1)
        fixed = at_control_rate(blocks)
        if fixed is not None:
            priced, residual = fixed
            result["fixed"] = {f: margin(priced, 480, f) for f in SHARES}
            low, high = residual["mean_ci95"]
            result["residual"] = "lower" if high < 0 else "higher" if low > 0 else "uncertain"
        yield result


def main():
    axes, pairs = experiments()
    results = list(review(axes, pairs))
    times = {x["key"]: x["wall"] for blocks in pairs.values() for pair in blocks for x in pair}
    assert isclose(fsum(times.values()), fsum(r["seconds"] for r in results))
    print(f"{len(times)} runs, {fsum(times.values()) / 3600:.3f} hours")
    print("Decision | Trials | Minutes | Instructions | CPU | Wall | Peak RSS")
    for axis in sorted(set(axes.values())) + ["all"]:
        rows = [r for r in results if axis == "all" or r["axis"] == axis]
        counts = []
        for metric in ("ins", "cpu", "wall", "peak"):
            c = Counter(r[metric] for r in rows)
            counts.append(f"{c['lower']} / {c['higher']}")
        print(axis, len(rows), round(fsum(r["seconds"] for r in rows) / 60, 1), *counts, sep=" | ")
    for metric in ("cpu_margin", "wall_margin"):
        for outcome in ("clear", "short", "uncertain"):
            rows = [r for r in results if r[metric] == outcome]
            print(metric, outcome, len(rows), round(fsum(r["seconds"] for r in rows) / 60, 1),
                  *(r["name"] for r in rows))
    cuts = [r for r in results if r["ins"] == "lower"]
    print(f"At control CPU cost per instruction, {len(cuts)} instruction reductions")
    print("Share of CPU gap | Clear | Uncertain | Short | Minutes short | CPU fell despite shortfall")
    for fraction in SHARES:
        c = Counter(r["fixed"][fraction] for r in cuts)
        short = [r for r in cuts if r["fixed"][fraction] == "short"]
        print(f"{fraction:.0%}", c["clear"], c["uncertain"], c["short"],
              round(fsum(r["seconds"] for r in short) / 60, 1),
              sum(r["cpu"] == "lower" for r in short), sep=" | ")
    for outcome in ("lower", "higher", "uncertain"):
        names = [r["name"] for r in cuts if r["residual"] == outcome]
        print("CPU relative to prediction", outcome, len(names), *names)


if __name__ == "__main__":
    main()
