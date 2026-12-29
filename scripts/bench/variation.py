#!/usr/bin/env python3
"""Estimate paired changes, two-factor interactions or means from fresh Arena reports."""

import argparse
from collections import Counter
from hashlib import sha256
import json
from math import expm1, floor, fsum, isfinite, log, log10, sqrt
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


def absolute_estimate(observations):
    mean, sd, ci = sample([value for value, in observations])
    return dict(mean=mean, sd=sd, mean_ci95=ci)


CROSS_ARMS = ("neither", "first", "second", "both")


def crossed_estimate(observations):
    """Keep each four-run block intact, including covariance between the effects."""
    alone, together = zip(*((b - a, d - c) for a, b, c, d in observations))

    def effect(values):
        mean, _, interval = sample(values)
        return dict(mean=mean, mean_ci95=interval)

    return dict(without_second=effect(alone), with_second=effect(together),
                interaction=effect([y - x for x, y in zip(alone, together)]))


def instruction_denominators(events):
    for event in events:
        # Keep the PMU and perf modifiers of the numerator. A process can
        # measure both user and kernel events or multiple CPU PMUs.
        parts = event.split("/")
        if len(parts) == 3:
            denominator = f"{parts[0]}/instructions/{parts[2]}"
        elif len(parts) == 1:
            _, separator, modifiers = event.partition(":")
            denominator = "instructions" + separator + modifiers
        else:
            continue
        if denominator != event and denominator in events:
            yield event, denominator


def instruction_rates(rows, statistic):
    rates = {}
    for event, denominator in instruction_denominators(rows[0][0]["counts"]):
        if all(run["counts"][denominator] > 0 for block in rows for run in block):
            rates[event] = statistic([
                [1000 * run["counts"][event] / run["counts"][denominator] for run in block]
                for block in rows
            ])
    return {"counts_per_1000_instructions": rates} if rates else {}


# Lean Kernel Arena's fixed rate. Keep the event in the result so a user-only
# series cannot silently substitute for Arena's unqualified instructions.
ARENA_INSTRUCTIONS_PER_SECOND = 6_000_000_000


def counter_times(rows, statistic):
    """Scale each observation before pairing or taking a factorial contrast."""
    def seconds(event, rate):
        return statistic([[run["counts"][event] / rate for run in block] for block in rows])

    times = {}
    events = rows[0][0]["counts"]
    if "task-clock" in events:
        times["task_clock_seconds"] = seconds("task-clock", 1000)
    virtual = {
        event: seconds(event, ARENA_INSTRUCTIONS_PER_SECOND)
        for event in ("instructions", "instructions:u")
        if event in events and all(run["counts"][event] > 0 for block in rows for run in block)
    }
    if virtual:
        times["virtual_cpu_seconds"] = virtual
    return times


def measurements(rows, seconds, statistic):
    def metric(fn):
        return statistic([[fn(run) for run in block] for block in rows])

    events = rows[0][0]["counts"].keys()
    if any(row["counts"].keys() != events for block in rows for row in block):
        raise ValueError("perf event sets differ across runs")
    report = {seconds: metric(lambda r: r[seconds]), "counts": {}, "counts_per_second": {},
              **instruction_rates(rows, statistic), **counter_times(rows, statistic)}
    for event in events:
        report["counts"][event] = metric(lambda r: r["counts"][event])
        report["counts_per_second"][event] = metric(lambda r: r["counts"][event] / r[seconds])
    coverage = "coverage_percent" if seconds == "seconds" else "minimum_coverage_percent"
    if events and all(coverage in row for block in rows for row in block):
        report["minimum_coverage_percent"] = {
            event: min(row[coverage][event] for block in rows for row in block) for event in events
        }
    return report


