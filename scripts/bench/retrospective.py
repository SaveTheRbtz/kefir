#!/usr/bin/env python3
"""Reproduce the Intel Arena review from the published paired observations."""

import argparse
from collections import Counter, defaultdict
import csv
from math import ceil, expm1, fsum, isclose, isfinite, log
from pathlib import Path
from statistics import fmean, median

from variation import crossed_estimate, estimate, sample, summarize_change, target_margin

SHARES = (0.01, 0.05, 0.1)
PROOFS = ("std", "cslib", "mathlib", "euler", "leche", "cedar")
SCREENS = ("retrospective-recheck", "consumer-demand-std", "decision-screens", "substitution-screens",
           "lookup-screens", "operand-screens", "graph-carry-screens", "replication-screens",
           "lanes-screens", "cross-screens", "binders-screens")
# These suites all measured the same transition to ten Mathlib process threads.
TEAM_RUNS = ("substitution-arena", "lookup-arena", "operand-arena", "graph-carry-arena")
LATER_TEAM_RUNS = ("lanes-arena", "cross-arena", "binders-arena", "evaluator-arena")


def evidence(name):
    with (Path(__file__).parent / "evidence" / f"{name}.csv").open(newline="") as f:
        yield from csv.DictReader(f)


def descriptions():
    labels = {}
    for source in ("retrospective-effects", "retrospective-later", "retrospective-index", *SCREENS):
        for row in evidence(source):
            if "change" in row:
                change = row["change"]
                if row.get("status") == "charge bug":
                    change += " (invalid accounting)"
                labels.setdefault(row["experiment"], (row["axis"], change))
    return labels


def label(labels, name):
    # Older numbers identify a group. Later trial numbers identify the
    # actual candidate, even when the same image ran in a second block.
    if name not in labels and name[-1].isalpha():
        name = name[:-1]
    return labels[name]


