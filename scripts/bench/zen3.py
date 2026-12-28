#!/usr/bin/env python3
"""Render the pinned Zen 3 comparison from fresh whole-run measurements."""

import argparse
import csv
from collections import defaultdict
from dataclasses import dataclass
from datetime import datetime
import json
from math import fsum, isfinite
from pathlib import Path
import re
from statistics import mean

import arena
from variation import sample
from windows import math_cases
from zen3_pairs import (BENCH, CANDIDATE, CURRENT, FORMAL, FORMAL_REVISION, GIB, PARENT,
                        check, coverage, inventory, load_pairs, project_totals, readmes)

ROOT = Path(__file__).resolve().parents[2]
EVIDENCE = Path("scripts/bench/evidence/zen3.json")
MATH = Path("scripts/bench/evidence/zen3-math.json")
START = "<!-- zen3:start -->"
END = "<!-- zen3:end -->"
FORK = math_cases.FORK
OPENAI = f"[openai/math](https://github.com/openai/math/tree/{math_cases.REVISION}/lean)"
FORMAL_LINK = f"[{FORMAL}](https://github.com/{FORMAL}/tree/{FORMAL_REVISION})"
ALPOGE = "AndrewVSutherland/alpoge-anon-claude"
FERMAT = "anthropics/fermats-last-theorem"
SHORT_GRH = "lsernau/grh-lean"
TASKS = {"arena": "Arena", "ns": "Navier–Stokes", "grh": "GRH"}
OTHER = "Other Lean projects"
METRICS = (("seconds", 1, 1), ("instructions", 1e12, 3), ("peak", GIB, 2), ("median", GIB, 2))
HEADINGS = "Wall time (s) | Instructions (T) | Peak RAM (GiB) | Median RAM (GiB)"


def interval(values, unit, digits):
    """Use the whole check, never an individual time sample, as a replicate."""
    if not values or None in values:
        return "—"
    mean, _, ci = sample([v / unit for v in values])
    point = f"{mean:,.{digits}f}"
    if ci is None:
        return point
    radius = ci[1] - mean
    if 0 < radius < 0.5 * 10 ** -digits:
        return f"{point} ± <{10 ** -digits:.{digits}f}"
    return f"{point} ± {radius:,.{digits}f}"


def revisions(data):
    current = data["current"]
    if isinstance(current, str):  # Single-build Windows snapshot
        current = dict.fromkeys(TASKS, current)
    check(data["original"] == FORK and set(current) == set(TASKS), "wrong branch point or tasks")
    for rev in current.values():
        check(rev != FORK and re.fullmatch("[0-9a-f]{40}", rev), "invalid revision")
    return current


def check_breakdown(row, arena_names):
    """Validate optional per-process counters against the whole Arena run."""
    for field in ("case_usage", "case_instructions"):
        if field not in row:
            continue  # Older images have suite totals only.
        cases = row[field]
        if arena_names is None:
            arena_names = set(cases)
        check(len(cases) == 278 and cases.keys() == arena_names, "mixed Arena exports")
        if field == "case_instructions":
            check(all(type(n) is int and n > 0 for n in cases.values())
                  and sum(cases.values()) == row["instructions"], "invalid per-export counts")
        else:
            check(all(isfinite(v["cpu_s"]) and v["cpu_s"] >= 0
                      and type(v["read_bytes"]) is int and v["read_bytes"] >= 0
                      for v in cases.values())
                  and fsum(v["cpu_s"] for v in cases.values()) == row.get("cpu_s")
                  and sum(v["read_bytes"] for v in cases.values()) == row.get("read_bytes"),
                  "invalid per-export process totals")
    return arena_names


def check_image(binary, rev):
    # Archived receipts predate the single retention policy.
    features = ([],) if rev == FORK else (["short-graph-hash"], ["short-graph-hash", "large-graph-cache"])
    check(binary["mode"] == "pgo" and binary["lto"] == "fat" and binary["opt_level"] == 3
          and binary["cpu"] == "znver3" and binary["profile_sha256"]
          and binary["features"] in features,
          "unqualified build")
    check(binary["codegen_units"] == 1 and binary["overflow_checks"]
          and binary["target"] == "x86_64-pc-windows-msvc"
          and binary["allocator"] == "Windows system"
          and re.fullmatch(r"[A-Fa-f0-9]{64}", binary["profile_sha256"]),
          "wrong codegen, target or profile")


