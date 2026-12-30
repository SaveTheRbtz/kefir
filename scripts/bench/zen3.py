"""Validate one release campaign. With a results directory, publish its README table."""
import argparse
import hashlib
import json
from collections import Counter, defaultdict
from math import fsum, isfinite
from pathlib import Path
import re

import arena
from variation import sample
from windows import math_cases
from windows.collect import (ALLOCATOR, BUDGET_GIB, CODES, GIB, TIMEOUT, MEMORY, TRAINING,
                             inventory, project_inputs, read, records, require)

HERE = Path(__file__).resolve().parent
EVIDENCE = HERE / "evidence/zen3.json"
README = HERE.parents[1] / "README.md"
LABELS = {
    "arena": "Arena",
    "ns": "Navier–Stokes",
    "grh": "GRH",
    "formal": "[anthropics/formal-math](https://github.com/anthropics/formal-math/tree/6bb031d7ecd6f25331359cd20e5d4333f389da9b)",
    "math": "[openai/math](https://github.com/openai/math/tree/main/lean)",
    "fermat": "[Fermat’s Last Theorem](https://github.com/anthropics/fermats-last-theorem)",
    "alpoge": "[Alpoge](https://github.com/AndrewVSutherland/alpoge-anon-claude)",
    "shortgrh-compact": "[Short GRH, compact](https://github.com/lsernau/grh-lean)",
    "shortgrh-readable": "[Short GRH, readable](https://github.com/lsernau/grh-lean)",
}


def digest(report):
    return hashlib.sha256(json.dumps(report, sort_keys=True).encode()).hexdigest()


def judgment(report):
    costs = report["accounting"].copy()
    for key in arena.VARIABLE_COSTS:
        require(int(costs.pop(key)) >= 0, key)
    return dict(report, accounting=costs)


def collect(folder):
    """Check native reports before removing repeated data and machine-local paths."""
    info = read(folder / "build.json")
    info.pop("symbol_dir", None)
    cases, refs = arena.workload(read(arena.PINNED_RESULTS), arena_514=True)
    rows = []
    for path in sorted(folder.glob("*-[0-9]*.json")):
        r = read(path)
        require(path.stem == f"{r['task']}-{r['block']}", path)
        if r.get("status") != "timeout":
            reports = r.pop("native_reports", None) or {r["task"]: r["report"]}
            require(r["resource_profile"] == arena.ZEN3_PROFILE
                    and all(v["resource_profile"] == arena.ZEN3_PROFILE for v in reports.values()), path)
            require(Counter(v["outcome"] for v in reports.values()) == r["outcomes"], path)
            if r["group"] == "arena":
                require(reports.keys() == refs.keys() and r["bytes"] == sum(c["size"] for c in cases), path)
                if r["file_scheduling"] == "shared":
                    require(r.pop("case_usage").keys() == refs.keys()
                            and r.pop("case_exits") == {k: v["exit_code"] for k, v in refs.items()}, path)
                for name, ref in refs.items():
                    arena.compare_report(name, reports[name], ref, published=True, allow_accounting_changes=True)
            else:
                fields = ("outcome", "code", "checked_declarations", "accounting")
                compact = {n: {k: v[k] for k in fields} for n, v in reports.items()}
                r["report"] = compact if "members" in r else compact[r["task"]]
            if len(reports) == 1:
                report, = reports.values()
                r["report_sha256"] = digest(report)
                r["judgment_sha256"] = digest(judgment(report))
            else:
                r["report_sha256"] = digest(reports)
                r["judgment_sha256"] = digest({k: judgment(v) for k, v in reports.items()})
        require(not r.pop("mismatches", []), path)
        rows.append(r)
    return dict(builds={str(BUDGET_GIB): info}, runs=rows)


