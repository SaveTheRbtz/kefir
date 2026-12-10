#!/usr/bin/env python3
"""Estimate paired changes from fresh Arena benchmark reports."""

import argparse
from hashlib import sha256
import json
from math import expm1, log, sqrt
from pathlib import Path
from statistics import fmean, stdev
import sys


# Two-sided 95% Student critical values, rounded up. Above 30 degrees of
# freedom the last entry gives a conservative interval.
T95 = (12.707, 4.303, 3.183, 2.777, 2.571, 2.447, 2.365, 2.307, 2.263, 2.229,
       2.201, 2.179, 2.161, 2.145, 2.132, 2.120, 2.110, 2.101, 2.094, 2.087,
       2.080, 2.074, 2.069, 2.064, 2.060, 2.056, 2.052, 2.049, 2.046, 2.043)


def sample(values):
    n = len(values)
    mean = fmean(values)
    if n < 2:
        return mean, None, None
    sd = stdev(values, xbar=mean)
    radius = T95[min(n - 1, len(T95)) - 1] * sd / sqrt(n)
    return mean, sd, [mean - radius, mean + radius]


def estimate(observations):
    before, after = zip(*observations)
    changes = [b - a for a, b in observations]
    baseline, baseline_sd, baseline_ci = sample(before)
    candidate, candidate_sd, candidate_ci = sample(after)
    difference, _, difference_ci = sample(changes)
    result = dict(baseline_mean=baseline, baseline_sd=baseline_sd, baseline_mean_ci95=baseline_ci,
                  candidate_mean=candidate, candidate_sd=candidate_sd, candidate_mean_ci95=candidate_ci,
                  difference=difference, difference_ci95=difference_ci)
    if min(before) > 0 and min(after) > 0:
        log_ratio, _, limits = sample([log(b / a) for a, b in observations])
        result.update(change_percent=100 * expm1(log_ratio),
                      change_percent_ci95=[100 * expm1(x) for x in limits] if limits else None)
    return result


def measurements(rows, seconds):
    def metric(fn):
        return estimate([(fn(a), fn(b)) for a, b in rows])

    events = rows[0][0]["counts"].keys()
    if any(row["counts"].keys() != events for pair in rows for row in pair):
        raise ValueError("perf event sets differ across runs")
    report = {seconds: metric(lambda r: r[seconds]), "counts": {}, "counts_per_second": {}}
    for event in events:
        report["counts"][event] = metric(lambda r: r["counts"][event])
        report["counts_per_second"][event] = metric(lambda r: r["counts"][event] / r[seconds])
    coverage = "coverage_percent" if seconds == "seconds" else "minimum_coverage_percent"
    if events and all(coverage in row for pair in rows for row in pair):
        report["minimum_coverage_percent"] = {
            event: min(row[coverage][event] for pair in rows for row in pair) for event in events
        }
    return report


def process_pool(run):
    elapsed = run["elapsed_seconds"]
    rows = run["results"]
    occupied = sum(r["seconds"] for r in rows)
    pool = dict(mean_active_checkers=occupied / elapsed)
    if run.get("jobs") is not None:
        pool["unoccupied_slot_seconds"] = max(0.0, run["jobs"] * elapsed - occupied)
    if rows and all("start_seconds" in row for row in rows):
        # The last process can start after all its peers have finished. In
        # that case only its own duration contributes to the terminal tail.
        ends = sorted((r["start_seconds"] + r["seconds"], r["start_seconds"]) for r in rows)
        end, start = ends[-1]
        previous_end = ends[-2][0] if len(ends) > 1 else start
        pool["last_checker_alone_seconds"] = end - max(start, previous_end)
    return pool


