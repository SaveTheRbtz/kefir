from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import acceptance
import arena
import variation


def batch(number, changes, population="idle"):
    """Model a deterministic compiler. Each clean rebuild gets the same bytes."""
    builds = {k: dict(build_id=f"{k}-{number}", source=k, image=k, profile=k, training="same",
                      recipe=dict(settings=acceptance.SETTINGS)) for k in acceptance.ARMS}
    condition = dict(population=population, max_other_cpus=0.2)

    def run(index, arm, seconds):
        rival = 0.8 * seconds if population == "contention" else 0
        return dict(run_id=f"{arm}-{number}-{index}", build_id=builds[arm]["build_id"],
                    checker_sha256=arm, arena=acceptance.PIN, resource_profile="16GiB",
                    elapsed_seconds=seconds, child_cpu_seconds=6 * seconds,
                    host_busy_cpu_seconds=6.1 * seconds + rival, rival_cpu_seconds=rival,
                    jobs=8, cpus="0,1,2,3,4,5,6,7", environment={}, proof_threads=None,
                    file_scheduling="shared",
                    load_condition=condition, cases=278, outcomes={"accept": 162, "reject": 116},
                    counts={}, results=[dict(name=str(i), outcome="accept" if i < 162 else "reject",
                                              seconds=seconds / 278, counts={}, accounting_changes={}) for i in range(278)])

    trials = [dict(order=list(acceptance.ARMS[::(-1 if i % 2 else 1)]),
                   baseline=run(i, "baseline", 10), candidate=run(i, "candidate", 10 + change))
              for i, change in enumerate(changes)]
    return dict(builds=builds, trials=trials, corpus=acceptance.CORPUS, eligible=True,
                started=f"2026-12-27T0{number}:00:00+00:00", preflight_cpus=0.1)