def validate(data):
    require(set(data["builds"]) == {str(BUDGET_GIB)}, "Expected one release")
    image = data["builds"][str(BUDGET_GIB)]
    require(image["mode"] == "pgo" and image["lto"] == "fat" and image["cpu"] == "znver3"
            and image["opt_level"] == 3 and image["codegen_units"] == 1 and image["overflow_checks"]
            and image["allocator"] == ALLOCATOR and image["features"] == []
            and image["target"] == "x86_64-pc-windows-msvc",
            "Expected an optimized, uninstrumented PGO build")
    require(all(image.get(key, "").lower() == h for key, h in TRAINING.items()), "Changed training inputs")
    for key in ("sha256", "profile_sha256", "source_archive_sha256"):
        require(re.fullmatch("[0-9a-fA-F]{64}", image[key]), key)
    revisions = {r["revision"] for r in data["runs"]}
    require(len(revisions) == 1 and re.fullmatch("[0-9a-f]{40}", next(iter(revisions))), "Mixed revisions")
    # Published campaigns keep their original profile across accounting revisions.
    profiles = {r["resource_profile"] for r in data["runs"] if "status" not in r}
    require(len(profiles) == 1 and profiles <= set(arena.ZEN3_PROFILES.values()), "Mixed or unknown profiles")
    _, refs = arena.workload(read(arena.PINNED_RESULTS), arena_514=True)
    expected = inventory()
    if "workloads" in image:
        trained = {**expected["arena"], **expected["library"], **expected["formal"],
                   **expected["ns"], **expected["short-grh"]}
        require(image["workloads"] == trained, "Unexpected PGO training workloads")
    projects = {r["case"]: f"[{r['project']}](https://github.com/{r['repository']}/tree/{r['revision']})"
                for r in records("projects.csv")}
    groups = defaultdict(lambda: defaultdict(dict))
    projects_by_input = {}
    for g, tasks in expected.items():
        for names in project_inputs(g, tasks):
            projects_by_input.update(dict.fromkeys(names, set(names)))
    covered = {}
    for r in data["runs"]:
        group, name, block = r["group"], r["task"], r["block"]
        require(group in expected and name in expected[group], f"Unknown export {name}")
        members = r.get("members", {name: r})
        if "members" in r:
            require(len(members) > 1 and name in members and members.keys() == projects_by_input[name]
                    and sum(c["size"] for c in members.values()) == r["bytes"]
                    and r["input"] == members[name]["input"], f"Incomplete project {name}")
        for n, member in members.items():
            pin = expected[group][n]
            require(re.fullmatch("[a-f0-9]{64}", member["input"]) and (not pin or member["input"] == pin), n)
            if group == "math" and pin is None:
                math_cases.verify_export(member.get("export"))
        require(r["budget"] == BUDGET_GIB and r["binary"] == image["sha256"]
                and re.fullmatch("[0-9a-f]{64}", r["source"]) and r["source"][:12] == image["source_manifest_id"], name)
        label = projects[name] if group == "library" else name if group == "short-grh" else group
        blocks = groups[label][name]
        require(type(block) is int and block >= 0 and block not in blocks, f"Duplicate block for {name}")
        blocks[block] = r
        for n in members:
            owner = (name, "members" in r)
            require(covered.setdefault(n, owner) == owner, f"Duplicate input {n}")
        if "status" in r:
            require(r["status"] == "timeout" and r["limit_s"] == TIMEOUT
                    and "seconds" not in r, name)
            continue
        published = group == "arena"
        single = r["file_scheduling"] == "single-process"
        count = len(refs) if published and not single else 1
        flags = ["--axiom-policy=allow-all-declared-axioms", MEMORY]
        if published:
            flags.append("--reject-malformed-literals")
        require((single or (r["file_scheduling"] == "shared" and "members" not in r))
                and r["proof_threads"] is None and r["options"] == flags
                and r["logical_cpus"] == 24 and r["jobs"] == min(count, r["logical_cpus"])
                and re.fullmatch("[a-f0-9]{64}", r["report_sha256"]), name)
        if "judgment_sha256" in r:
            require(re.fullmatch("[a-f0-9]{64}", r["judgment_sha256"]), name)
        require(isfinite(r["seconds"]) and r["seconds"] > 0 and 0 < r["median"] <= r["sampled_peak"] <= r["peak"]
                and r["samples"] > 0 and r["bytes"] > 0 and r["cpu_s"] > 0, name)
        if r["instructions"] is not None:
            require(r["instructions"] > 0 and r["matched"] == count
                    and r["trace_lost"] == r["buffers_lost"] == r["gaps"] == 0, name)
        if published:
            require(r["corpus"] == arena.ARENA_514 and r["oracle_sha256"] == arena.ORACLE_514
                    and r["reference"] == arena.KEFIR_514
                    and r["outcomes"] == {"accept": 273, "reject": 225, "input_error": 16}, name)
            if single:
                require(r["process_exit"] == 1 and "case_instructions" not in r, name)
            else:
                require(r["case_instructions"].keys() == refs.keys()
                        and sum(r["case_instructions"].values()) == r["instructions"], name)
        else:
            reports = r["report"] if "members" in r else {name: r["report"]}
            require(reports.keys() == members.keys()
                    and Counter(v["outcome"] for v in reports.values()) == r["outcomes"], name)
            for n, report in reports.items():
                require(report["outcome"] in CODES, n)
                if report["outcome"] == "accept":
                    size = members[n]["size"] if "members" in r else r["bytes"]
                    require(report["code"] == "checked" and int(report["accounting"]["input_bytes"]) == size, n)
            if single:
                require(r["process_exit"] == max(CODES[k] for k in r["outcomes"]), name)
    for name in covered:
        require(projects_by_input[name] <= covered.keys(), f"Incomplete project {name}")
    return revisions.pop(), groups


