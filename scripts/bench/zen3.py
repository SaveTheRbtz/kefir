"""Validate one release campaign. With a results directory, publish its README table."""
import argparse
import hashlib
import json
from collections import defaultdict
from math import fsum, isfinite
from pathlib import Path
import re

import arena
from variation import sample
from windows import math_cases
from windows.collect import ALLOCATOR, BUDGET_GIB, GIB, GRH_TIMEOUT, MEMORY, TRAINING, inventory, read, require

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
    "short-grh": "[Other Lean projects](https://github.com/lsernau/grh-lean)",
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
            if r["group"] == "arena":
                reports = r.pop("native_reports")
                exits = r.pop("case_exits")
                require(exits.keys() == reports.keys() == r.pop("case_usage").keys() == refs.keys(), path)
                require(r["bytes"] == sum(c["size"] for c in cases), path)
                for name, ref in refs.items():
                    require(exits[name] == ref["exit_code"] and reports[name]["resource_profile"] == r["resource_profile"], name)
                    arena.compare_report(name, reports[name], ref, published=True, allow_accounting_changes=True)
                r["report_sha256"] = digest(reports)
                r["judgment_sha256"] = digest({k: judgment(v) for k, v in reports.items()})
            else:
                report = r.pop("report")
                require(report["resource_profile"] == r["resource_profile"], path)
                r["report_sha256"] = digest(report)
                r["judgment_sha256"] = digest(judgment(report))
                r["report"] = {k: report[k] for k in ("outcome", "code", "checked_declarations", "accounting")}
        require(not r.pop("mismatches", []), path)
        r.pop("prior137", None)
        if "physical_cpus" in r:
            r["logical_cpus"] = r.pop("physical_cpus")
        rows.append(r)
    return dict(builds={str(BUDGET_GIB): info}, runs=rows)


def validate(data):
    builds = data["builds"]
    # Only the archived comparison predates the runtime limit.
    archived = set(builds) == {"16", "96"}
    require(archived or set(builds) == {str(BUDGET_GIB)}, "Expected one release")
    allocator = "Windows system" if archived else ALLOCATOR
    profiles = ({16: arena.STANDARD_PROFILES[25],
                 96: "sha256:b12b608ee324120c222efbd9405517b2e7fd804aaf01c9d474bd51b8c45b3b35"}
                if archived else {BUDGET_GIB: arena.ZEN3_PROFILE})
    for image in builds.values():
        require(image["mode"] == "pgo" and image["lto"] == "fat" and image["cpu"] == "znver3"
                and image["opt_level"] == 3 and image["codegen_units"] == 1 and image["overflow_checks"]
                and image["allocator"] == allocator and image["features"] == []
                and image["target"] == "x86_64-pc-windows-msvc",
                "Expected an optimized, uninstrumented PGO build")
        require(all(image.get(key, "").lower() == h for key, h in TRAINING.items()
                    if not archived or key != "arithmetic_sha256"), "Changed training inputs")
        for key in ("sha256", "profile_sha256", "source_archive_sha256"):
            require(re.fullmatch("[0-9a-fA-F]{64}", image[key]), key)
    for key in ("sha256", "profile_sha256", "source_manifest_id"):
        require(len({i[key].lower() for i in builds.values()}) == len(builds), f"Expected distinct {key}")
    revisions = {r["revision"] for r in data["runs"]}
    require(len(revisions) == 1 and re.fullmatch("[0-9a-f]{40}", next(iter(revisions))), "Mixed revisions")
    _, refs = arena.workload(read(arena.PINNED_RESULTS), arena_514=True)
    expected = inventory()
    groups = defaultdict(lambda: defaultdict(dict))
    for r in data["runs"]:
        group, name, block = r["group"], r["task"], r["block"]
        require(group in expected and name in expected[group], f"Unknown export {name}")
        pin = expected[group][name]
        require(re.fullmatch("[a-f0-9]{64}", r["input"]) and (not pin or r["input"] == pin), name)
        budget = 16 if archived and group != "grh" else BUDGET_GIB
        image = builds[str(budget)]
        require(r["budget"] == budget and r["binary"] == image["sha256"]
                and re.fullmatch("[0-9a-f]{64}", r["source"]) and r["source"][:12] == image["source_manifest_id"], name)
        blocks = groups[group][name]
        require(type(block) is int and block >= 0 and block not in blocks, f"Duplicate block for {name}")
        blocks[block] = r
        if group == "math" and pin is None:
            math_cases.verify_export(r.get("export"))
        if "status" in r:
            require(group == "grh" and r["status"] == "timeout" and r["limit_s"] == GRH_TIMEOUT
                    and "seconds" not in r, name)
            continue
        published = group == "arena"
        count = len(refs) if published else 1
        flags = ["--axiom-policy=allow-all-declared-axioms"]
        if not archived:
            flags.append(MEMORY)
        if published:
            flags.append("--reject-malformed-literals")
        require(r["file_scheduling"] == "shared" and r["proof_threads"] is None and r["options"] == flags
                and r["logical_cpus"] == 24 and r["jobs"] == min(count, r["logical_cpus"])
                and r["resource_profile"] == profiles[budget] and re.fullmatch("[a-f0-9]{64}", r["report_sha256"]), name)
        if "judgment_sha256" in r:
            require(re.fullmatch("[a-f0-9]{64}", r["judgment_sha256"]), name)
        require(isfinite(r["seconds"]) and r["seconds"] > 0 and 0 < r["median"] <= r["sampled_peak"] <= r["peak"]
                and r["samples"] > 0 and r["bytes"] > 0 and r["cpu_s"] > 0, name)
        if r["instructions"] is not None:
            require(r["instructions"] > 0 and r["matched"] == count
                    and r["trace_lost"] == r["buffers_lost"] == r["gaps"] == 0, name)
        if published:
            require(r["corpus"] == arena.ARENA_514 and r["oracle_sha256"] == arena.ORACLE_514
                    and r["reference"] == arena.KEFIR_514 and r["case_instructions"].keys() == refs.keys()
                    and sum(r["case_instructions"].values()) == r["instructions"]
                    and r["outcomes"] == {"accept": 273, "reject": 225, "input_error": 16}, name)
        else:
            report = r["report"]
            require(r["outcomes"] == {report["outcome"]: 1}, name)
            require(report["outcome"] in {"accept", "reject", "decline"}, name)
            if report["outcome"] == "accept":
                require(report["code"] == "checked" and int(report["accounting"]["input_bytes"]) == r["bytes"], name)
    return revisions.pop(), groups