def cache_efficiency(blocks, statistic):
    """Weight every lookup equally and preserve counters available in just one build."""
    arms = list(zip(*blocks))
    samples = []
    for runs in arms:
        caches = [r.get("cache_stats", {}) for r in runs]
        schema = {name: row.keys() for name, row in caches[0].items()}
        if any({name: row.keys() for name, row in tables.items()} != schema for tables in caches):
            raise ValueError("cache names or fields changed within a benchmark arm")
        metrics = {}
        for name, fields in schema.items():
            rows = [tables[name] for tables in caches]
            for key in fields:
                metrics[name, key] = [r[key] for r in rows]
            # Sum within each run. A change in when callers ask can move
            # hits and misses in opposite directions, even at fixed volume.
            totals = [r["hits"] + r["misses"] for r in rows]
            metrics[name, "hits_plus_misses"] = totals
            if all(totals):
                metrics[name, "hit_percent"] = [100 * r["hits"] / t for r, t in zip(rows, totals)]
        samples.append(metrics)

    report = {}
    for name, key in sorted(set().union(*samples)):
        values = [arm.get((name, key)) for arm in samples]
        if all(series is not None for series in values):
            result = statistic(list(zip(*values)))
        else:
            # The absent arm supplies no observations, including no artificial zeros.
            names = CROSS_ARMS if len(arms) == 4 else ("baseline", "candidate")
            result = {}
            for arm, series in zip(names, values):
                if series is not None:
                    mean, sd, interval = sample(series)
                    result.update({f"{arm}_mean": mean, f"{arm}_sd": sd, f"{arm}_mean_ci95": interval})
        report.setdefault(name, {})[key] = result
    return report


def other_cpu_seconds(run):
    return run["host_busy_cpu_seconds"] - run["child_cpu_seconds"] - run.get("rival_cpu_seconds", 0)


def process_pool(run):
    elapsed = run["elapsed_seconds"]
    rows = [run["process"]] if "process" in run else run["results"]
    occupied = sum(r["seconds"] for r in rows)
    pool = dict(mean_active_checkers=occupied / elapsed)
    if "child_cpu_seconds" in run:
        pool["child_cpu_seconds"] = run["child_cpu_seconds"]
        pool["mean_busy_cpus"] = run["child_cpu_seconds"] / elapsed
        if "host_busy_cpu_seconds" in run:
            # Compute within each observation before estimating paired
            # differences. Short windows can give a negative rounding error.
            if "rival_cpu_seconds" in run:
                pool["rival_cpu_seconds"] = run["rival_cpu_seconds"]
                pool["mean_rival_busy_cpus"] = run["rival_cpu_seconds"] / elapsed
            other = other_cpu_seconds(run)
            pool["other_cpu_seconds"] = other
            pool["mean_other_busy_cpus"] = other / elapsed
        # arena.py records the inherited logical CPU IDs as comma-separated
        # integers. File-worker count and the analysis host's mask can differ.
        mask = run.get("cpus")
        if isinstance(mask, str):
            ids = mask.split(",")
            if all(cpu.isdecimal() for cpu in ids):
                floor = run["child_cpu_seconds"] / len(set(map(int, ids)))
                pool["cpu_service_floor_seconds"] = floor
                pool["elapsed_minus_cpu_floor_seconds"] = elapsed - floor
    if run.get("jobs") is not None:
        pool["unoccupied_slot_seconds"] = max(0.0, run["jobs"] * elapsed - occupied)
    if rows and all("start_seconds" in row for row in rows):
        # The last process can start after all its peers have finished. In
        # that case only its own duration contributes to the terminal tail.
        ends = sorted((r["start_seconds"] + r["seconds"], r["start_seconds"]) for r in rows)
        end, start = ends[-1]
        previous_end = ends[-2][0] if len(ends) > 1 else start
        pool["last_checker_alone_seconds"] = end - max(start, previous_end)
        pool["seconds_from_last_finisher_start"] = elapsed - start
    return pool


def summarize_change(values):
    mean, _, ci = sample(values)
    return dict(mean=mean, mean_ci95=ci)