def other_cpu(row):
    # Archives use different /proc/stat brackets around checker rusage.
    # Keep both sides of a contrast on the same measurement convention.
    for field in ("other_cpu_s", "other_busy_s", "other_s"):
        if row.get(field) not in (None, ""):
            return float(row[field])
    return None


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
            observation = dict(key=key, build=row.get("build"), other=other_cpu(row),
                               wall=float(row["wall_s"]), cpu=float(row["cpu_s"]),
                               fills=row.get("fills_g"),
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
            pairs[group + arm] = [(blocks[i]["A"], blocks[i][arm]) for i in sorted(blocks, key=int)]
    if pairs.keys() != axes.keys():
        raise ValueError(f"unmatched labels or observations: {pairs.keys() ^ axes.keys()}")
    return axes, pairs


def balanced_repeats():
    """Keep experiments in which the early and later blocks each balance order."""
    _, pairs = experiments()
    for row in evidence("retrospective-effects"):
        name = row["experiment"]
        order = row["order"].split("/")
        blocks = pairs[name]
        forward = "A" + name[-1]
        if len(order) != len(blocks) or len(order) != int(row["n"]) or set(order) - {forward, forward[::-1]}:
            raise ValueError(f"inconsistent order for {name}")
        if len(blocks) < 4 or any(2 * part.count(forward) != len(part)
                                  for part in (order[:2], order[2:])):
            continue
        yield name, blocks


def repeated_changes():
    """Predict later blocks of each original experiment from its first two."""
    for name, blocks in balanced_repeats():
        changes = {}
        for k in ("wall", "cpu", "ins", "fills", "peak"):
            if all(r[k] for block in blocks for r in block):
                values = [(float(a[k]), float(b[k])) for a, b in blocks]
                changes[k] = tuple(estimate(part)["change_percent"]
                                   for part in (values[:2], values[2:]))
        yield name, {r["key"] for block in blocks for r in block}, changes


def within_arm_drift():
    """Compare the same arm to itself across the split, counting shared sequences once."""
    seen = set()
    changes = defaultdict(list)
    for name, blocks in balanced_repeats():
        for rows in zip(*blocks):
            key = tuple(r["key"] for r in rows)
            if len({r["build"] for r in rows}) != 1 or not rows[0]["build"]:
                raise ValueError(f"missing or mixed builds in {name}")
            if key in seen:
                continue
            seen.add(key)
            for metric in ("wall", "cpu", "ins", "fills", "peak"):
                if all(r[metric] for r in rows):
                    values = [log(float(r[metric])) for r in rows]
                    changes[metric].append(abs(100 * expm1(fmean(values[2:]) - fmean(values[:2]))))
    return changes


def repeat_error(comparisons, predictor, outcome):
    """Compare absolute prediction error to predicting no change, in percentage points."""
    groups = []
    errors = []
    better = correct = 0
    for _, keys, changes in comparisons:
        if predictor not in changes or outcome not in changes:
            continue
        prediction, actual = changes[predictor][0], changes[outcome][1]
        error = abs(prediction - actual)
        errors.append(error)
        better += error < abs(actual)
        correct += prediction * actual > 0
        # Both multiple arms and separate experiments can reuse a run.
        # Merge transitively before assigning one weight per disjoint set.
        component = set(keys)
        differences = [error - abs(actual)]
        separate = []
        for runs, values in groups:
            if runs.isdisjoint(keys):
                separate.append((runs, values))
            else:
                component.update(runs)
                differences.extend(values)
        groups = separate + [(component, differences)]
    if len(groups) < 2:
        raise ValueError("need at least two disjoint sets of repeated runs")
    mean, _, ci = sample([fmean(values) for _, values in groups])
    return dict(n=len(errors), correct=correct, better=better, groups=len(groups),
                median=median(errors), p90=sorted(errors)[ceil(.9 * len(errors)) - 1],
                difference=mean, half95=ci[1] - mean)


def show_repeats():
    print("Absolute change within the same arm, later vs first two blocks (%)")
    print("Metric | Sequences | Median | P90 | At least 3%")
    for metric, v in within_arm_drift().items():
        print(metric, len(v), f"{median(v):.5f}", f"{sorted(v)[ceil(.9 * len(v)) - 1]:.5f}",
              sum(x >= 3 for x in v), sep=" | ")
    trials = list(repeated_changes())
    print("Absolute errors in percentage points, first two balanced pairs predicting later pairs")
    print("Early | Later | N | Same sign | Beat zero | Median | P90 | Sets | Error minus zero ± 95% CI")
    for outcome in ("wall", "cpu", "ins", "fills", "peak"):
        predictors = ("wall", "cpu", "ins", "fills") if outcome in ("wall", "cpu") else (outcome,)
        for predictor in predictors:
            r = repeat_error(trials, predictor, outcome)
            print(predictor, outcome, r["n"], r["correct"], r["better"], f'{r["median"]:.5f}',
                  f'{r["p90"]:.5f}', r["groups"], f'{r["difference"]:+.3f} ± {r["half95"]:.3f}', sep=" | ")


def complete_blocks(rows):
    blocks = defaultdict(dict)
    for row in rows:
        block = (row["group"], row["block"])
        arm = row["arm"]
        if arm in blocks[block]:
            raise ValueError(f"duplicate observation in {block} {arm}")
        blocks[block][arm] = row

    for key, block in blocks.items():
        if ("A" not in block or len(block) < 2 or sorted(block["A"]["order"]) != sorted(block)
                or any(r["order"] != block["A"]["order"] for r in block.values())):
            raise ValueError(f"incomplete block {key}")
        yield key, block


def followup_pairs(rows):
    """Keep each control with its block and pool only identical image pairs."""
    pairs = defaultdict(list)
    images = {}
    for key, block in complete_blocks(rows):
        control = block["A"]
        for arm, row in block.items():
            if arm == "A":
                continue
            name = row["experiment"] + arm
            ids = control["build"], row["build"]
            if images.setdefault(name, ids) != ids:
                raise ValueError(f"mixed executable pairs for {name}")
            pairs[name].append(tuple(
                dict(key=(*key, x["arm"]), other=other_cpu(x),
                     wall=float(x["wall_s"]), cpu=float(x["cpu_s"]),
                     ins=float(x["ins"]), peak=float(x["peak_kib"]),
                     proofs={p: int(x[p + "_ins"]) for p in PROOFS if p + "_ins" in x})
                for x in (control, row)))
    if any(len(p) < 2 for p in pairs.values()):
        raise ValueError("a comparison needs at least two pairs")
    return dict(pairs)


def crossed_blocks(rows):
    """A is the control, B and C the separate edits, D their combination."""
    blocks = []
    images = set()
    for (group, _), block in complete_blocks(rows):
        if sorted(block) != list("ABCD"):
            raise ValueError("expected four arms")
        ordered = [block[k] for k in "ABCD"]
        if len({r["build"] for r in ordered}) != 4:
            raise ValueError("expected four distinct images")
        images.add((group, tuple((r["experiment"], r["build"]) for r in ordered)))
        blocks.append(ordered)
    if len(images) != 1 or len(blocks) < 2:
        raise ValueError("need repeated blocks of the same four images")
    return blocks


def show_cross():
    blocks = crossed_blocks(evidence("cross-arena"))
    print(" | ".join(f'{r["arm"]} {r["experiment"]}' for r in blocks[0]))
    print("Metric | B−A | C−A | D−A | D−B−C+A (mean ± 95% CI)")
    for field, scale in (("wall_s", 1), ("cpu_s", 1), ("other_s", 1),
                         ("mathlib_before_s", 1), ("mathlib_pre_s", 1), ("mathlib_finish_s", 1),
                         ("ins", 1e9), ("fills", 1e9), ("branch_misses", 1e9),
                         ("peak_kib", 2**20), ("median_kib", 2**20)):
        values = [[float(r[field]) / scale for r in block] for block in blocks]
        cells = []
        for i in (1, 2, 3):
            mean, _, ci = sample([row[i] - row[0] for row in values])
            cells.append(f"{mean:+.3f} ± {ci[1] - mean:.3f}")
        effect = crossed_estimate(values)["interaction"]
        cells.append(f'{effect["mean"]:+.3f} ± {effect["mean_ci95"][1] - effect["mean"]:.3f}')
        unit = " (billions)" if scale == 1e9 else ""
        print(field.replace("_kib", " (GiB)") + unit, *cells, sep=" | ")


def followups():
    def rows():
        for source in ("consumer-demand-arena", "decision-arena", *TEAM_RUNS):
            for row in evidence(source):
                if source == "consumer-demand-arena":
                    row["experiment"] = "1415"
                row.setdefault("group", row["experiment"])
                yield row
    pairs = followup_pairs(rows())
    labels = descriptions()
    return {name: label(labels, name)[0] for name in pairs}, pairs


def complete_review():
    """Count the whole search without pooling effects across experiments."""
    axes, pairs = experiments()
    later_axes, later = followups()
    if pairs.keys() & later.keys():
        raise ValueError("a comparison occurs in both review periods")
    return axes | later_axes, pairs | later


def deadline(cpu, start, post, factor, *, lanes=8, target=60):
    """Speed up only Mathlib after team launch, keeping all other costs fixed."""
    if not (all(map(isfinite, (cpu, start, post, factor, lanes, target)))
            and factor >= 1 and 0 < post <= cpu and start >= 0 and lanes > 0 and target > 0):
        raise ValueError("invalid workload or speedup")
    remaining = post / factor
    work = cpu - post + remaining
    finish = start + remaining / lanes
    # One second spent after launch also counts toward total work.
    # The larger lower bound applies to this run, before averaging runs.
    return work - lanes * target, finish - target, max(work / lanes, finish)


def show_deadlines(factor):
    print(f"Mathlib after launch at {factor:g}×, Intel 8 CPUs, target 60 s")
    print("Archive | Trial | Runs | Excess CPU-s | Launch too late (s) | Lower bound (s)")
    # Later replications use the same team boundary. Keep them out of
    # the original review when evaluating its predictions.
    for source in (*TEAM_RUNS, *LATER_TEAM_RUNS):
        trials = defaultdict(list)
        for row in evidence(source):
            trials[row["experiment"], row["build"]].append(deadline(
                float(row["cpu_s"]), float(row["mathlib_pre_s"]),
                float(row["mathlib_post_s"]), factor))
        for (trial, image), observations in trials.items():
            cells = []
            for values in zip(*observations):
                mean, _, ci = sample(values)
                cells.append(f"{mean:.2f} ± {ci[1] - mean:.2f}" if ci else f"{mean:.2f}")
            print(source, f"{trial} ({image[:8]})", len(observations), *cells, sep=" | ")


def measured_comparisons():
    for _, comparisons in (experiments(), followups()):
        for name, pairs in comparisons.items():
            yield name, "Arena", pairs

    # Check that both stages used the same binaries before splitting.
    fresh = (r for source in ("replication-arena", *LATER_TEAM_RUNS)
             for r in evidence(source))
    for name, pairs in followup_pairs(fresh).items():
        stages = defaultdict(list)
        for a, b in pairs:
            stages[a["key"][0]].append((a, b))
        for stage, blocks in stages.items():
            yield name, f"Arena {stage}", blocks

    # The earlier small tests have per-block observations. Keep repeated
    # candidates separate when either the control or the proof changed.
    trials = defaultdict(list)
    for r in evidence("retrospective-followup"):
        trials[r["case"], r["group"]].append(
            dict(r, experiment=r["version"], build=r["image"], ins=r["instructions"]))
    for (case, group), rows in trials.items():
        comparisons = followup_pairs(rows)
        base = next(r["version"] for r in rows if r["arm"] == "A")
        for name, pairs in comparisons.items():
            yield name[:-1], f"{case} {group} {base}→{name[:-1]}", pairs


def linked_screens():
    # A single screen may have several arms. The winning arm can have
    # a different letter in Arena. Match both image IDs before naming it.
    screens = defaultdict(list)
    for r in evidence("retrospective-pilots"):
        if r["status"] == "usable":
            key = (r["screen"], r["control"], r["candidate"])
            screens[key].append(r)
    links = defaultdict(list)
    for row in evidence("retrospective-effects"):
        for number in filter(None, row["local_screen_ids"].split("/")):
            links[number, row["control"], row["candidate"]].append(row["experiment"])
    for key, names in links.items():
        if len(screens[key]) != 1:
            raise ValueError(f"missing or ambiguous screen images {key}")
        r, = screens[key]
        yield names, f"{r['case']} screen {r['screen']}{r['arm']}", r


def matches(terms):
    """Return comparable effects separately for every proof, build and control."""
    labels = descriptions()

    def selected(name, context, axis, change):
        text = f"{name} {context} {axis} {change}".casefold()
        numbers = [n[:-1] if n[-1].isalpha() else n for n in name.split("/")]
        return all(t in numbers if t.isdecimal() else t.casefold() in text for t in terms)

    def interval(point, lo, hi):
        return f"{float(point):+.3f}% [{float(lo):+.3f}, {float(hi):+.3f}]"

    def effect(pairs, metric):
        if any(not x[metric] for p in pairs for x in p):
            return "unavailable"
        e = estimate([(float(a[metric]), float(b[metric])) for a, b in pairs])
        return interval(e["change_percent"], *e["change_percent_ci95"])

    metrics = ("wall", "cpu", "ins", "peak")

    def saved(row):
        return [interval(*(row[m + "_pct" + s] for s in ("", "_lo", "_hi"))) for m in metrics]

    for name, context, pairs in measured_comparisons():
        description = label(labels, name)
        if selected(name, context, *description):
            yield (name, *description, context, len(pairs), *(effect(pairs, m) for m in metrics))

    for names, context, r in linked_screens():
        name = "/".join(names)
        description = labels[names[0]]
        if selected(name, context, *description):
            yield (name, *description, context, int(r["n"]), *saved(r))

    for source in SCREENS:
        for r in evidence(source):
            name = r["experiment"]
            # A different control can isolate a different decision even
            # with exactly the same candidate (e.g. 1446 and 1452).
            description = (r["axis"], r["change"]) if "change" in r else labels[name]
            contrast = (f"{r['build']} {r['base']}→{name}" if "base" in r
                        else f"{r.get('control_arm', 'A')}→{r['arm']}")
            context = f"{r['case']} {r['group']} {contrast}"
            if selected(name, context, *description):
                yield (name, *description, context, int(r["n"]), *saved(r))


def build_transfer(rows, metric):
    """Give each proof and ordered pair of source trees one vote per recipe."""
    blocks = defaultdict(dict)
    reports = {}
    images = {}
    for r in rows:
        key = (r["proof"], r["base_source"], r["source"])
        for prefix in ("base_", ""):
            source = r[prefix + "source"]
            report = r[prefix + "report"]
            if reports.setdefault((key[0], source), report) != report:
                raise ValueError("different verdict or resource accounting")
        trial = (r["group"], r["case"], r["contrast"])
        if len(r["contrast"]) != 2 or sorted(r["order"]) != sorted(r["contrast"]):
            raise ValueError(f"invalid order in {trial}")
        identity = (key, r["recipe"], r["base_image"], r["image"])
        if images.setdefault(trial, identity) != identity:
            raise ValueError(f"mixed builds in {trial}")
        if r["block"] in blocks[trial]:
            raise ValueError(f"duplicate observation in {trial}")
        blocks[trial][r["block"]] = r

    directions = defaultdict(lambda: defaultdict(set))
    for trial, group in blocks.items():
        key, recipe, _, _ = images[trial]
        if len({r["order"] for r in group.values()}) != 2:
            raise ValueError(f"missing reverse order in {trial}")
        pairs = [(float(r["base_" + metric]), float(r[metric])) for r in group.values()]
        lo, hi = estimate(pairs)["change_percent_ci95"]
        directions[key][recipe].add("lower" if hi < 0 else "higher" if lo > 0 else "uncertain")

    def verdict(signs):
        # Repeated screens share images and sometimes controls. Require
        # agreement across screens instead of pooling the measurements.
        return next(iter(signs)) if len(signs) == 1 else "uncertain"

    counts = Counter()
    for key, builds in directions.items():
        if set(builds) != {"O2", "PGO"}:
            raise ValueError(f"unmatched recipes for {key}")
        counts[verdict(builds["O2"]), verdict(builds["PGO"])] += 1
    return counts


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


def balance(blocks):
    """Account for the eight CPUs in this archive, retaining within-pair covariance."""
    def parts(run):
        wall = run["wall"]
        work, other = run["cpu"], run["other"]
        if other is None or not all(map(isfinite, (wall, work, other))) or wall <= 0:
            raise ValueError("missing or invalid host measurement")
        # A shorter observation alone can reduce other busy seconds.
        # Report the average number of other busy CPUs separately.
        return wall, work / 8, other / 8, wall - (work + other) / 8, other / wall

    def changes(before, after):
        return [y - x for x, y in zip(parts(before), parts(after))]

    columns = zip(*(changes(a, b) for a, b in blocks))
    return {name: summarize_change(values) for name, values in
            zip(("wall", "checker", "other", "remaining", "other_cpus"), columns, strict=True)}


def show_balance():
    axes, pairs = complete_review()
    print("Candidate minus control, paired means ± 95% CI on eight Intel CPUs")
    print("Trial | Decision | Pairs | Wall s | Checker s | Other s | Remaining s | Other busy CPUs")
    largest = Counter()
    load_changes = 0
    for name, blocks in pairs.items():
        parts = balance(blocks)
        terms = ("checker", "other", "remaining")
        largest[max(terms, key=lambda k: abs(parts[k]["mean"]))] += 1
        lo, hi = parts["other_cpus"]["mean_ci95"]
        load_changes += lo > 0 or hi < 0
        cells = []
        for v in parts.values():
            mean = v["mean"]
            cells.append(f"{mean:+.3f} ± {v['mean_ci95'][1] - mean:.3f}")
        print(name, axes[name], len(blocks), *cells, sep=" | ")
    print("Largest absolute contribution by point estimate", dict(largest))
    print("Other busy CPUs changed with a 95% interval excluding zero", load_changes, "of", len(pairs))


def transfer(blocks, selected):
    """Compare a subset with its disjoint complement within each paired run."""
    if not selected or len(set(selected)) != len(selected):
        raise ValueError("select at least one proof, each only once")

    def split(run):
        part = sum(run["proofs"][p] for p in selected)
        if not 0 < part < run["ins"]:
            raise ValueError("invalid instruction subtotal")
        return part, run["ins"] - part

    def changes(a, b):
        selected_pct, rest_pct = [100 * (y - x) / x for x, y in zip(split(a), split(b))]
        return selected_pct, rest_pct, selected_pct - rest_pct

    return [summarize_change(values) for values in zip(*(changes(a, b) for a, b in blocks))]


def show_transfer(selected):
    print("Retired instructions, paired mean ± 95% CI, same runs with disjoint exports")
    print("Trial | Pairs |", " + ".join(selected), "(%) | Remaining exports (%) | Difference (pp)")
    opposite, resolved = [], []
    for name, blocks in followups()[1].items():
        effects = transfer(blocks, selected)
        a, b, _ = effects
        if a["mean"] * b["mean"] < 0:
            opposite.append(name)
            if all(x["mean_ci95"][0] * x["mean_ci95"][1] > 0 for x in (a, b)):
                resolved.append(name)
        cells = [f'{v["mean"]:+.4f} ± {v["mean_ci95"][1] - v["mean"]:.4f}' for v in effects]
        print(name, len(blocks), *cells, sep=" | ")
    print("Opposite point estimates", len(opposite), *opposite)
    print("Opposite with both intervals excluding zero", len(resolved), *resolved)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--all", action="store_true", help="account for both review periods together")
    mode.add_argument("--repeatability", action="store_true",
                      help="compare forecasts from the first two pairs with predicting zero change")
    mode.add_argument("--followups", action="store_true", help="review the Arena trials after the first 500")
    mode.add_argument("--builds", action="store_true", help="compare quick and optimized builds on matched proofs")
    mode.add_argument("--balance", action="store_true",
                      help="split elapsed changes into checker CPU, other CPU and remaining capacity")
    mode.add_argument("--transfer", nargs="+", choices=PROOFS,
                      help="compare instruction changes on selected proofs with the remaining Arena exports")
    mode.add_argument("--budget", type=float, metavar="SPEEDUP",
                      help="test a Mathlib speedup against CPU and launch constraints")
    mode.add_argument("--find", nargs="+", help="match all terms in named Arena comparisons and smaller tests")
    mode.add_argument("--cross", action="store_true", help="compare the reader and constant cache alone and together")
    args = parser.parse_args()
    if args.cross:
        show_cross()
        return
    if args.repeatability:
        show_repeats()
        return
    if args.balance:
        show_balance()
        return
    if args.transfer:
        if len(set(args.transfer)) != len(args.transfer):
            parser.error("select each proof only once")
        show_transfer(args.transfer)
        return
    if args.budget is not None:
        if not isfinite(args.budget) or args.budget < 1:
            parser.error("--budget needs a finite speedup of at least one")
        show_deadlines(args.budget)
        return
    if args.builds:
        print("Metric | Quick build | Optimized lower | Higher | Uncertain")
        for metric in ("ins", "cpu", "wall", "peak_kib"):
            counts = build_transfer(evidence("retrospective-builds"), metric)
            for quick in ("lower", "higher", "uncertain"):
                print(metric, quick, *(counts[quick, p] for p in ("lower", "higher", "uncertain")), sep=" | ")
        return
    if args.find:
        print("Trial | Decision | Change | Test | Pairs | Wall | CPU | Instructions | Peak RSS (%, 95% CI)")
        for row in matches(args.find):
            print(*row, sep=" | ")
        return
    if args.all:
        axes, pairs = complete_review()
    else:
        axes, pairs = followups() if args.followups else experiments()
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
    for outcome in ("lower", "higher"):
        print("Elapsed", outcome, *(r["name"] for r in results if r["wall"] == outcome))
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
