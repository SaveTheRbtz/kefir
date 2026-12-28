#!/usr/bin/env python3
"""Compare two working Zen 3 revisions on identical sets of exports."""

import argparse
from collections import defaultdict
import csv
import json
from math import fsum, isfinite
from pathlib import Path
import re
from statistics import mean

from variation import estimate
from windows import math_cases


BENCH = Path(__file__).resolve().parent
CURRENT = BENCH / "evidence/graph-zen.csv"
PARENT, CANDIDATE = "17db52a", "2da6d19"
FORMAL = "anthropics/formal-math"
FORMAL_REVISION = "6bb031d7ecd6f25331359cd20e5d4333f389da9b"
GIB = 1 << 30
LABELS = {"arena": "Arena", "ns": "Navier–Stokes", "grh": "GRH"}
METRICS = {
    "seconds": (fsum, 1, 2),
    "instructions": (sum, 10**12, 4),
    "peak_bytes": (max, GIB, 2),
    "median_bytes": (mean, GIB, 2),
}


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def inventory():
    """Expected inputs, including exports that neither checker has seen yet."""
    folder = BENCH / "windows"
    fixed = json.loads((BENCH / "evidence/zen3.json").read_bytes())["inputs"]
    inputs = {key: {key: fixed[key]} for key in LABELS}
    published = json.loads((folder / "published.json").read_bytes())
    inputs["openai/math"] = {
        name: published.get(name, {}).get("sha256")
        for name in math_cases.names(folder / "jobs.csv")
    }
    # A comparator pins the source. Its export hash is only known after building it.
    with (folder / "formal-math.csv").open(newline="") as fp:
        inputs[FORMAL] = {r["case"]: None for r in csv.DictReader(fp)}
    with (folder / "mit-solutions.csv").open(newline="") as fp:
        for r in csv.DictReader(fp):
            inputs.setdefault(r["repo"], {})[r["case"]] = r["sha256"]
    return inputs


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


def verdict_changes(groups, before, after):
    """Make new failures visible even when that proof drops out of the timings."""
    changes = []
    for repo, group in groups.items():
        for name, blocks in group.items():
            transitions = {(p[before]["outcome"], p[after]["outcome"]) for p in blocks.values()}
            for old, new in sorted(transitions):
                if old != new:
                    changes.append(f"{repo} / {name} ({old} → {new})")
    return changes