def elapsed_components(blocks, pools):
    """Split each pair's elapsed difference before estimating uncertainty.

    CPU service per lane is I * r. The symmetric product difference
    mean(r) * delta(I) + mean(I) * delta(r) is exact in either order.
    The remainder includes host interference as well as unavailable work.
    """
    first = blocks[0][0]
    event = next((e for e in ("instructions:u", "instructions") if e in first["counts"]), None)
    if event is None or any(
        run.get("cpus") != first.get("cpus") or "cpu_service_floor_seconds" not in pool
        or run["counts"][event] <= 0
        for pair, pair_pools in zip(blocks, pools) for run, pool in zip(pair, pair_pools)
    ):
        return None
    work, rate, gap = [], [], []
    for pair, (a, b) in zip(blocks, pools):
        i, j = (run["counts"][event] for run in pair)
        x, y = a["cpu_service_floor_seconds"] / i, b["cpu_service_floor_seconds"] / j
        work.append((j - i) * (x + y) / 2)
        rate.append((y - x) * (i + j) / 2)
        gap.append(b["elapsed_minus_cpu_floor_seconds"] - a["elapsed_minus_cpu_floor_seconds"])

    return dict(event=event, instruction_count=summarize_change(work),
                cpu_time_per_instruction=summarize_change(rate),
                elapsed_minus_cpu_floor=summarize_change(gap))


def case_counts(run, event):
    """Return disjoint counts only when they reconcile with the measured total."""
    def units(value):
        # Integer nanoseconds preserve ties when subtracting clock times.
        return round(value * 1_000_000) if event == "task-clock" else value

    rows = run["results"]
    counts = {r["name"]: units(r["counts"][event]) for r in rows if event in r["counts"]}
    if len(counts) != len(rows) or sum(counts.values()) != units(run["counts"][event]):
        return None
    return counts


def event_changes(blocks, by_case, selected_cases=()):
    """Separate changes in work, its distribution and cost within each case.

    Y = I * sum(share_i * rate_i). Apply the symmetric product
    difference twice, first to the total, then to each weighted rate.
    This accounts for the observed difference in each pair, in Y's units.
    """
    events = blocks[0][0]["counts"]
    denominators = dict(instruction_denominators(events))
    if "task-clock" in events:
        # The task clock has no PMU modifier. Prefer the same instruction
        # counter as elapsed_components when user instructions are recorded.
        for key in ("instructions:u", "instructions"):
            if key in events:
                denominators["task-clock"] = key
                break

    # Keep suite-wide instruction totals as denominators even when
    # reporting only a subset. Re-normalizing inside each subset hides
    # work moving between them and breaks additivity.
    groups = {"suite": by_case.keys()}
    if selected_cases and len(selected_cases) < len(by_case):
        groups.update(selected_cases=selected_cases, other_cases=by_case.keys() - set(selected_cases))
    result = {}
    for event, counter in denominators.items():
        if any(case_counts(run, key) is None
               for pair in blocks for run in pair for key in (event, counter)):
            continue
        if any(row["counts"][counter] <= 0
               for pairs in by_case.values() for pair in pairs for row in pair):
            continue
        contributions = {key: [] for key in groups}
        for i, pair in enumerate(blocks):
            a, b = (run["counts"] for run in pair)
            x, y = a[counter], b[counter]
            terms = {}
            for name, pairs in by_case.items():
                left, right = (row["counts"] for row in pairs[i])
                p, q = left[counter] / x, right[counter] / y
                r, s = left[event] / left[counter], right[event] / right[counter]
                terms[name] = (left[event] / x + right[event] / y,
                               (q - p) * (r + s), (s - r) * (p + q))
            for key, names in groups.items():
                volume, mix, rate = map(fsum, zip(*(terms[name] for name in names)))
                contributions[key].append(((y - x) * volume / 2,
                                           (x + y) * mix / 4, (x + y) * rate / 4))
        result[event] = dict(counter=counter)
        for key, rows in contributions.items():
            volume, mix, rate = zip(*rows)
            target = result[event] if key == "suite" else result[event].setdefault(key, {})
            target.update(instruction_count=summarize_change(volume),
                          pooled_rate=summarize_change([m + w for m, w in zip(mix, rate)]),
                          instruction_mix=summarize_change(mix), within_case_rate=summarize_change(rate))
    return result


