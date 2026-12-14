"""Does a cheap evaluator still rank edits like verified full Arena checks?"""
import argparse
from collections import defaultdict
import csv
from itertools import combinations, permutations
import json
from math import exp, fsum, isfinite, lgamma, log, sqrt
from pathlib import Path
import random
import re
from statistics import fmean, median


def chi_square_05(df):
    """Lower 5th percentile for the one-sided upper bound on log noise."""
    if df <= 0:
        raise ValueError("need positive residual degrees of freedom")
    # Bisect below the mean. Here the lower incomplete gamma series
    # converges with decreasing positive terms. No statistics dependency.
    a = df / 2
    low, high = 0.0, a
    for _ in range(60):
        x = (low + high) / 2
        term = total = 1.0
        k = 0
        while term > 1e-15 * total:
            k += 1
            term *= x / (a + k)
            total += term
        if total * exp(a * log(x) - x - lgamma(a + 1)) < .05:
            low = x
        else:
            high = x
    return low + high  # chi-square is twice the gamma quantile


def noise(times):
    """Pool within-state residuals, losing one degree per fitted mean."""
    df = sum(len(row) - 1 for row in times.values())
    if not df:
        return None
    residuals = []
    for row in times.values():
        logs = list(map(log, row))
        center = fmean(logs)
        residuals.extend((value - center) ** 2 for value in logs)
    return sqrt(fsum(residuals) / chi_square_05(df))


def concordance(scores, pairs):
    # Each pair is oriented from faster full check to slower.
    wins = losses = 0
    for i, j in pairs:
        wins += scores[i] > scores[j]
        losses += scores[i] < scores[j]
    if wins + losses:
        return (wins - losses) / (wins + losses)
    return None


def tails(scores, pairs, observed):
    """Permute states, keeping the full-run resolution mask fixed."""
    if len(scores) <= 8:
        draws = permutations(scores)
        above = below = total = 0
    else:
        rng = random.Random(0)
        draws = (rng.sample(scores, len(scores)) for _ in range(9999))
        above = below = total = 1  # include the observed ordering
    for order in draws:
        value = concordance(order, pairs)
        if value is not None:
            total += 1
            above += value >= observed
            below += value <= observed
    return dict(positive=above / total, negative=below / total, permutations=total)


def evaluate(full, proxy):
    """One fixed workload, build recipe, target and version of the proxy."""
    if not full["context"] or full["context"] != proxy["context"]:
        raise ValueError("different measurement contexts")
    times = defaultdict(list)
    runs, failed, checked = set(), set(), set()
    scores = {}
    for field, rows in (("runs", full["runs"]), ("scores", proxy["scores"])):
        for row in rows:
            state = row["state"]
            if not re.fullmatch("[0-9a-f]{64}", state) or type(row["correct"]) is not bool:
                raise ValueError("expected a state digest and correctness flag")
            if field == "runs":
                if not row["run_id"] or row["run_id"] in runs:
                    raise ValueError("missing or duplicate full run")
                runs.add(row["run_id"])
                checked.add(state)
                if row["correct"]:
                    times[state].append(row["seconds"])
            else:
                if state in scores:
                    raise ValueError("duplicate proxy score")
                scores[state] = row
                if row["correct"] and not isfinite(row["score"]):
                    raise ValueError("invalid proxy score")
            if not row["correct"]:
                failed.add(state)
            elif not isfinite(row["seconds"]) or row["seconds"] <= 0:
                raise ValueError("invalid measurement cost")

    # One vote per state even if many workers measured it. Failed attempts
    # cannot be erased by a successful retry of the same source.
    times = {s: ts for s, ts in times.items() if s in scores and s not in failed}
    states = sorted(times, key=lambda s: (median(times[s]), s))
    sigma = noise(times)
    # A proxy that admitted a wrong answer is untrustworthy even if
    # every other answer is correct and their rankings agree perfectly.
    missed = sorted(s for s in failed.intersection(scores) if scores[s]["correct"])
    result = dict(context=full["context"], target=proxy["target"], yardstick=proxy["yardstick"],
                  matched=len(states), failures=sorted(failed.intersection(scores)),
                  awaiting_full=len(scores.keys() - checked - failed),
                  missed_failures=missed,
                  noise_upper95=sigma, status="untested")
    if states:
        result["cost_ratio"] = median(median(times[s]) / scores[s]["seconds"] for s in states)
    if missed:
        result["status"] = "unsafe"
        return result
    if sigma is None:
        return result
    separation = max(.01, 2 * sigma)
    truth = [1 / median(times[s]) for s in states]
    fast = [scores[s]["score"] for s in states]
    pairs = [(i, j) for i, j in combinations(range(len(states)), 2)
             if truth[i] - truth[j] > separation * (truth[i] + truth[j]) / 2]
    votes = [(i, j) for i, j in pairs if fast[i] != fast[j]]
    distinct = len({i for pair in votes for i in pair})
    tau = concordance(fast, pairs)
    result.update(separation=separation, resolved_pairs=len(pairs), votes=len(votes),
                  voting_states=distinct, tau=tau)
    if tau is None:
        return result
    p = tails(fast, pairs, tau)
    result["p"] = p
    if tau < 0 and p["negative"] <= .05:
        result["status"] = "reverse"
    elif distinct >= 6:
        if tau < .5:
            result["status"] = "invalid"
        elif p["positive"] <= .05:
            result["status"] = "validated"
    return result