class AcceptanceTests(unittest.TestCase):
    def test_published_series_requires_same_corpus_and_each_exit_status(self):
        cases, refs, pin = acceptance.inputs(json.loads(arena.PINNED_RESULTS.read_bytes()))
        block = batch(1, [0])
        block["corpus"] = pin
        for arm in acceptance.ARMS:
            run = block["trials"][0][arm]
            run.update(arena=arena.ARENA_514, cases=len(cases), resource_profile=arena.STANDARD_PROFILES[21],
                       reference=dict(revision=arena.KEFIR_514, oracle_sha256=pin),
                       outcomes=dict(accept=273, reject=225, input_error=16))
            run["results"] = [
                dict(name=c["name"], outcome=json.loads(refs[c["name"]]["stdout"])["outcome"],
                     exit_code=refs[c["name"]]["exit_code"], seconds=run["elapsed_seconds"]/len(cases),
                     counts={}, accounting_changes={}) for c in cases]
        self.assertEqual(acceptance.summarize([block])["cases"], 514)
        grouped = deepcopy(block)
        for arm in acceptance.ARMS:
            run = grouped["trials"][0][arm]
            run.update(file_scheduling="single-process", jobs=1,
                       process=dict(process_exit=1, seconds=run["elapsed_seconds"], start_seconds=0))
            for r in run["results"]:
                del r["exit_code"], r["seconds"], r["counts"]
        self.assertEqual(acceptance.summarize([grouped])["cases"], 514)
        run["process"]["process_exit"] = 3
        with self.assertRaisesRegex(ValueError, "process exit"):
            acceptance.summarize([grouped])
        old = deepcopy(block)
        revision = "2c1a9450204a53fb49a15d32725f036e224f717c"
        native, digest = arena.PUBLICATIONS_514[revision]
        for arm in acceptance.ARMS:
            old["trials"][0][arm].update(arena=revision, reference=dict(revision=native, oracle_sha256=digest))
        with self.assertRaisesRegex(ValueError, "514 published"):
            acceptance.summarize([old])
        old["corpus"] = digest
        self.assertEqual(acceptance.summarize([old])["cases"], 514)
        with self.assertRaisesRegex(ValueError, "corpus"):
            acceptance.summarize([block, old])
        with self.assertRaisesRegex(ValueError, "corpus"):
            acceptance.summarize([block, batch(2, [0])])
        for arm in acceptance.ARMS:
            rows = block["trials"][0][arm]["results"]
            next(r for r in rows if r["outcome"] == "input_error")["exit_code"] = 3
        with self.assertRaisesRegex(ValueError, "514 published"):
            acceptance.summarize([block])

    def test_build_means_are_the_independent_observations(self):
        blocks = [batch(1, [-1, -3]), batch(2, [2, -2]), batch(3, [-3, -5])]
        report = acceptance.summarize(blocks)
        self.assertEqual(report["independent_build_pairs"], 3)
        self.assertEqual(report["pairs_per_build"], 2)
        self.assertEqual(report["distinct_images"]["candidate"], 1)
        self.assertEqual(report["distinct_profiles"]["candidate"], 1)
        self.assertEqual(report["across_builds"]["elapsed_seconds"],
                         variation.estimate([(10, 8), (10, 10), (10, 6)]))
        expected = variation.estimate([(10, 9), (10, 7)])
        expected.update(started=blocks[0]["started"], order=[t["order"] for t in blocks[0]["trials"]])
        self.assertEqual(report["fixed_image_seconds"][0], expected)

    def test_executions_alone_cannot_estimate_build_variation(self):
        report = acceptance.summarize([batch(1, [1, -1, 2, -2])])
        self.assertIsNone(report["across_builds"]["elapsed_seconds"]["difference_ci95"])
        self.assertIsNotNone(report["fixed_image_seconds"][0]["difference_ci95"])

    def test_rejects_pseudoreplication_and_changes_of_experiment(self):
        a, b = batch(1, [0, 1]), batch(2, [1, -1])
        for key in ("source", "training", "recipe", "image", "build_id"):
            changed = deepcopy(b)
            changed["builds"]["candidate"][key] = "candidate-1"
            with self.subTest(key=key), self.assertRaises(ValueError):
                acceptance.summarize([a, changed])
        for key, value in [("run_id", "candidate-1-0"), ("cpus", "0,1"),
                           ("child_cpu_seconds", float("nan")), ("proof_threads", 1),
                           ("counts", {"instructions": 123}), ("trace_pids", True),
                           ("cache_stats_enabled", True), ("system_counters", {"reads": 1})]:
            changed = deepcopy(b)
            changed["trials"][0]["candidate"][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                acceptance.summarize([a, changed])
        for other in (batch(2, []), batch(2, [0]), dict(b, eligible=False), dict(b, preflight_cpus=1),
                      dict(b, corpus="unknown"), batch(2, [0, 1], "contention")):
            with self.assertRaises(ValueError):
                acceptance.summarize([a, other])
        changed = deepcopy(b)
        changed["trials"][0]["candidate"]["results"][7]["accounting_changes"] = {"work_charged": [9, 10]}
        with self.assertRaisesRegex(ValueError, "accounting"):
            acceptance.summarize([a, changed])
        b["trials"][1]["order"] = b["trials"][0]["order"]
        with self.assertRaisesRegex(ValueError, "order"):
            acceptance.summarize([a, b])

    def test_only_execution_costs_may_vary_on_revision_27(self):
        block = batch(1, [1, 2])
        for trial in block["trials"]:
            for arm in acceptance.ARMS:
                trial[arm]["resource_profile"] = arena.STANDARD_PROFILES[27]
        costs = block["trials"][1]["candidate"]["results"][0]["accounting_changes"]
        costs.update(work_charged=[100, 99], peak_live_capacity_bytes=[40, 60])
        acceptance.summarize([block])
        costs.update(records=[8, 9])
        with self.assertRaisesRegex(ValueError, "accounting"):
            acceptance.summarize([block])

    def test_recheck_delivered_load_for_every_arm(self):
        loaded = batch(1, [0, 2], "contention")
        result = acceptance.summarize([loaded])["across_builds"]
        pool = variation.process_pool(loaded["trials"][0]["candidate"])
        self.assertAlmostEqual(pool["mean_rival_busy_cpus"], 0.8)
        self.assertAlmostEqual(pool["mean_other_busy_cpus"], 0.1)
        self.assertAlmostEqual(result["other_busy_cpus"]["baseline_mean"], 0.1)
        self.assertAlmostEqual(result["other_busy_cpus"]["candidate_mean"], 0.1)
        for rival, unrelated in [(0, 0.1), (0.2, 0.1), (0.8, 0.4), (0.8, -0.5)]:
            changed = deepcopy(loaded)
            r = changed["trials"][1]["candidate"]
            r["rival_cpu_seconds"] = rival * r["elapsed_seconds"]
            r["host_busy_cpu_seconds"] = (6 + rival + unrelated) * r["elapsed_seconds"]
            with self.subTest(rival=rival), self.assertRaisesRegex(ValueError, "load"):
                acceptance.summarize([changed])

    def test_variation_cannot_pool_populations_or_builds(self):
        a = batch(1, [0])["trials"][0]["baseline"]
        for b in (batch(1, [0], "contention")["trials"][0]["baseline"],
                  dict(a, run_id="new", load_condition=None),
                  dict(a, run_id="new", build_id="new")):
            with self.assertRaises(ValueError):
                variation.summarize([[a], [b]], repeated=True)

    def test_load_stops_if_the_checker_raises(self):
        with self.assertRaisesRegex(RuntimeError, "checker"):
            with acceptance.competition("contention"):
                raise RuntimeError("checker failed")

    def test_direct_runner_keeps_both_arms_when_load_changes(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            args = SimpleNamespace(builds=root, results=root / "cases.json", exports=root,
                                   output=root / "batch.json", allocator_env=[], population="idle",
                                   candidate_first=True, pairs=1, max_other_cpus=.2)
            receipt = batch(1, [1])
            for arm, b in receipt["builds"].items():
                path = root / arm / "pgo/kefir"
                path.parent.mkdir(parents=True)
                path.write_text(arm)
                b["image"] = acceptance.arena.digest(path)
            (root / "builds.json").write_text(json.dumps(receipt["builds"]))
            export = root / "one.ndjson"
            export.write_bytes(b"a")
            digest = acceptance.arena.digest(export)
            pin = sha256(json.dumps([("one", 1, digest)]).encode()).hexdigest()
            args.results.write_text(json.dumps(dict(meta={"git_revision": acceptance.PIN},
                                                   tests=[dict(name="one", size=1, sha256=digest)],
                                                   results=[dict(test="one", checker="kefir")])))

            def run(opts, cases, refs, events, image, data):
                self.assertEqual(events, [])
                self.assertFalse(opts.system_events)
                self.assertFalse(getattr(opts, "trace_pids", False))
                arm = opts.checker.read_text()
                r = receipt["trials"][0][arm]
                r.update(checker_sha256=image)
                if arm == "baseline":
                    r["host_busy_cpu_seconds"] += 10
                return r

            with patch("acceptance.CORPUS", pin), patch("acceptance.sleep"), \
                    patch("arena.host_busy_seconds", return_value=1), patch("arena.measure", side_effect=run):
                with self.assertRaisesRegex(ValueError, "diagnostics only"):
                    acceptance.measure(args)
            saved = json.loads(args.output.read_bytes())
            self.assertFalse(saved["eligible"])
            self.assertEqual(saved["trials"][0]["order"], ["candidate", "baseline"])
            with self.assertRaisesRegex(ValueError, "planned load"):
                acceptance.summarize([dict(saved, corpus=acceptance.CORPUS)])

    def test_build_receipt_binds_image_to_fresh_training(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "build"
            config = {"settings": acceptance.SETTINGS}

            def fake_build(command, cwd, env, check):
                self.assertEqual(command[-1], "--synthetic")
                self.assertEqual(cwd, root)
                self.assertEqual(env["CARGO_INCREMENTAL"], "0")
                out = Path(env["CARGO_TARGET_DIR"]) / "pgo"
                out.mkdir()
                (out / "kefir").write_bytes(b"checker")
                (out / "training.sha256").write_text("a  training.ndjson\nb  invalid.ndjson\nd  arithmetic.ndjson\nc  merged.profdata\n")

            with patch("acceptance.recipe", return_value=config), patch("acceptance.source_id", return_value="src"), \
                    patch("acceptance.subprocess.run", side_effect=fake_build):
                b = acceptance.build(root, dest)
                self.assertEqual(b["profile"], "c")
                self.assertEqual(b["image"], acceptance.arena.digest(dest / "pgo/kefir"))
                self.assertEqual(b["training"], {"training.ndjson": "a", "invalid.ndjson": "b", "arithmetic.ndjson": "d"})
                with self.assertRaises(FileExistsError):
                    acceptance.build(root, dest)