def target_margin(observations, seconds, fraction):
    """Seconds saved beyond a requested share of the baseline's gap.

    Both the saving and the required improvement contain the same baseline.
    Form their difference per block. At fraction one the baseline cancels.
    """
    return absolute_estimate([((1 - fraction) * a + fraction * seconds - b,)
                              for a, b in observations])


def case_reversals(blocks):
    """Find single-export omissions that reverse a paired total's direction."""
    def changes_for(event):
        changes = Counter()
        for before, after in blocks:
            for run, accumulate in ((before, changes.subtract), (after, changes.update)):
                counts = case_counts(run, event)
                if counts is None:
                    return None
                accumulate(counts)
        return changes

    result = {}
    for event in ("instructions:u", "instructions", "task-clock"):
        if event not in blocks[0][0]["counts"]:
            continue
        changes = changes_for(event)
        if changes is None:
            continue
        total = sum(changes.values())
        result[event] = sorted(name for name, change in changes.items()
                               if total * (total - change) < 0)
    return result


def checker_timeline(rows, elapsed):
    """Partition one run by the intervals of the selected checks."""
    if any("start_seconds" not in r for r in rows):
        return None
    spans = sorted((r["start_seconds"], r["start_seconds"] + r["seconds"]) for r in rows)
    first = end = spans[0][0]
    gaps = 0.0
    for start, stop in spans:
        if not 0 <= start <= stop <= elapsed:
            raise ValueError("checker interval outside suite elapsed time")
        gaps += max(0.0, start - end)
        end = max(end, stop)
    return dict(before_first_start=first, in_flight=end - first - gaps,
                between_checks=gaps, after_last_finish=elapsed - end)


def selected_work(blocks, by_case, names, statistic):
    if len(set(names)) != len(names) or set(names) - by_case.keys():
        raise ValueError("unknown or duplicate case in selection")
    events = blocks[0][0]["counts"].keys()
    observations = []
    for i, block in enumerate(blocks):
        group = []
        for arm, run in enumerate(block):
            rows = [by_case[name][i][arm] for name in names]
            counts = {event: sum(row["counts"][event] for row in rows) for event in events}
            group.append(dict(checker_seconds=sum(row["seconds"] for row in rows),
                              timeline=checker_timeline(rows, run["elapsed_seconds"]),
                              counts=counts, suite_counts=run["counts"]))
        observations.append(group)

    def metric(read):
        return statistic([[read(run) for run in block] for block in observations])

    report = dict(cases=len(names), summed_checker_seconds=metric(lambda r: r["checker_seconds"]),
                  counts={e: metric(lambda r: r["counts"][e]) for e in events},
                  **instruction_rates(observations, statistic),
                  **counter_times(observations, statistic),
                  suite_count_share_percent={
                      e: metric(lambda r: 100 * r["counts"][e] / r["suite_counts"][e])
                      for e in events if all(run["counts"][e] > 0 for block in blocks for run in block)
                  })
    if all(r["timeline"] is not None for block in observations for r in block):
        report["timeline_seconds"] = {
            key: metric(lambda r: r["timeline"][key]) for key in observations[0][0]["timeline"]
        }
    return report