def totals(tasks):
    """Sum the same successful inputs per complete pass. Never pool partial passes."""
    accepted = []
    for name, blocks in tasks.items():
        signatures = {(r["input"], r.get("status"), r.get("judgment_sha256", r.get("report_sha256")))
                      for r in blocks.values()}
        require(len(signatures) == 1, f"Inconsistent repeated check of {name}")
        row = next(iter(blocks.values()))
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
    result = f"{mean:,.1f}"
    if ci:
        radius = ci[1] - mean
        result += f" ± {radius:.1f}" if radius >= .05 else " ± <0.05"
    return result


def render(data):
    revision, groups = validate(data)
    header = ["## Zen 3 benchmarks", "",
              f"Ryzen 9 5900X · Windows · PGO + fat LTO · `{revision[:7]}`", "",
              "| Workload | Completed / tested | Check time (s) | Instructions (billions) | Peak RAM (GiB) |",
              "| --- | ---: | ---: | ---: | ---: |"]
    rows = []
    for group, tasks in groups.items():
        passed, runs = totals(tasks)
        coverage = f"{passed}/{len(tasks)}" if group != "arena" else "514/514"
        seconds = [r[0] for r in runs]
        insn = [r[1] / 1e9 if r[1] else None for r in runs]
        peak = f"{max(r[2] for r in runs)/GIB:.2f}" if runs else "—"
        if not passed and len(tasks) == 1:
            task, = tasks.values()
            row = next(iter(task.values()))
            reason = row.get("status") or row["report"]["outcome"]
            coverage += f" ({reason})"
        order = 0 if group == "arena" else 2 if group == "short-grh" else 1
        rows.append((order, -fsum(seconds) / max(1, len(seconds)),
                     f"| {LABELS[group]} | {coverage} | **{estimate(seconds)}** | {estimate(insn)} | {peak} |"))
    footer = ["", "Time and instructions sum completed checks. ± gives the 95% confidence interval.",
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