def track(full, proxy):
    """Replay full runs in arrival order against predeclared local scores.

    A later measurement can change the statistics. It cannot reopen a
    retired version of a test. Keep evaluating so new failures stay visible.
    """
    runs, history = [], []
    current = evaluate(dict(full, runs=runs), proxy)
    stop = None
    for run in full["runs"]:
        runs.append(run)
        current = evaluate(dict(full, runs=runs), proxy)
        event = dict(run_id=run["run_id"], matched=current["matched"], status=current["status"])
        for key in ("cost_ratio", "separation", "voting_states", "resolved_pairs", "tau", "p"):
            if key in current:
                event[key] = current[key]
        history.append(event)
        if stop is None and current["status"] in ("unsafe", "reverse", "invalid"):
            stop = dict(run_id=run["run_id"], reason=current["status"])
    return dict(action="stop" if stop else current["status"], stop=stop,
                latest=current, history=history)


def replay(arena, local, case, metric):
    """Replay a *single* verified Intel study. Its CSVs identify binaries, not sources."""
    context = arena.stem
    full = dict(context=context, runs=[])
    proxy = dict(context=context, target=local.stem, yardstick=f"{case}/{metric}", scores=[])
    mode = "pmu" if metric == "user_instructions" else "direct"
    groups = defaultdict(list)
    seen = set()
    for path in (arena, local):
        with path.open(newline="") as stream:
            for row in csv.DictReader(stream):
                run = row["run_id"]
                if not run or run in seen:
                    raise ValueError("missing or duplicate observation")
                seen.add(run)
                if path == arena:
                    if row["task"] != "arena" or (row["accept"], row["reject"]) != ("162", "116"):
                        raise ValueError("expected full Arena receipts")
                    if row["mode"] == "direct":
                        full["runs"].append(dict(run_id=run, state=row["image"],
                                                 seconds=float(row["elapsed_s"]), correct=True))
                elif row["task"] == case and row["mode"] == mode:
                    if (row["accept"], row["reject"]) != ("1", "0"):
                        raise ValueError("expected a verified accepted export")
                    groups[row["image"]].append(row)
    if not groups or not full["runs"]:
        raise ValueError("no observations for the selected task and mode")
    for state, rows in groups.items():
        values = [float(r[metric]) for r in rows]
        costs = [float(r["elapsed_s"]) for r in rows]
        if any(not isfinite(x) or x <= 0 for x in values + costs):
            raise ValueError("expected positive measurements")
        proxy["scores"].append(dict(state=state, score=1/median(values), seconds=fsum(costs),
                                    correct=True))
    return evaluate(full, proxy)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("full", type=Path)
    parser.add_argument("proxy", type=Path, nargs="+")
    parser.add_argument("--case", help="replay one accepted export from verified evidence CSVs")
    parser.add_argument("--metric", choices=["elapsed_s", "user_instructions"])
    parser.add_argument("--history", action="store_true",
                        help="check each chronological full run against predeclared JSON scores")
    args = parser.parse_args()
    if args.history and args.case:
        parser.error("--history requires ordered JSON runs and predeclared scores")
    elif args.case:
        results = [replay(args.full, p, args.case, args.metric or "elapsed_s") for p in args.proxy]
    elif args.metric:
        parser.error("--metric requires --case")
    else:
        full = json.loads(args.full.read_bytes())
        check = track if args.history else evaluate
        results = [check(full, json.loads(p.read_bytes())) for p in args.proxy]
    print(json.dumps(results, indent=2))