def summarize(blocks, *, repeated=False, crossed=False, selected_cases=(), target=None):
    if repeated and crossed:
        raise ValueError("choose one measurement design")
    if repeated:
        width, statistic = 1, absolute_estimate
    elif crossed:
        width, statistic = 4, crossed_estimate
    else:
        width, statistic = 2, estimate
    if not blocks or any(len(block) != width for block in blocks):
        raise ValueError(f"each block must contain {width} run(s)")
    if target is not None:
        if width != 2:
            raise ValueError("a target margin requires paired runs")
        seconds, fraction = target
        if not (isfinite(seconds) and seconds > 0 and 0 < fraction <= 1):
            raise ValueError("use a positive finite target in seconds and a gap share in (0, 1]")
    seen = set()
    for block in blocks:
        for run in block:
            if "run_id" in run:
                if run["run_id"] in seen:
                    raise ValueError("a run appears more than once in this comparison")
                seen.add(run["run_id"])
    first = blocks[0][0]

    def population(run):
        return (run.get("load_condition"), bool(run.get("counts")), bool(run.get("system_counters")),
                bool(run.get("trace_pids")), bool(run.get("cache_stats_enabled")))

    if any(population(run) != population(first) for block in blocks for run in block):
        raise ValueError("load conditions or profiling modes differ across runs")
    if any(run.get("interval_ms") != first.get("interval_ms") for block in blocks for run in block):
        raise ValueError("perf interval settings differ across runs")
    by_case = {row["name"]: [] for row in first["results"]}
    if len(by_case) != first["cases"]:
        raise ValueError("case count does not match distinct case names")
    configurations = []
    for index in range(width):
        config = {k: blocks[0][index].get(k) for k in
                  ("checker_sha256", "jobs", "file_scheduling", "cache_stats_enabled", "trace_pids",
                   "proof_threads", "single_pass", "cpus", "environment", "interval_ms", "build_id",
                   "load_condition")}
        if (repeated or crossed) and not config["checker_sha256"]:
            raise ValueError("runs must identify the checker executable")
        if (repeated or crossed) and any((key in block[index]) != (key in blocks[0][index])
                                         for block in blocks for key in config):
            raise ValueError("configuration fields recorded by the runs differ")
        if any(any(block[index].get(k) != v for k, v in config.items()) for block in blocks):
            raise ValueError("checker or configuration changed within one comparison arm")
        configurations.append(config)
    outcomes = {r["name"]: r["outcome"] for r in first["results"]}
    for block in blocks:
        cases = []
        for run in block:
            rows = {r["name"]: r for r in run["results"]}
            if (run["arena"] != first["arena"] or run["cases"] != len(by_case)
                    or len(run["results"]) != len(by_case) or (repeated and list(rows) != list(by_case))
                    or {name: r["outcome"] for name, r in rows.items()} != outcomes):
                raise ValueError("Arena revision, case order or outcomes differ across runs")
            cases.append(rows)
        for name in by_case:
            by_case[name].append([rows[name] for rows in cases])
    suite = measurements(blocks, "elapsed_seconds", statistic)
    if any("cache_stats" in run for block in blocks for run in block):
        suite["cache_efficiency"] = cache_efficiency(blocks, statistic)
    pools = [[process_pool(run) for run in block] for block in blocks]
    suite["process_pool"] = {
        key: statistic([[pool[key] for pool in block] for block in pools])
        for key in pools[0][0] if all(key in pool for block in pools for pool in block)
    }
    if width == 2 and (parts := elapsed_components(blocks, pools)) is not None:
        suite["elapsed_change_seconds"] = parts
    if target is not None:
        margin = dict(target_seconds=seconds, gap_share=fraction)
        margin["elapsed_seconds"] = target_margin(
            [(a["elapsed_seconds"], b["elapsed_seconds"]) for a, b in blocks], seconds, fraction)
        floor = "cpu_service_floor_seconds"
        if floor in suite["process_pool"] and configurations[0]["cpus"] == configurations[1]["cpus"]:
            margin[floor] = target_margin([(a[floor], b[floor]) for a, b in pools], seconds, fraction)
        suite["target_margin"] = margin
    system = first.get("system_counters", {})
    if any(row.get("system_counters", {}).keys() != system.keys()
           for block in blocks for row in block):
        raise ValueError("system event sets differ across runs")
    if system:
        suite["system_counters"] = {}
    for event, baseline in system.items():
        unit = baseline["unit"]
        if any(row["system_counters"][event]["unit"] != unit for block in blocks for row in block):
            raise ValueError(f"system counter unit differs for {event}")
        totals = [[r["system_counters"][event]["value"] for r in block] for block in blocks]
        rates = [[v / r["elapsed_seconds"] for v, r in zip(values, block)]
                 for values, block in zip(totals, blocks)]
        suite["system_counters"][event] = dict(unit=unit, total=statistic(totals),
                                               per_second=statistic(rates))
        if all("coverage_percent" in row["system_counters"][event] for block in blocks for row in block):
            suite["system_counters"][event]["minimum_coverage_percent"] = min(
                row["system_counters"][event]["coverage_percent"] for block in blocks for row in block)
    if repeated:
        design = dict(runs=len(blocks), checker=configurations[0])
        design["unrecorded_settings"] = [key for key in configurations[0] if key not in first]
    elif crossed:
        design = dict(blocks=len(blocks), arms=dict(zip(CROSS_ARMS, configurations)))
    else:
        design = dict(pairs=len(blocks), baseline=configurations[0], candidate=configurations[1])
    if any("process" in run for block in blocks for run in block):
        if selected_cases:
            raise ValueError("Per-export timings require isolated checkers (--jobs)")
        return dict(**design, cases=first["cases"], arena=first["arena"], suite=suite, by_case={})
    if selected_cases:
        selection = selected_work(blocks, by_case, selected_cases, statistic)
        design["selected_cases"] = dict(names=list(selected_cases), **selection)
        # Compare the chosen workloads with disjoint work in the same
        # runs. Subtracting the two reported intervals loses covariance.
        other = by_case.keys() - set(selected_cases)
        if other:
            design["other_cases"] = selected_work(blocks, by_case, sorted(other), statistic)
    cases = {name: measurements(rows, "seconds", statistic) for name, rows in by_case.items()}
    if width == 2 and len(cases) > 1:
        suite["case_reversals"] = case_reversals(blocks)
        if changes := event_changes(blocks, by_case, selected_cases):
            suite["event_changes"] = changes
    return dict(**design, cases=first["cases"], arena=first["arena"], suite=suite, by_case=cases)