def coverage(groups, before, after, *, measured_only=False):
    expected = inventory()
    check(groups.keys() <= expected.keys(), "unexpected repository")
    lines = [
        "| Workload | Paired / total | Both passed | Passes | Parent → candidate (s) | Paired change [95% CI] |",
        "| --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    for repo, inputs in expected.items():
        group = groups.get(repo, {})
        if measured_only and not group:
            continue
        for case, blocks in group.items():
            check(case in inputs, f"unexpected export {repo}/{case}")
            if inputs[case]:
                first = next(iter(blocks.values()))
                check(first[before]["input"] == inputs[case], f"wrong pinned input for {case}")
        excluded, common, results = summarize(group, before, after)
        seconds = change = "—"
        if total := results.get("seconds"):
            seconds = f"{total['baseline_mean']:.2f} → {total['candidate_mean']:.2f}"
            if total["change_percent_ci95"]:
                lo, hi = total["change_percent_ci95"]
                change = f"{total['change_percent']:+.2f}% [{lo:+.2f}, {hi:+.2f}]".replace("-", "−")
        lines.append(f"| {LABELS.get(repo, repo)} | {len(group)}/{len(inputs)} | "
                     f"{len(group) - len(excluded)} | {len(common)} | {seconds} | {change} |")
    if changes := verdict_changes(groups, before, after):
        lines.extend(["", f"<details><summary>Changed outcomes ({len(changes)})</summary>", "",
                      *(f"- {case}" for case in changes), "", "</details>"])
    return "\n".join(lines)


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


def math_progress(group, before, after):
    """Count distinct inputs once, even when the published subset ran more often."""
    inputs = inventory()["openai/math"]
    if not group:
        return f"No paired results yet for the {len(inputs)} OpenAI configurations."
    excluded, common, results = summarize(group, before, after)
    passed = group.keys() - excluded.keys()
    published = sum(bool(inputs[name]) for name in group)
    examples = {"ExtendedRiemannHypothesis", "ClassicalABC", "Schanuel"}
    highlights = ", including ERH, abc and Schanuel" if examples <= passed else ""
    lines = [
        f"**OpenAI math** · {len(group)} of {len(inputs)} configurations tested "
        f"({published} published, {len(group) - published} built from source).",
        f"Both builds accepted **{len(passed)} of {len(group)}**{highlights}.",
    ]
    if passed:
        seconds = results["seconds"]
        runs = "one pass" if len(common) == 1 else f"mean of {len(common)} passes"
        lines.append(f"Total time for those checks was **{seconds['baseline_mean']:.2f} → "
                     f"{seconds['candidate_mean']:.2f} s** ({runs}).")
    return "\n".join(lines)


def replace_section(text, name, body):
    start, end = f"<!-- {name}:start -->", f"<!-- {name}:end -->"
    check(text.count(start) == text.count(end) == 1, f"expected one {name} section")
    prefix, _, rest = text.partition(start)
    _, marker, suffix = rest.partition(end)
    check(marker, f"misordered {name} section")
    return f"{prefix}{start}\n{body}\n{end}{suffix}"


def project_totals(groups, revision):
    """Sum complete candidate passes, including proofs newly accepted on this build."""
    cases = [blocks for group in groups for blocks in group.values()]
    included = [blocks for blocks in cases
                if all(pair[revision]["outcome"] == "accept" for pair in blocks.values())]
    runs = []
    common = set.intersection(*(set(case) for case in included)) if included else set()
    for block in sorted(common):
        rows = [case[block][revision] for case in included]
        # Only report instructions when they cover every timed check.
        counts = [r.get("instructions") for r in rows]
        runs.append(dict(seconds=fsum(float(r["seconds"]) for r in rows),
                         instructions=sum(map(int, counts)) if all(counts) else None,
                         peak=max(int(r["peak_bytes"]) for r in rows)))
    return f"{len(included)}/{len(cases)}", runs


def readmes(groups, before, after):
    table = coverage(groups, before, after, measured_only=True)
    detail = BENCH / "README.md"
    report = detail.read_text()
    check(f"parent is `{before[:7]}` and the candidate is `{after[:7]}`" in report,
          "README revisions differ from the requested comparison")
    if "openai/math" in groups:
        table = math_progress(groups["openai/math"], before, after) + "\n\n" + table
    return {detail: replace_section(report, "paired", table)}


def load_pairs(path, parent, candidate):
    with path.open(newline="") as fp:
        rows = list(csv.DictReader(fp))
    revisions = {r["revision"] for r in rows}

    def resolve(prefix):
        matches = [v for v in revisions if v.startswith(prefix)]
        check(len(matches) == 1, f"expected one revision starting with {prefix}")
        return matches[0]

    before, after = resolve(parent), resolve(candidate)
    return pairs(rows, before, after), before, after


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path)
    parser.add_argument("before", help="full revision or unique prefix")
    parser.add_argument("after", help="full revision or unique prefix")
    parser.add_argument("--coverage", action="store_true",
                        help="check the pinned input inventory and show missing coverage")
    parser.add_argument("--write", action="store_true",
                        help="refresh paired coverage and OpenAI progress in the benchmark guide")
    args = parser.parse_args()
    groups, before, after = load_pairs(args.csv, args.before, args.after)
    if args.write:
        check(args.csv.resolve() == CURRENT,
              "refresh the READMEs from the published pair evidence")
        for path, content in readmes(groups, before, after).items():
            if path.read_text() != content:
                path.write_text(content)
        if not args.coverage:
            return
    if args.coverage:
        print(coverage(groups, before, after))
        return
    print(f"`{before[:7]}` → `{after[:7]}`. Paired changes show 95% intervals.\n")
    print("| Workload | Used / paired | Blocks | Total s | Total T instructions | Pass peak GiB | Mean median GiB |")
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
    if changes := verdict_changes(groups, before, after):
        print("\nChanged outcomes\n")
        print("\n".join(f"- {case}" for case in changes))


if __name__ == "__main__":
    main()