def totals(tasks):
    """Sum the same successful inputs per complete pass. Never pool partial passes."""
    accepted = []
    for name, blocks in tasks.items():
        signatures = {(digest(r.get("members", r["input"])), r.get("status"), r.get("judgment_sha256", r.get("report_sha256")))
                      for r in blocks.values()}
        require(len(signatures) == 1, f"Inconsistent repeated check of {name}")
        row = next(iter(blocks.values()))
        if "members" in row:
            require(len(tasks) == 1, "Mixed project measurements")
            if row.get("status") == "timeout":
                return 0, []
            passed = row["outcomes"].get("accept", 0)
            if passed != len(row["members"]):
                return passed, []
            return passed, [(r["seconds"], r["instructions"], r["peak"]) for r in blocks.values()]
        if row.get("status") != "timeout" and (row["group"] == "arena" or row["outcomes"] == {"accept": 1}):
            accepted.append(blocks)
    if not accepted:
        return 0, []
    indices = set.intersection(*(set(b) for b in accepted))
    require(indices, "No complete pass over accepted inputs")
    passes = []
    for index in sorted(indices):
        rows = [b[index] for b in accepted]
        insn = [r["instructions"] for r in rows]
        passes.append((fsum(r["seconds"] for r in rows), sum(insn) if all(insn) else None,
                       max(r["peak"] for r in rows)))
    return len(accepted), passes


def estimate(values):
    if not values or None in values:
        return "—"
    mean, _, ci = sample(values)
    if not ci:
        return f"{mean:,.1f}"
    radius = ci[1] - mean
    digits = 2 if radius < .05 else 1
    return f"{mean:,.{digits}f} ± {radius:,.{digits}f}"


def render(data):
    revision, groups = validate(data)
    header = ["## Zen 3 benchmarks", "",
              f"Ryzen 9 5900X · Windows · 96 GiB limit · PGO + fat LTO · `{revision[:7]}`", "",
              "| Workload | Completed / tested | Check time (s) | Instructions (billions) | Peak RAM (GiB) |",
              "| --- | ---: | ---: | ---: | ---: |"]
    rows = []
    for group, tasks in groups.items():
        passed, runs = totals(tasks)
        first = next(iter(next(iter(tasks.values())).values()))
        count = len(first.get("members", tasks))
        coverage = f"{passed}/{count}" if group != "arena" else "514/514"
        seconds = [r[0] for r in runs]
        insn = [r[1] / 1e9 if r[1] else None for r in runs]
        peak = f"{max(r[2] for r in runs)/GIB:.2f}" if runs else "—"
        if not passed and count == 1:
            task, = tasks.values()
            row = next(iter(task.values()))
            reason = row.get("status") or row["report"]["outcome"]
            coverage += f" ({reason})"
        rows.append((group != "arena", -fsum(seconds) / max(1, len(seconds)),
                     f"| {LABELS.get(group, group)} | {coverage} | **{estimate(seconds)}** | {estimate(insn)} | {peak} |"))
    footer = ["", "Times and instructions are totals per pass. ± gives the 95% confidence interval across repeated passes.",
              "[Revisions, coverage and counters](scripts/bench/README.md#zen-3-comparison)"]
    return "\n".join(header + [row for _, _, row in sorted(rows)] + footer)


def update(text, table):
    marker, end = "<!-- zen3:start -->", "<!-- zen3:end -->"
    require(text.count(marker) == text.count(end) == 1 and text.index(marker) < text.index(end),
            "Expected a single Zen 3 table")
    return text.split(marker)[0] + marker + "\n" + table + "\n" + end + text.split(end)[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", nargs="?", type=Path)
    args = parser.parse_args()
    data = collect(args.directory) if args.directory else read(EVIDENCE)
    measured = {r["group"] for r in data["runs"]}
    require({"arena", "formal", "ns"} <= measured, "Missing the repeated release checks")
    before = README.read_text()
    after = update(before, render(data))
    if args.directory:
        # A later sync of the same release may extend a campaign, never shrink it.
        if EVIDENCE.exists():
            def keys(batch):
                return {(r["revision"], r["task"], r["block"]) for r in batch["runs"]}
            previous = keys(read(EVIDENCE))
            current = keys(data)
            if previous & current:
                require(previous <= current, "Refusing to drop measured inputs")
        EVIDENCE.write_text(json.dumps(data, indent=2) + "\n")
        README.write_text(after)
    else:
        require(before == after, "README differs from the measured release")


if __name__ == "__main__":
    main()
