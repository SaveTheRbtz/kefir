from copy import deepcopy
import csv
import json
import unittest

import zen3


def fixture(task="arena"):
    image = dict(source="test", revision=zen3.FORK, budget=16, mode="pgo", lto="fat",
                 opt_level=3, cpu="znver3", profile_sha256="a" * 64, features=[],
                 codegen_units=1, overflow_checks=True, target="x86_64-pc-windows-msvc",
                 allocator="Windows system")
    trial = dict(task=task, source="test", revision=zen3.FORK, block=0, binary="A",
                 budget=16, input="hash", jobs=[2, 22] if task == "arena" else [1, 0],
                 options=["--axiom-policy=allow-all-declared-axioms"], period=0.05, seconds=120, instructions=10**12,
                 peak=4 << 30, median=1 << 30, samples=2400, trace_lost=0, buffers_lost=0,
                 gaps=0, matched=278, resource_profile="standard", mismatches=[],
                 outcomes={"accept": 162, "reject": 116})
    return dict(original=zen3.FORK, current="a" * 40, inputs={task: "hash"},
                images={"A": image}, trials=[trial])


def branch_fixture(task="arena"):
    data = fixture(task)
    data["images"]["A"].update(revision=data["current"], features=["short-graph-hash", "large-graph-cache"])
    data["trials"][0]["revision"] = data["current"]
    if task != "arena":
        data["trials"][0]["options"].append("--single-pass")
    return data