def clock_table(summary):
    """Put elapsed time beside the Arena clock without summing overlapping runs."""
    if "pairs" in summary:
        n, headings = summary["pairs"], ("Baseline", "Candidate", "Paired change")
    elif "blocks" in summary:
        n, headings = summary["blocks"], ("First alone", "With second", "Interaction")
    else:
        n, headings = summary["runs"], ("Mean",)

    def cell(value, key="mean"):
        ci = value[key + "_ci95"]
        half = (ci[1] - ci[0]) / 2 if ci else 0
        # Keep two significant digits when a narrow interval or a small
        # change would disappear at millisecond resolution.
        digits = 3
        for x in (abs(value[key]), half):
            if 0 < x < 0.001:
                digits = max(digits, 1 - floor(log10(x)))
        uncertainty = f" ± {half:.{digits}f}" if ci else ""
        return f"{value[key]:.{digits}f}{uncertainty}"

    def columns(metric):
        if "pairs" in summary:
            return [cell(metric, k) for k in ("baseline_mean", "candidate_mean", "difference")]
        if "blocks" in summary:
            return [cell(metric[k]) for k in ("without_second", "with_second", "interaction")]
        return [cell(metric)]

    names = summary.get("selected_cases", {}).get("names")
    if not names:
        names = ["mathlib"] if "mathlib" in summary["by_case"] else []
    table = [("Workload", "Clock", *headings)]
    for name in [None, *names]:
        row = summary["suite"] if name is None else summary["by_case"][name]
        virtual = row.get("virtual_cpu_seconds", {})
        for clock, metric in (("Elapsed", row["elapsed_seconds" if name is None else "seconds"]),
                              ("Virtual", virtual.get("instructions")),
                              ("Virtual (user)", virtual.get("instructions:u")),
                              ("Task CPU", row.get("task_clock_seconds"))):
            if metric is not None:
                table.append((name or "Suite", clock, *columns(metric)))
    widths = [max(map(len, col)) for col in zip(*table)]
    lines = ["Seconds" + (f" ± 95% CI (n = {n})" if n > 1 else " (n = 1, no interval)")]
    for row in table:
        lines.append("  ".join(v.ljust(w) if i < 2 else v.rjust(w)
                               for i, (v, w) in enumerate(zip(row, widths))).rstrip())
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pair", type=Path, nargs=2, action="append", default=[], metavar=("BASE", "CAND"),
                        help="one independently measured baseline and candidate report")
    factors = tuple(name.upper() for name in CROSS_ARMS)
    parser.add_argument("--cross", type=Path, nargs=4, action="append", default=[], metavar=factors,
                        help="one block of four reports in treatment order, regardless of execution order")
    parser.add_argument("--cross-arms", nargs=4, metavar=factors,
                        help="select the four treatments by name in each --batch trial")
    parser.add_argument("--batch", type=Path, action="append", default=[],
                        help="include all trials from a saved paired Arena run")
    parser.add_argument("--run", type=Path, action="append", default=[], metavar="REPORT",
                        help="include one standalone run in an absolute mean")
    parser.add_argument("--repeat-arm", nargs=2, action="append", default=[], metavar=("ARM", "BATCH"),
                        help="include one named checker from each block of a batch in an absolute mean")
    parser.add_argument("--reference-arm", default="baseline", help="reference run in each saved batch")
    parser.add_argument("--arm", default="candidate", help="run to compare with the reference in each batch")
    parser.add_argument("--case", action="append", default=[], metavar="NAME",
                        help="compare these exports and the remaining cases separately within each run")
    parser.add_argument("--clocks", action="store_true",
                        help="print times for the suite and each --case (default mathlib if present)")
    parser.add_argument("--target", nargs=2, type=float, metavar=("SECONDS", "GAP_SHARE"),
                        help="paired seconds saved beyond this fraction of the gap to the target")
    parser.add_argument("--output", type=Path, help="include all per-case estimates in this JSON file")
    args = parser.parse_args()
    repeated = bool(args.run or args.repeat_arm)
    crossed = bool(args.cross or args.cross_arms)
    paired = bool(args.pair or (args.batch and not args.cross_arms))
    if sum((repeated, crossed, paired)) != 1:
        parser.error("choose one design (--pair/--batch, --cross or --run/--repeat-arm)")
    if args.cross_arms and not args.batch:
        parser.error("--cross-arms requires --batch")
    pair_names = (args.reference_arm, args.arm)
    if (crossed or not args.batch) and pair_names != ("baseline", "candidate"):
        parser.error("--reference-arm and --arm select a pair from --batch")
    names = args.cross_arms or pair_names
    if len(set(names)) != len(names):
        parser.error("select distinct runs for the comparison")
    batches = [(p, names) for p in args.batch]
    batches.extend((Path(p), (name,)) for name, p in args.repeat_arm)
    reports = [[p] for p in args.run] if repeated else args.pair or args.cross
    paths = [p for p, _ in batches] + [p for block in reports for p in block]
    if len({p.resolve() for p in paths}) != len(paths):
        parser.error("each observation needs a separate run report")

    blocks = [[json.loads(p.read_bytes()) for p in block] for block in reports]
    for path, names in batches:
        batch = json.loads(path.read_bytes())
        if batch.get("eligible") is False:
            parser.error(f"{path} was outside the planned load")
        trials = batch["trials"]
        if not trials:
            parser.error(f"{path} contains no paired trials")
        for trial in trials:
            for name in names:
                if not isinstance(trial.get(name), dict):
                    parser.error(f"{path} has no run named {name!r} in a trial")
            blocks.append([trial[name] for name in names])
    runs = [run for block in blocks for run in block]
    if any("run_id" not in run for run in runs):
        # An old report can also be a copy of an identified observation. Two
        # distinct recorded IDs can legitimately have identical measurements.
        identified_by_payload = {}
        for run in runs:
            identified = "run_id" in run
            payload = {k: v for k, v in run.items() if k != "run_id"}
            data = json.dumps(payload, sort_keys=True, separators=(",", ":")).encode()
            key = sha256(data).digest()
            if key in identified_by_payload and not (identified and identified_by_payload[key]):
                raise ValueError("a run appears more than once in this comparison")
            identified_by_payload[key] = identified
    summary = summarize(blocks, repeated=repeated, crossed=crossed, selected_cases=args.case,
                        target=args.target)
    if args.output:
        args.output.write_text(json.dumps(summary, indent=2) + "\n")
    if args.clocks:
        print(clock_table(summary))
    else:
        print(json.dumps({k: v for k, v in summary.items() if k != "by_case"}, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError) as error:
        sys.exit(str(error))