def groups(data, current=None, *, timeout_tasks=("grh",)):
    if current is None:
        current = revisions(data)
    trials = defaultdict(list)
    stops = {}
    seen = set()
    arena_names = None
    schedules = {}
    for i, row in enumerate(data["trials"] + data.get("timeouts", [])):
        task, rev = row["task"], row["revision"]
        check(task in current and rev in (FORK, current[task]), "unexpected trial")
        budget = 96 if task == "grh" else 16
        key = task, rev, row["block"]
        check(key not in seen, "duplicate trial")
        seen.add(key)
        check(row["input"] == data["inputs"][task], "mixed inputs")
        check(row["budget"] == budget, "mixed budgets")
        binary = data["images"][row["binary"]]
        check(binary["source"] == row["source"] and binary["revision"] == rev
              and binary["budget"] == budget, "wrong binary")
        check_image(binary, rev)
        if i >= len(data["trials"]):
            check(task in timeout_tasks and row["status"] == "timeout" and row["exit_code"] != 0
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
        for field, _, _ in METRICS:
            value = row[field]
            if field != "instructions" or value is not None:
                check(isfinite(value) and value > 0, "invalid observation")
        options = ["--axiom-policy=allow-all-declared-axioms"]
        if task != "arena" and rev != FORK:
            options.append("--single-pass")
        # Archived runs recorded separate foreground and background slots.
        policy = row.get("file_scheduling")
        check(policy in (None, "shared") and schedules.setdefault(task, policy) == policy,
              "mixed file scheduling")
        jobs = (24 if task == "arena" else 1) if policy else ([2, 22] if task == "arena" else [1, 0])
        check(row["options"] == options and row["jobs"] == jobs,
              "different arguments or file scheduling")
        check(0 < row["median"] <= row["peak"] and row["samples"] >= 2, "invalid memory series")
        processes = 278 if task == "arena" else 1
        if row["instructions"] is not None:
            check(not (row["trace_lost"] or row["buffers_lost"] or row["gaps"])
                  and row["matched"] == processes, "incomplete counter coverage")
        check(not row["mismatches"], "Arena report mismatch")
        if task == "arena":
            check(row["outcomes"] == {"accept": 162, "reject": 116}, "incomplete Arena")
            arena_names = check_breakdown(row, arena_names)
        else:
            report = row["report"]
            check(row["outcomes"] == {report["outcome"]: 1}, "wrong outcome")
            check(report["outcome"] in ("accept", "reject", "decline"), "nonterminal result")
            if report["outcome"] == "accept":
                check(int(report["accounting"]["input_bytes"]) == data["bytes"][task], "short input")
        trials[task, rev].append(row)
    return trials, stops


def change(current, base):
    """Compare unrounded means. Missing counter coverage invalidates that metric."""
    if not base or None in base:
        return ""
    difference = 100 * (mean(current) / mean(base) - 1)
    if difference == 0:
        return " (0%)"
    if abs(difference) < 1:
        return " (<1% lower)" if difference < 0 else " (<1% higher)"
    sign = "−" if difference < 0 else "+"
    return f" ({sign}{abs(difference):.0f}%)"


@dataclass
class Comparison:
    label: str
    revision: str
    result: str
    runs: list
    base: list

    def summary(self):
        if not self.runs or self.result.startswith(("decline", "reject")):
            return f"| {self.label} | {self.result} | — | — | — |"
        cells = []
        for key, unit, digits in METRICS:
            values = [r[key] for r in self.runs]
            if not values or None in values:
                cells.append("—")
                continue
            value = f"{mean(values) / unit:,.{digits}f}"
            if key == "seconds":
                value = f"**{value}**"
            cells.append(value + change(values, [r[key] for r in self.base]))
        return "| " + " | ".join([self.label, *cells]) + " |"

    def details(self):
        values = [interval([r[k] for r in self.runs], unit, digits) for k, unit, digits in METRICS]
        return "| " + " | ".join([self.label, f"`{self.revision[:7]}`", self.result,
                                  str(len(self.runs)), *values]) + " |"


def verdict(rows):
    if not rows:
        return "pending"
    states = {(r["report"]["outcome"], r["report"]["code"]) for r in rows}
    check(len(states) == 1, "different final results")
    result, code = states.pop()
    return "decline (storage)" if (result, code) == ("decline", "resource.storage") else result


def math_summary(data):
    """Count each build's successes, then time the same proofs on both."""
    jobs = math_cases.names(ROOT / "scripts/bench/windows/jobs.csv")
    published = json.loads((ROOT / "scripts/bench/windows/published.json").read_bytes())
    check(data["corpus"] == math_cases.REVISION and data["original"] == FORK, "wrong corpus or fork")
    rev = data["current"]
    check(rev != FORK and re.fullmatch("[0-9a-f]{40}", rev), "invalid math revision")
    builds = (FORK, rev)
    trials, _ = groups(data, dict.fromkeys(jobs, rev))
    accepted = {}
    sources = {}
    for row in data["trials"]:
        name = row["task"]
        check(row["config"] == jobs[name]["config"] and row["corpus"] == data["corpus"],
              "wrong math configuration")
        check(row["size"] == data["bytes"][name] and re.fullmatch("[0-9a-f]{64}", row["input"]),
              "wrong math input")
        if name in published:
            check("export" not in row, "published download marked as a local build")
            check(row["input"] == published[name]["sha256"], "wrong published solution")
        else:
            source = row.get("export")
            math_cases.verify_export(source)
            check(sources.setdefault(name, source) == source, "different export builds")
        if row["report"]["outcome"] == "accept":
            count = int(row["report"]["checked_declarations"])
            check(count > 0 and accepted.setdefault(name, count) == count,
                  "different solution declaration counts")
        check(isinstance(row["block"], int) and row["block"] >= 0, "invalid block")
    for group in trials.values():
        check(len({(r["report"]["outcome"], r["report"]["code"]) for r in group}) == 1,
              "inconsistent math verdicts")
    for build in builds:
        rows = [r for r in data["trials"] if r["revision"] == build]
        check(len({r["binary"] for r in rows}) <= 1, "mixed math builds")
        check(len({r["resource_profile"] for r in rows}) <= 1, "mixed math profiles")
    # Each export has weight one per complete pass on both builds.
    # Extra repetitions of individual proofs stay in the raw evidence.
    by_case = {(name, build): {r["block"]: r for r in trials[name, build]}
               for name in jobs for build in builds}
    paired = {name for name in jobs if all(0 in by_case[name, b] for b in builds)}
    common = {name for name in paired if all(r["report"]["outcome"] == "accept"
              for b in builds for r in trials[name, b])}
    blocks = set.intersection(*(set(by_case[n, b]) for n in common for b in builds)) if common else set()

    def passes(build):
        result = []
        for block in sorted(blocks):
            runs = [by_case[name, build][block] for name in common]
            # These are separate sequential checks. Add their elapsed times
            # before computing intervals or comparing builds.
            values = {}
            for key, _, _ in METRICS:
                samples = [r[key] for r in runs]
                aggregate = fsum if key == "seconds" else mean
                values[key] = aggregate(samples) if None not in samples else None
            values["pass_peak"] = max(r["peak"] for r in runs)
            result.append(values)
        return result

    result = f"{len(common)}/{len(paired)} accepted by both" if paired else "pending"
    note = f"Both builds tested {len(paired)} of {len(jobs)} OpenAI exports."
    if common:
        note += (f" For the {len(common)} both accepted, time is the total."
                 " Instructions and RAM are per-export means.")
    return Comparison(OPENAI, rev, result, passes(rev), passes(FORK)), note


def source_progress(data):
    catalog = ROOT / "scripts/bench/windows"
    jobs = math_cases.names(catalog / "jobs.csv")
    library = math_cases.library_jobs(catalog / "library-roots.txt")
    built = math_cases.compiled_modules(jobs | library, data["trials"], data.get("source_builds", {}))
    solutions = {job["solution_module"] for job in jobs.values()}
    extra = {job["solution_module"] for job in library.values()}
    return (f"OpenAI source builds cover {len(built & solutions)}/{len(solutions)} solution modules "
            f"and {len(built & extra)}/{len(extra)} additional library roots.")


def published_arena(data, members, *, automatic=False):
    """Reconcile every process with the current reference and whole-run counters."""
    cases, refs = arena.workload(json.loads(arena.PINNED_RESULTS.read_bytes()), arena_514=True)
    expected = {}
    for case in cases:
        name = case["name"]
        ref = refs[name]
        report = json.loads(ref["stdout"])
        expected[name] = (case["sha256"], ref["exit_code"], report["outcome"], report["code"])
    check(data["task"] == "arena514" and data["budget"] == 16
          and data["bytes"] == sum(c["size"] for c in cases)
          and arena.PUBLICATIONS_514.get(data["corpus"]) == (data["reference"], data["oracle_sha256"])
          and data["reference_profile"] == arena.PROFILE_514
          and data["resource_profile"] in arena.LOCAL_PROFILES_514
          and data["classifications"] == {"accept": 273, "reject": 225, "input_error": 16}
          and data["verdicts"] == {"accept": 273, "reject": 241}, "wrong Arena reference")
    rev = data["revision"]
    build = data["build"]
    check_image(build, rev)
    check(re.fullmatch("[a-f0-9]{40}", rev) and data["binary"] == build["sha256"]
          and data["source"][:12] == build["source_manifest_id"]
          and data["source_archive_sha256"] == build["source_archive_sha256"].lower()
          and data["release_bundle"]["revision"] == rev, "wrong Arena build")
    trials = data["trials"]
    options = ["--axiom-policy=allow-all-declared-axioms", "--reject-malformed-literals"]
    if automatic:
        check(data["proof_threads"] == "default" and data["cpu_count"] == 24
              and data["process_mask"] == data["system_mask"] == (1 << 24) - 1,
              "missing Zen 3 processors")
    else:
        options.append("--proof-threads=8")
    policy = data.get("file_scheduling")
    check(policy is None or (policy == "shared" and automatic), "wrong Arena policy")
    jobs = data["cpu_count"] if policy else [2, 22]
    blocks = [{} for _ in trials]
    for member in members:
        name, block = member["name"], int(member["block"])
        check(1 <= block <= len(blocks) and name not in blocks[block - 1], "invalid Arena block")
        result = member["input"], int(member["exit"]), member["outcome"], member["code"]
        check(expected.get(name) == result, f"wrong Arena input or result for {name}")
        counts = int(member["instructions"]), float(member["cpu_s"])
        check(counts[0] > 0 and isfinite(counts[1]) and counts[1] >= 0, "invalid process counters")
        blocks[block - 1][name] = counts
    check(len(trials) == 4 and len(set(data["trial_sha256"])) == 4, "expected four Arena passes")
    for row, block in zip(trials, blocks):
        check(row["options"] == options and row["jobs"] == jobs
              and row.get("file_scheduling") == policy, "wrong Arena arguments")
        check(0 < row["median"] <= row["peak"] and row["samples"] > 2
              and isfinite(row["seconds"]) and row["seconds"] > 0, "invalid Arena observations")
        check(row["matched"] == len(cases) and block.keys() == expected.keys()
              and row["trace_lost"] == row["buffers_lost"] == row["gaps"] == 0
              and sum(v[0] for v in block.values()) == row["instructions"]
              and fsum(v[1] for v in block.values()) == row["cpu_s"], "incomplete Arena counters")
    return Comparison("Arena", rev, f"{len(cases)}/{len(cases)}", trials, [])


def arena_series():
    def load(suffix):
        path = BENCH / f"evidence/zen3-arena-514{suffix}"
        data = json.loads(path.with_suffix(".json").read_bytes())
        with path.with_suffix(".csv").open(newline="") as members:
            result = published_arena(data, csv.DictReader(members), automatic=bool(suffix))
        return result, data["binary"]

    automatic, image = load("-auto")
    fixed, control = load("")
    check(image == control and automatic.revision == fixed.revision, "mixed Arena builds")
    return automatic, fixed


def comparisons_for(data, math):
    current = revisions(data)
    trials, stops = groups(data, current)
    comparisons = []
    for task, label in TASKS.items():
        rev = current[task]
        runs = trials[task, rev]
        base = trials[task, FORK] if task != "grh" else []
        for rows in (base, runs):
            if rows:
                check(len({r["binary"] for r in rows}) == 1, "mixed images")
                check(len({r["resource_profile"] for r in rows}) == 1, "mixed resource profiles")
        if task == "arena":
            result = "278/278" if runs else "pending"
        else:
            result = verdict(runs)
            if verdict(base) != "accept":
                base = []
        if (task, rev) in stops:
            timeout = f"timeout ≥{stops[task, rev]:,} s"
            result = f"{result} + {timeout}" if runs else timeout
        comparisons.append(Comparison(label, rev, result, runs, base))
    note = ""
    if math:
        extra, note = math_summary(math)
        comparisons.append(extra)
    return comparisons, note


def project_snapshot(data, repo):
    """A complete project on one build can supply a total without a paired delta."""
    revision = data["current"]
    inputs = inventory()[repo]
    check(re.fullmatch("[0-9a-f]{40}", revision) and revision != FORK, "invalid project revision")
    check(data["inputs"] == inputs and all(inputs.values()), "expected all pinned project inputs")
    trials, stops = groups(data, dict.fromkeys(inputs, revision))
    check(not stops and trials.keys() == {(name, revision) for name in inputs},
          "incomplete project snapshot")
    cases = defaultdict(dict)
    for (name, _), rows in trials.items():
        for row in rows:
            check(row["repo"] == repo and row["size"] == data["bytes"][name],
                  "wrong project or input size")
            cases[name][row["block"]] = {revision: dict(
                outcome=row["report"]["outcome"], seconds=row["seconds"],
                instructions=row["instructions"], peak_bytes=row["peak"])}
    return {repo: cases}, revision


def project_rows(*history):
    """Give the larger suites their own intervals once a complete pass exceeds 30 s."""
    remaining = set().union(*(repo.keys() for repo, _ in history)) - TASKS.keys()

    def complete_pass(names):
        # New source builds can arrive out of order. Each published row
        # must cover its previous inputs, all on one checker revision.
        source = {}
        rev = None
        for candidate, revision in history:
            if all(n in candidate and source.get(n, {}).keys() <= candidate[n].keys()
                   for n in names):
                source, rev = candidate, revision
        check(rev is not None, "no single revision covers these projects")
        result, runs = project_totals([source[n] for n in names], rev)
        return rev, result, runs

    for name, label in (("openai/math", OPENAI), (FORMAL, FORMAL_LINK),
                        (ALPOGE, f"[Alpoge](https://github.com/{ALPOGE})"),
                        (FERMAT, f"[Fermat’s Last Theorem](https://github.com/{FERMAT})")):
        if name in remaining:
            rev, result, runs = complete_pass([name])
            if runs and mean(r["seconds"] for r in runs) > 30:
                yield Comparison(label, rev, result, runs, [])
                remaining.remove(name)
    if remaining:
        rev, result, runs = complete_pass(sorted(remaining))
        yield Comparison(OTHER, rev, result, runs, [])


def overview(comparisons, current=None):
    """Only completed checks belong in the headline totals."""
    version = f" · `{current[:7]}`" if current else ""
    lines = [
        START, "## Zen 3 benchmarks", "",
        f"Ryzen 9 5900X · Windows · PGO + fat LTO{version}", "",
        "| Workload | Completed / tested | Check time (s) | Instructions (billions) | Peak RAM (GiB) |",
        "| --- | ---: | ---: | ---: | ---: |",
    ]

    def order(row):
        # Pin Arena and the aggregate. Sort the rest by unrounded wall time.
        return row.label != TASKS["arena"], row.label == OTHER, -mean(r["seconds"] for r in row.runs)

    completed = (row for row in comparisons
                 if row.runs and not row.result.startswith(("decline", "reject")))
    for row in sorted(completed, key=order):
        count = row.result.split()[0] if "/" in row.result else "1/1"
        times = [r["seconds"] for r in row.runs]
        instructions = interval([r.get("instructions") for r in row.runs], 10**9, 1)
        peak = mean(r.get("pass_peak", r["peak"]) for r in row.runs) / GIB
        label = row.label
        if current and row.revision != current:
            label += f" (`{row.revision[:7]}`)"
        lines.append(f"| {label} | {count} | **{interval(times, 1, 1)}** | {instructions} | {peak:.2f} |")
    lines.extend(["", "Time and instructions sum completed checks. ± gives the 95% confidence interval.",
                  "[Revisions, coverage and counters](scripts/bench/README.md#zen-3-comparison)", END])
    return "\n".join(lines)


def render(data, math=None):
    return detailed_table(*comparisons_for(data, math), math)


def detailed_table(comparisons, note, math):
    lines = [
        START,
        f"Ryzen 9 5900X · Windows · PGO + fat LTO · Percent change from `{FORK[:7]}` in parentheses", "",
        f"| Workload | {HEADINGS} |",
        "| --- | ---: | ---: | ---: | ---: |",
        *(c.summary() for c in comparisons), "",
    ]
    if note:
        lines.extend([note, ""])
    lines.extend([
        "<details>", "<summary>Measured builds, coverage and 95% confidence intervals</summary>", "",
        f"| Workload | Build | Result | Runs | {HEADINGS} |",
        "| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |",
        *(c.details() for c in comparisons), "",
        *([source_progress(math), ""] if math else []),
        "Values are means ± 95% CI. One run has no interval. Percentages compare unrounded "
        "means. GRH runs only on the branch with a two-hour limit and 96 GiB. Other checks "
        "use 16 GiB.", "",
        "[Arena 514](evidence/zen3-arena-514-auto.json) · [Per-export counters](evidence/zen3-arena-514-auto.csv) · "
        "[Eight workers](evidence/zen3-arena-514.json) · [Per-export counters](evidence/zen3-arena-514.csv) · "
        "[Arena 278, NS and GRH](evidence/zen3.json)"
        + (" · [OpenAI math](evidence/zen3-math.json)" if math else ""),
        "", "</details>", END,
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
    sources = parser.add_mutually_exclusive_group()
    sources.add_argument("--import-task", nargs=2, metavar=("TASK", "SNAPSHOT"))
    sources.add_argument("--import-math", type=Path, metavar="SNAPSHOT")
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
    math = json.loads((ROOT / MATH).read_bytes()) if (ROOT / MATH).exists() else None
    if args.import_math:
        if not args.write:
            parser.error("--import-math needs --write")
        incoming = json.loads(args.import_math.read_bytes())
        check(incoming["trials"], "empty math snapshot")
        if math:
            check(math.get("source_builds", {}).keys() <= incoming.get("source_builds", {}).keys(),
                  "missing source build receipts")
            key = lambda r: (r["task"], r["revision"], r["block"])
            new = {key(r): r for r in incoming["trials"]}
            for old in math["trials"]:
                if old["revision"] in (FORK, incoming["current"]):
                    check(new.get(key(old)) == old, "missing or changed math run")
        math = incoming
    detail = BENCH / "README.md"
    report = detail.read_text()
    groups_by_repo, before, after = load_pairs(CURRENT, PARENT, CANDIDATE)
    paired = readmes(groups_by_repo, before, after)[detail]
    rows, note = comparisons_for(data, math)
    # The original fork did not complete the current sets of proofs. Keep
    # its smaller matched cohort in the guide and omit an unmatched delta.
    recent, parent, latest = load_pairs(BENCH / "evidence/graph-wrapper-zen.csv", CANDIDATE, "8b77ab3")
    check(parent == after, "mismatched Zen 3 comparison revisions")
    published, control = arena_series()
    rows[0].label = "Arena (278)"
    fresh, base, rev = load_pairs(BENCH / "evidence/zen3-refresh.csv", "83add0d", "f052539")
    # Verify repository and case identities, including prebuilt export hashes.
    coverage(fresh, base, rev)
    formal, previous, current_formal = load_pairs(BENCH / "evidence/zen3-formal.csv", rev, "1b9a59a")
    check(formal.keys() == {FORMAL} and formal[FORMAL].keys() == inventory()[FORMAL].keys(),
          "incomplete formal-math comparison")
    coverage(formal, previous, current_formal)
    snapshots = (
        project_snapshot(json.loads((BENCH / f"evidence/zen3-{name}.json").read_bytes()), repo)
        for name, repo in (("fermat", FERMAT), ("short-grh", SHORT_GRH), ("alpoge", ALPOGE))
    )
    projects = project_rows((groups_by_repo, after), (recent, latest), (fresh, rev),
                            (formal, current_formal), *snapshots)
    updated = update(current, overview([published, *rows[1:len(TASKS)], *projects], published.revision))
    published.label = "Arena (514, auto)"
    control.label = "Arena (514, 8 workers)"
    rows[:0] = [published, control]
    updated_report = update(paired, detailed_table(rows, note, math))
    if args.write:
        if args.import_task:
            evidence.write_text(json.dumps(data, indent=2) + "\n")
        if args.import_math:
            (ROOT / MATH).write_text(json.dumps(math, indent=2) + "\n")
        if updated != current:
            path.write_text(updated)
        if updated_report != report:
            detail.write_text(updated_report)
    elif updated != current or updated_report != report:
        raise SystemExit("refresh the READMEs with scripts/bench/zen3.py --write")


if __name__ == "__main__":
    main()