class ZenComparison(unittest.TestCase):
    def test_retention_no_longer_requires_a_build_feature(self):
        image = branch_fixture()["images"]["A"]
        zen3.check_image(image, image["revision"])
        image["features"] = ["short-graph-hash"]
        zen3.check_image(image, image["revision"])
        image["features"].append("cache-stats")
        with self.assertRaisesRegex(ValueError, "unqualified build"):
            zen3.check_image(image, image["revision"])

    def test_published_arena_reconciles_every_process_and_keeps_worker_counts_separate(self):
        path = zen3.BENCH / "evidence/zen3-arena-514"
        data = json.loads(path.with_suffix(".json").read_bytes())
        with path.with_suffix(".csv").open(newline="") as f:
            members = list(csv.DictReader(f))
        self.assertEqual(zen3.published_arena(data, members).result, "514/514")
        with self.assertRaisesRegex(ValueError, "incomplete Arena counters"):
            zen3.published_arena(data, members[:-1])
        with self.assertRaisesRegex(ValueError, "invalid Arena block"):
            zen3.published_arena(data, members + members[:1])
        changed = [dict(members[0], instructions="1"), *members[1:]]
        with self.assertRaisesRegex(ValueError, "incomplete Arena counters"):
            zen3.published_arena(data, changed)
        row = next(m for m in members if m["outcome"] == "input_error")
        row["exit"] = "3"
        with self.assertRaisesRegex(ValueError, "wrong Arena input or result"):
            zen3.published_arena(data, members)
        current, control = zen3.arena_series()
        self.assertEqual(current.revision, control.revision)
        self.assertNotIn("--proof-threads=8", current.runs[0]["options"])
        self.assertIn("--proof-threads=8", control.runs[0]["options"])

    def test_shared_queue_cannot_be_pooled_with_archived_schedules(self):
        data = fixture()
        old = data["trials"][0]
        current = dict(old, block=1, file_scheduling="shared", jobs=24)
        zen3.groups(dict(data, trials=[current]))
        for cases in ([old, current], [current, old], [dict(current, jobs=[2, 22])]):
            with self.assertRaisesRegex(ValueError, "file scheduling"):
                zen3.groups(dict(data, trials=cases))

    def test_per_export_counters_reconcile_with_the_complete_run(self):
        data = fixture()
        row = data["trials"][0]
        counts = {str(i): i + 1 for i in range(278)}
        usage = {k: dict(cpu_s=0.25, read_bytes=n) for k, n in counts.items()}
        row.update(case_instructions=counts, instructions=sum(counts.values()),
                   case_usage=usage, cpu_s=69.5, read_bytes=sum(counts.values()))
        zen3.render(data)
        for change in (dict(cpu_s=0), dict(instructions=None), dict(read_bytes=0),
                       dict(case_instructions={str(int(k) + 1): n for k, n in counts.items()}),
                       dict(case_usage=dict(list(usage.items())[1:]))):
            with self.subTest(fields=list(change)), self.assertRaises(ValueError):
                zen3.render(dict(data, trials=[row | change]))

    def test_timeout_is_not_a_completed_trial(self):
        data = fixture("grh")
        data["images"]["A"].update(budget=96, revision=data["current"],
                                   features=["short-graph-hash", "large-graph-cache"])
        stop = dict(data["trials"].pop(), status="timeout", exit_code=1, budget=96,
                    revision=data["current"],
                    started="2026-12-13T07:52:59.75+00:00", last_sample="2026-12-13T20:14:02+00:00",
                    runner_exit="2026-12-13T20:14:04+00:00")
        data["timeouts"] = [stop]
        self.assertIn("GRH | timeout ≥44,462 s | — | — | — |", zen3.render(data))
        for field, value in (("exit_code", 0), ("budget", 16), ("last_sample", stop["started"])):
            with self.subTest(field=field), self.assertRaises(ValueError):
                zen3.render(dict(data, timeouts=[dict(stop, **{field: value})]))

    def test_partial_refresh_preserves_other_workloads_and_fork(self):
        data = fixture()
        data["bytes"] = {"arena": 123}
        data["trials"][0]["utc"] = "2026-12-13T00:00:00+00:00"
        incoming = deepcopy(data)
        new = "b" * 40
        incoming["current"] = new
        incoming["trials"][0].update(revision=new, binary="B")
        incoming["images"]["B"] = dict(incoming["images"]["A"], revision=new,
                                      features=["short-graph-hash", "large-graph-cache"])
        refreshed = zen3.merge(data, incoming, "arena")
        self.assertEqual(refreshed["current"], dict(arena=new, ns="a"*40, grh="a"*40))
        self.assertEqual(refreshed["trials"], data["trials"] + incoming["trials"])
        self.assertEqual(zen3.merge(refreshed, incoming, "arena"), refreshed)
        incoming = deepcopy(incoming)
        incoming["trials"][0]["utc"] = "2026-12-12T00:00:00+00:00"
        with self.assertRaises(ValueError):
            zen3.merge(refreshed, incoming, "arena")

    def test_timeout_snapshot_updates_only_its_arm(self):
        data = fixture("grh")
        data["bytes"] = {"grh": 123}
        data["images"]["A"]["budget"] = 96
        data["trials"][0].update(budget=96, matched=1, outcomes={"accept": 1},
                                utc="2026-12-13T00:00:00+00:00",
                                report={"outcome": "accept", "code": "checked",
                                        "accounting": {"input_bytes": "123"}})
        new = "b" * 40
        incoming = deepcopy(data)
        incoming.update(current=new, trials=[])
        incoming["images"]["B"] = dict(incoming["images"]["A"], revision=new,
                                      features=["short-graph-hash", "large-graph-cache"])
        stop = dict(task="grh", status="timeout", exit_code=1, budget=96, block=0,
                    input="hash", binary="B", source="test", revision=new,
                    started="2026-12-13T01:00:00+00:00", last_sample="2026-12-13T02:00:00+00:00",
                    runner_exit="2026-12-13T02:00:01+00:00")
        incoming["timeouts"] = [stop]
        result = zen3.merge(data, incoming, "grh")
        self.assertEqual(result["trials"], data["trials"])
        summary, details = zen3.render(result).split("<details>")
        self.assertEqual(summary.count("| GRH |"), 1)
        self.assertIn("GRH | timeout ≥3,600 s | — | — | — |", summary)
        self.assertIn("GRH | `bbbbbbb` | timeout ≥3,600 s | 0 |", details)
        longer = dict(stop, last_sample="2026-12-13T03:00:00+00:00",
                      runner_exit="2026-12-13T03:00:01+00:00", limit_s=7200)
        refreshed = zen3.merge(data, dict(incoming, timeouts=[longer]), "grh")
        self.assertIn("GRH | timeout ≥7,200 s |", zen3.render(refreshed))
        self.assertEqual(zen3.merge(result, incoming, "grh"), result)
        older = deepcopy(incoming)
        older["timeouts"][0]["started"] = "2026-12-13T00:59:00+00:00"
        with self.assertRaises(ValueError):
            zen3.merge(result, older, "grh")

        # A timeout after one completed run must leave only that run in the mean.
        incoming["timeouts"] = [dict(stop, block=1)]
        incoming["trials"] = [dict(data["trials"][0], revision=new, binary="B",
                                    options=["--axiom-policy=allow-all-declared-axioms", "--single-pass"])]
        result = zen3.merge(data, incoming, "grh")
        self.assertIn("accept + timeout ≥3,600 s | 1 | 120.0", zen3.render(result))
        incoming["trials"][0]["block"] = 2
        with self.assertRaises(ValueError):
            zen3.merge(data, incoming, "grh")

    def test_run_is_observation(self):
        data = branch_fixture()
        self.assertIn("278/278 | 1 | 120.0 | 1.000 | 4.00 | 1.00 |", zen3.render(data))
        second = dict(data["trials"][0], block=1, seconds=122, samples=2440, median=3 << 30)
        data["trials"].append(second)
        line = next(s for s in zen3.render(data).splitlines() if "278/278" in s)
        self.assertIn("2 | 121.0 ± 12.7", line)
        self.assertIn("2.00 ± 12.71", line)

    def test_overview_uses_one_table_and_skips_incomplete_work(self):
        data = branch_fixture()
        rows, _ = zen3.comparisons_for(data, None)
        other = zen3.Comparison("Other", "a", "2/3", [dict(seconds=75, peak=5 << 30)], [])
        result = zen3.overview([*rows, other])
        self.assertEqual(result.count("| Workload |"), 1)
        self.assertIn("| Instructions (billions) |", result)
        self.assertNotIn("vs. original", result)
        self.assertIn("| Arena | 278/278 | **120.0** | 1,000.0 | 4.00 |", result)
        self.assertIn("| Other | 2/3 | **75.0** | — | 5.00 |", result)
        self.assertNotIn("pending", result)
        self.assertNotIn("<details>", result)

    def test_overview_orders_by_mean_elapsed_and_pins_arena_and_other(self):
        def row(label, times, counts):
            runs = [dict(seconds=t, instructions=n, peak=1 << 30)
                    for t, n in zip(times, counts, strict=True)]
            return zen3.Comparison(label, "old", "accept", runs, [])

        unit = 10**9
        text = zen3.overview([
            row(zen3.OTHER, [100], [unit]),
            row("Short", [9, 1], [9 * unit, None]),
            row("Arena", [1], [unit]),
            row("Long", [5, 7], [unit, 3 * unit]),
        ], "new")
        lines = [line for line in text.splitlines() if " | **" in line]
        self.assertEqual([s.split()[1] for s in lines], ["Arena", "Long", "Short", "Other"])
        self.assertIn("| 2.0 ± 12.7 |", lines[1])
        self.assertIn("| — |", lines[2])

    def test_overview_separates_large_suites_and_marks_older_results(self):
        def case(seconds):
            return {1: {"new": dict(seconds=seconds, peak_bytes=2 << 30, outcome="accept")}}

        projects = {"arena": {"arena": case(120)},
                    "anthropics/formal-math": {"one": case(20), "two": case(11)},
                    zen3.ALPOGE: {"first": case(22), "second": case(14)},
                    "openai/math": {"small": case(30)}, "another": {"other": case(4)}}
        rows = list(zen3.project_rows((projects, "new")))
        self.assertEqual([(row.label, row.result, row.runs[0]["seconds"]) for row in rows],
                         [(zen3.FORMAL_LINK, "2/2", 31),
                          (f"[Alpoge](https://github.com/{zen3.ALPOGE})", "2/2", 36),
                          ("Other Lean projects", "2/2", 34)])
        old = zen3.Comparison("GRH", "12345678", "accept", [dict(seconds=90, peak=1 << 30)], [])
        text = zen3.overview([old, *rows], "new")
        self.assertIn("| GRH (`1234567`) | 1/1 |", text)
        self.assertNotIn("(`new`)", text)

    def test_a_complete_standalone_project_leaves_the_aggregate_once(self):
        data = branch_fixture("flt")
        data["inputs"] = zen3.inventory()[zen3.FERMAT]
        data["bytes"] = {"flt": 200}
        row = data["trials"][0]
        row.update(repo=zen3.FERMAT, input=data["inputs"]["flt"], size=200, matched=1,
                   outcomes={"accept": 1}, report=dict(outcome="accept", accounting={"input_bytes": "200"}))
        older = {zen3.FERMAT: {"flt": {1: {"old": dict(outcome="decline")}}},
                 "small": {"case": {1: {"old": dict(outcome="accept", seconds=12, peak_bytes=100)}}}}
        project = zen3.project_snapshot(data, zen3.FERMAT)
        separate, other = zen3.project_rows((older, "old"), project)
        self.assertEqual((separate.revision, separate.result), (data["current"], "1/1"))
        self.assertEqual(separate.runs[0]["instructions"], row["instructions"])
        self.assertEqual((other.label, other.revision, other.result), (zen3.OTHER, "old", "1/1"))
        self.assertEqual(other.runs[0]["seconds"], 12)
        for change in (dict(inputs={"flt": "other"}), dict(trials=[]),
                       dict(trials=[dict(row, gaps=1)]), dict(trials=[dict(row, size=199)])):
            with self.subTest(change=change), self.assertRaises(ValueError):
                zen3.project_snapshot(data | change, zen3.FERMAT)

    def test_refresh_uses_whole_cohorts_even_for_the_combined_row(self):
        def group(rev, **times):
            return {name: {1: {rev: dict(seconds=t, peak_bytes=1, outcome="accept")}}
                    for name, t in times.items()}

        older = {"openai/math": group("old", a=20, b=21), zen3.ALPOGE: group("old", x=50),
                 "p": group("old", a=1, b=2), "q": group("old", c=3)}
        latest = {"openai/math": group("new", a=40, c=5), zen3.ALPOGE: group("new", x=41),
                  "p": group("new", a=7), "q": group("new", c=8)}

        def summary():
            return [(r.revision, r.result, r.runs[0]["seconds"])
                    for r in zen3.project_rows((older, "old"), (latest, "new"))]

        self.assertEqual(summary(), [("old", "2/2", 41), ("new", "1/1", 41), ("old", "3/3", 6)])
        latest["openai/math"].update(group("new", b=4))
        latest["p"].update(group("new", b=9))
        self.assertEqual(summary(), [("new", "3/3", 49), ("new", "1/1", 41), ("new", "3/3", 24)])

    def test_partial_rebuilds_do_not_displace_a_broader_pass(self):
        def build(rev, **times):
            cases = {n: {1: {rev: dict(seconds=t, peak_bytes=1, outcome="accept")}}
                     for n, t in times.items()}
            return {"openai/math": cases}, rev

        first = build("a", x=32, y=12)
        middle = build("b", x=33, z=14)
        last = build("c", x=34, y=9)
        row, = zen3.project_rows(first, middle, last)
        self.assertEqual((row.revision, row.result, row.runs[0]["seconds"]), ("c", "2/2", 43))
        wide = build("d", x=33, y=10, z=6)
        row, = zen3.project_rows(first, wide, last)
        self.assertEqual((row.revision, row.result, row.runs[0]["seconds"]), ("d", "3/3", 49))

    def test_one_row_compares_unrounded_means_per_metric(self):
        data = branch_fixture()
        data["images"]["base"] = fixture()["images"]["A"]
        trial = data["trials"][0]
        trial.update(seconds=1.04, peak=6 << 30)
        data["trials"].append(dict(trial, revision=zen3.FORK, binary="base", seconds=2.04,
                                   peak=4 << 30, instructions=None))
        summary, details = zen3.render(data).split("<details>")
        self.assertEqual(summary.count("| Arena |"), 1)
        self.assertIn("| Arena | **1.0** (−49%) | 1.000 | 6.00 (+50%) | 1.00 (0%) |", summary)
        self.assertNotIn(zen3.FORK[:7], details)
        data["trials"][1]["seconds"] = 0
        with self.assertRaises(ValueError):
            zen3.render(data)

    def test_bad_coverage_or_different_protocol(self):
        for field, value in (("input", "other"), ("matched", 277), ("trace_lost", 1),
                             ("gaps", 3), ("period", 0.1), ("budget", 96),
                             ("mismatches", ["init"]), ("outcomes", {"accept": 278})):
            with self.subTest(field=field), self.assertRaises(ValueError):
                data = fixture()
                data["trials"][0][field] = value
                zen3.render(data)
        for field, value in (("mode", "generate"), ("features", ["cache-stats"]), ("lto", "off"),
                             ("overflow_checks", False), ("profile_sha256", "unchecked")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                data = fixture()
                data["images"]["A"][field] = value
                zen3.render(data)

    def test_no_reuse_or_mixed_binary(self):
        data = fixture()
        data["trials"].append(deepcopy(data["trials"][0]))
        with self.assertRaises(ValueError):
            zen3.render(data)
        data["trials"][1].update(binary="B", block=1)
        data["images"]["B"] = data["images"]["A"]
        with self.assertRaises(ValueError):
            zen3.render(data)

    def test_decline_and_missing_counter(self):
        data = branch_fixture("ns")
        data["trials"][0].update(matched=1, gaps=2, instructions=None,
                                 report={"outcome": "decline", "code": "storage"},
                                 outcomes={"decline": 1})
        self.assertIn("Navier–Stokes | `aaaaaaa` | decline | 1 | 120.0 | — |", zen3.render(data))
        data["trials"][0]["report"]["code"] = "resource.storage"
        self.assertIn("Navier–Stokes | decline (storage) | — | — | — |", zen3.render(data))

    def test_standalone_proof_must_read_every_byte(self):
        data = fixture("ns")
        data["bytes"] = {"ns": 123}
        row = data["trials"][0]
        row.update(matched=1, outcomes={"accept": 1}, report={
            "outcome": "accept", "code": "checked", "accounting": {"input_bytes": "122"}
        })
        with self.assertRaises(ValueError):
            zen3.render(data)
        row["report"]["accounting"]["input_bytes"] = "123"
        self.assertIn("Navier–Stokes | pending | — | — | — |", zen3.render(data))

    def test_no_edits_outside_section(self):
        current = f"title\n{zen3.START}\nold\n{zen3.END}\nbody\n"
        section = zen3.render(fixture())
        updated = zen3.update(current, section)
        self.assertEqual(updated, f"title\n{section}\nbody\n")
        self.assertEqual(zen3.update(updated, section), updated)
        for text in (current + current, current.replace(zen3.END, ""), zen3.END + zen3.START):
            with self.assertRaises(ValueError):
                zen3.update(text, section)