def summarize(pairs):
    seen = set()
    for pair in pairs:
        for run in pair:
            if "run_id" in run:
                if run["run_id"] in seen:
                    raise ValueError("a run appears more than once in this comparison")
                seen.add(run["run_id"])
    first = pairs[0][0]
    by_case = {row["name"]: [] for row in first["results"]}
    if len(by_case) != first["cases"]:
        raise ValueError("case count does not match distinct case names")
    configurations = []
    for index in range(2):
        config = {k: pairs[0][index].get(k) for k in
                  ("checker_sha256", "jobs", "proof_threads", "single_pass", "cpus", "environment")}
        if any(any(pair[index].get(k) != v for k, v in config.items()) for pair in pairs):
            raise ValueError("checker or configuration changed within one comparison arm")
        configurations.append(config)
    outcomes = {r["name"]: r["outcome"] for r in first["results"]}
    for pair in pairs:
        cases = []
        for run in pair:
            rows = {r["name"]: r for r in run["results"]}
            if (run["arena"] != first["arena"] or run["cases"] != len(by_case)
                    or len(run["results"]) != len(by_case)
                    or {name: r["outcome"] for name, r in rows.items()} != outcomes):
                raise ValueError("Arena revision, cases or outcomes differ across runs")
            cases.append(rows)
        for name in by_case:
            by_case[name].append((cases[0][name], cases[1][name]))
    suite = measurements(pairs, "elapsed_seconds")
    pools = [(process_pool(a), process_pool(b)) for a, b in pairs]
    suite["process_pool"] = {
        key: estimate([(a[key], b[key]) for a, b in pools])
        for key in pools[0][0] if all(key in a and key in b for a, b in pools)
    }
    system = first.get("system_counters", {})
    if any(row.get("system_counters", {}).keys() != system.keys()
           for pair in pairs for row in pair):
        raise ValueError("system event sets differ across runs")
    if system:
        suite["system_counters"] = {}
    for event, baseline in system.items():
        unit = baseline["unit"]
        if any(row["system_counters"][event]["unit"] != unit for p in pairs for row in p):
            raise ValueError(f"system counter unit differs for {event}")
        totals = [[r["system_counters"][event]["value"] for r in p] for p in pairs]
        rates = [[v / r["elapsed_seconds"] for v, r in zip(values, p)]
                 for values, p in zip(totals, pairs)]
        suite["system_counters"][event] = dict(unit=unit, total=estimate(totals),
                                               per_second=estimate(rates))
        if all("coverage_percent" in row["system_counters"][event] for p in pairs for row in p):
            suite["system_counters"][event]["minimum_coverage_percent"] = min(
                row["system_counters"][event]["coverage_percent"] for p in pairs for row in p)
    return dict(pairs=len(pairs), cases=first["cases"], arena=first["arena"],
                baseline=configurations[0], candidate=configurations[1], suite=suite,
                by_case={name: measurements(rows, "seconds") for name, rows in by_case.items()})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pair", type=Path, nargs=2, action="append", default=[], metavar=("BASE", "CAND"),
                        help="one independently measured baseline and candidate report")
    parser.add_argument("--batch", type=Path, action="append", default=[],
                        help="include all trials from a saved paired Arena run")
    parser.add_argument("--reference-arm", default="baseline", help="reference run in each saved batch")
    parser.add_argument("--arm", default="candidate", help="run to compare with the reference in each batch")
    parser.add_argument("--output", type=Path, help="include all per-case estimates in this JSON file")
    args = parser.parse_args()
    if not (args.batch or args.pair):
        parser.error("supply --pair or --batch")
    if args.reference_arm == args.arm:
        parser.error("select two distinct runs for the comparison")
    if not args.batch and (args.reference_arm, args.arm) != ("baseline", "candidate"):
        parser.error("--reference-arm and --arm select runs from --batch")
    paths = [p.resolve() for p in args.batch] + [p.resolve() for pair in args.pair for p in pair]
    if len(set(paths)) != len(paths):
        parser.error("each observation needs a separate run report")
    def identify(run):
        # Early reports predate run IDs. Import copies of the same saved
        # observation with one identity, irrespective of their file names.
        if "run_id" not in run:
            data = json.dumps(run, sort_keys=True, separators=(",", ":")).encode()
            run["run_id"] = sha256(data).hexdigest()
        return run

    pairs = [[identify(json.loads(p.read_bytes())) for p in pair] for pair in args.pair]
    for path in args.batch:
        trials = json.loads(path.read_bytes())["trials"]
        if not trials:
            parser.error(f"{path} contains no paired trials")
        for trial in trials:
            for name in (args.reference_arm, args.arm):
                if not isinstance(trial.get(name), dict):
                    parser.error(f"{path} has no run named {name!r} in a trial")
            pairs.append((identify(trial[args.reference_arm]), identify(trial[args.arm])))
    summary = summarize(pairs)
    if args.output:
        args.output.write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps({k: v for k, v in summary.items() if k != "by_case"}, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError) as error:
        sys.exit(str(error))
