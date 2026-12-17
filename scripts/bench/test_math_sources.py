"""Exercise the source queue without Windows, Git, networking or external proofs."""
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

# The runner is copied as flat files into the Windows benchmark directory.
with patch.object(sys, "path", [str(Path(__file__).parent / "windows"), *sys.path]):
    import math_builds
    import math_cases
    import math_export
    import math_library
    import math_modules as modules
    import math_snapshot
    import math_update
    from math_prepare import (AINTLIB, AINTLIB_TREE, TREE, HeadroomError, Workspace, build_batches, checkout_aintlib,
                              restore_patch_bytes)


class Sources(unittest.TestCase):
    @staticmethod
    def workspace(work, folder, *modules):
        work.project = folder
        work.receipt = folder / "full.json"
        receipt = dict(math=math_cases.REVISION, lean=math_cases.LEAN, mathlib=math_cases.MATHLIB,
                       lean4export=math_cases.EXPORTER, full=True, config_sha256="a"*64,
                       exporter_sha256="b"*64)
        work.receipt.write_text(json.dumps(receipt))
        artifacts = folder / ".lake/build/lib/lean/OAI"
        artifacts.mkdir(parents=True)
        for module in modules:
            (artifacts / (module + ".olean")).write_bytes(b"compiled")
        return receipt

    def test_lake_and_git_read_the_same_patch_even_in_a_crlf_checkout(self):
        blob = b"GIT binary patch\nliteral 0\nHcmV?d00001\n"
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "example.patch"
            path.write_bytes(blob.replace(b"\n", b"\r\n"))
            restore_patch_bytes(path, blob)
            self.assertEqual(path.read_bytes(), blob)
            restore_patch_bytes(path, blob)
            self.assertEqual(list(path.parent.iterdir()), [path])
            for modified in (blob + b"more", blob.replace(b"\n", b"\r\n", 1)):
                path.write_bytes(modified)
                with self.assertRaises(ValueError):
                    restore_patch_bytes(path, blob)
                self.assertEqual(path.read_bytes(), modified)

    def test_queue_bounds_each_pending_build_and_skips_completed_pairs(self):
        # The measurement and download drivers require Windows and Python 3.14.
        with (patch.dict(sys.modules, {"collect": Mock(), "math_download": Mock()}),
              patch.object(sys, "path", [str(Path(__file__).parent / "windows"), *sys.path])):
            import math_suite as suite

        jobs = {name: dict(solution_module=f"OAI.{name}", config=f"ComparatorChallenges/{name}.json")
                for name in ("A", "B", "C")}
        graph = {job["solution_module"]: set() for job in jobs.values()}
        with (TemporaryDirectory() as root,
              patch.object(suite, "HERE", Path(root)),
              patch.object(suite, "complete", side_effect=lambda name, *_: name == "B"),
              patch("math_prepare.Workspace") as factory,
              patch.object(modules, "parse_graph", return_value=(graph, graph)),
              patch.object(modules, "retire", return_value={}),
              patch.object(math_export, "solution") as export,
              patch.object(suite, "check") as check,
              patch("builtins.print")):
            self.workspace(factory.return_value, Path(root), "A", "C")
            export.return_value.__enter__.return_value = ("path", "sha", "source")
            suite.generated(jobs, {}, mathlib_only=True, batch_size=4)
            self.assertEqual(math_builds.coverage(Path(root), jobs), {"OAI.A", "OAI.C"})
        calls = factory.return_value.build.call_args_list
        self.assertCountEqual([c.args[0] for c in calls], [["A.json"], ["C.json"]])
        self.assertTrue(all(c.kwargs == {"batch_size": 4} for c in calls))
        self.assertEqual(check.call_count, 2)

    def test_headroom_stop_retires_the_group_and_leaves_its_root_pending(self):
        with (patch.dict(sys.modules, {"collect": Mock(), "math_download": Mock()}),
              patch.object(sys, "path", [str(Path(__file__).parent / "windows"), *sys.path])):
            import math_suite as suite

        jobs = {key: dict(solution_module=f"OAI.{key}", config=None) for key in ("A", "B")}
        graph = {"OAI.A": {"OAI.Shared"}, "OAI.B": {"OAI.Shared"}, "OAI.Shared": set()}
        packages = {key: set() for key in graph}
        with (TemporaryDirectory() as tmp,
              patch.object(suite, "HERE", Path(tmp)),
              patch("math_prepare.Workspace") as factory,
              patch.object(modules, "parse_graph", return_value=(graph, packages)),
              patch.object(modules, "retire", return_value={}) as retire,
              patch("builtins.print")):
            work = factory.return_value
            self.workspace(work, Path(tmp))
            work.build_module.side_effect = HeadroomError("stopped")
            with self.assertRaises(HeadroomError):
                suite.generated(jobs, None, full=True, batch_size=4, compile_only=jobs)
            work.build_module.assert_called_once()
            retire.assert_called_once_with(work, modules.schedule(jobs, graph, packages)[0], apply=True)
            self.assertEqual(retire.call_args.args[1]["retire"], ["OAI.A"])
            self.assertEqual(math_builds.pending(Path(tmp), jobs), jobs)

            retire.reset_mock()
            work.build_module.side_effect = OSError("child state unknown")
            with self.assertRaisesRegex(OSError, "child state unknown"):
                suite.generated(jobs, None, full=True, compile_only=jobs)
            retire.assert_not_called()

    def test_only_a_confirmed_watchdog_stop_allows_artifact_removal(self):
        with (TemporaryDirectory() as tmp,
              patch("math_prepare.shutil.disk_usage") as disk,
              patch("math_prepare.ct.windll", create=True) as windows,
              patch("math_prepare.subprocess.Popen") as popen,
              patch("math_prepare.subprocess.run") as stop):
            work = Workspace(root=tmp)
            disk.return_value.free = 31 << 30
            with self.assertRaises(HeadroomError):
                work.build_process(["lake"])
            popen.assert_not_called()

            disk.return_value.free = 40 << 30
            windows.kernel32.GlobalMemoryStatusEx.return_value = 0
            child = popen.return_value.__enter__.return_value
            child.wait.side_effect = subprocess.TimeoutExpired("lake", 2)
            child.poll.return_value = None
            child.pid = 123
            stop.return_value.returncode = 0
            with self.assertRaises(HeadroomError):
                work.build_process(["lake"])
            stop.assert_called_once_with(["taskkill.exe", "/T", "/F", "/PID", "123"])

            stop.return_value.returncode = 1
            with self.assertRaisesRegex(OSError, "Could not stop") as failure:
                work.build_process(["lake"])
            self.assertNotIsInstance(failure.exception, HeadroomError)

    def test_downloads_need_local_builds_and_shared_modules_compile_once(self):
        with (patch.dict(sys.modules, {"collect": Mock(), "math_download": Mock()}),
              patch.object(sys, "path", [str(Path(__file__).parent / "windows"), *sys.path])):
            import math_suite as suite
        jobs = {n: dict(config=f"ComparatorChallenges/{n}.json", solution_module=mod)
                for n, mod in (("A", "OAI.Shared"), ("B", "OAI.Shared"), ("C", "OAI.Other"))}
        graph = {"OAI.Shared": set()}
        with (TemporaryDirectory() as tmp,
              patch.object(suite, "HERE", Path(tmp)),
              patch("math_prepare.Workspace") as factory,
              patch.object(modules, "parse_graph", return_value=(graph, graph)),
              patch.object(modules, "retire", return_value={}),
              patch.object(math_export, "solution") as export,
              patch.object(suite, "check") as check,
              patch("builtins.print")):
            root = Path(tmp)
            receipt = self.workspace(factory.return_value, root, "Shared")
            (root / "runs").mkdir()
            (root / "runs/A.json").write_text(json.dumps(dict(task="A", input="1"*64)))
            row = dict(task="C", config=jobs["C"]["config"], corpus=math_cases.REVISION, export=receipt)
            (root / "runs/C.json").write_text(json.dumps(row))
            missing = math_builds.pending(root, jobs)
            self.assertEqual(set(missing), {"A", "B"})
            suite.generated(missing, None, full=True, batch_size=4, compile_only=missing)
            factory.return_value.build.assert_called_once()
            check.assert_not_called()
            export.assert_not_called()
            self.assertFalse(math_builds.pending(root, jobs))
            file, = (root / "source-builds").glob("*.json")
            corrupt = dict(json.loads(file.read_bytes()), module="OAI.Other")
            file.write_text(json.dumps(corrupt))
            with self.assertRaises(ValueError):
                math_builds.coverage(root, jobs)

    def test_no_build_receipt_on_failure_or_missing_artifact(self):
        job = dict(config="ComparatorChallenges/A.json", solution_module="OAI.A")
        with TemporaryDirectory() as tmp:
            root, work = Path(tmp), Mock()
            self.workspace(work, root)
            work.build.side_effect = [ValueError("failed"), None]
            for exc in (ValueError, FileNotFoundError):
                with self.assertRaises(exc):
                    math_builds.compile_root(root, work, "A", job, None, 4)
                self.assertFalse((root / "source-builds").exists())

    def test_remaining_roots_cover_sources_outside_challenges_and_umbrella(self):
        graph = {"solution": {"common"}, "common": set(),
                 "extra": {"common", "helper"}, "helper": set(), "standalone": set()}
        self.assertEqual(math_library.remaining_roots(graph, {"solution"}), ["extra", "standalone"])
        graph.update(cycle={"other"}, other={"cycle"})
        with self.assertRaises(ValueError):
            math_library.remaining_roots(graph, {"solution"})
        filename = (modules.HODGE / "HodgeConjecture/Variants.lean").as_posix()
        self.assertEqual(math_library.module_name(filename), "HodgeConjecture.Variants")

    def test_update_invalidates_every_transitive_user_of_an_edit(self):
        graph = {"A": {"B", "C"}, "B": {"X"}, "C": set(), "X": set(),
                 "D": {"C"}, "E": {"D", "X"}, "F": {"E"}}
        self.assertEqual(math_update.affected(graph, {"X"}), {"A", "B", "X", "E", "F"})
        self.assertEqual(math_update.affected(graph, set()), set())

    def test_update_reuses_only_roots_with_unchanged_imports_and_dependencies(self):
        jobs = {k: dict(config=f"ComparatorChallenges/{k}.json", solution_module="OAI." + k)
                for k in ("Original", "Stable")}
        library = {"library-001": dict(config=None, solution_module="OAI.Extra")}
        before = {j["config"]: "cfg" for j in jobs.values()}
        before.update({k: "old" for k in ["lakefile.lean", "OAI/Helper.lean", "OAI/Original.lean",
                                           "OAI/Stable.lean", "OAI/Extra.lean"]})
        after = before | {"OAI/Helper.lean": "changed"}
        graph = {"OAI.Original": {"OAI.Helper"}, "OAI.Helper": set(), "OAI.Stable": set(),
                 "OAI.Extra": set(), "OAI.Beal": set(), "OAI.FermatLastTheorem": {"OAI.Beal"}}
        with (TemporaryDirectory() as tmp, patch("builtins.print"),
              patch.object(math_update, "proof_graph", return_value=(graph, graph.keys() - {"OAI.Extra", "OAI.Helper"})),
              patch.object(math_update, "files", side_effect=[before, after, before, after])):
            work = Mock(project=Path(tmp), challenges=4)
            (work.project / "ComparatorChallenges").mkdir()
            for key in ("Beal", "FermatLastTheorem"):
                after[f"OAI/{key}.lean"] = "new"
                path = work.project / "ComparatorChallenges" / (key + ".json")
                path.write_text(json.dumps({"solution_module": "OAI." + key}))
            roots, invalid = math_update.inventory(Mock(), work, jobs, library)
            self.assertEqual(roots.keys(), jobs.keys() | library.keys() | {"Beal", "FermatLastTheorem"})
            self.assertEqual(invalid, {"OAI.Original", "OAI.Helper", "OAI.Beal", "OAI.FermatLastTheorem"})
            after["lakefile.lean"] = "changed"
            with self.assertRaisesRegex(ValueError, "Build inputs changed"):
                math_update.inventory(Mock(), work, jobs, library)

    def test_update_checks_the_receipt_revision_before_granting_coverage(self):
        with TemporaryDirectory() as tmp:
            folder, work = Path(tmp), Mock()
            revision = math_update.Update.revision
            receipt = self.workspace(work, folder, "Changed")
            jobs = {k: dict(config=f"ComparatorChallenges/{k}.json", solution_module=f"OAI.{k}")
                    for k in ("Changed", "Same", "Missing")}
            invalid = {"OAI.Changed"}
            old = {"OAI.Changed", "OAI.Same"}

            def missing():
                return set(math_update.pending(folder, jobs, invalid, old, revision))

            self.assertEqual(missing(), {"Changed", "Missing"})
            with self.assertRaises(ValueError):
                math_builds.compile_root(folder / revision, work, "Changed", jobs["Changed"],
                                         None, 4, revision=revision)
            work.receipt.write_text(json.dumps(dict(receipt, math=revision)))
            (folder / revision).mkdir()
            math_builds.compile_root(folder / revision, work, "Changed", jobs["Changed"],
                                     None, 4, revision=revision)
            self.assertEqual(missing(), {"Missing"})
            self.assertFalse(math_builds.coverage(folder, jobs))
            with self.assertRaises(ValueError):
                math_builds.coverage(folder / revision, jobs)

    def test_update_compiles_into_a_separate_directory_without_exporting(self):
        with (patch.dict(sys.modules, {"collect": Mock(), "math_download": Mock()}),
              patch.object(sys, "path", [str(Path(__file__).parent / "windows"), *sys.path])):
            import math_suite as suite
        jobs = {"X": dict(config="ComparatorChallenges/X.json", solution_module="OAI.X")}
        graph = {"OAI.X": set()}
        with (TemporaryDirectory() as tmp,
              patch.object(suite, "HERE", Path(tmp)),
              patch.object(modules, "parse_graph", return_value=(graph, graph)),
              patch.object(modules, "retire", return_value={}),
              patch.object(math_export, "solution") as export,
              patch("builtins.print")):
            root = Path(tmp)
            work = Mock(revision=math_update.Update.revision, full=False)
            receipt = self.workspace(work, root, "X")
            work.receipt.write_text(json.dumps(dict(receipt, math=work.revision)))
            suite.generated(jobs, None, source_workspace=work, compile_only=jobs, batch_size=32)
            work.build.assert_called_once()
            export.assert_not_called()
            self.assertEqual(math_update.pending(root, jobs, {"OAI.X"}, set(), work.revision), {})
            self.assertFalse(math_builds.coverage(root, jobs))
            self.assertFalse((root / "runs").exists())

    def test_library_builds_have_receipts_without_measurements(self):
        with TemporaryDirectory() as tmp, patch("builtins.print"):
            directory, work = Path(tmp), Mock()
            self.workspace(work, directory, "Extra")
            job = dict(config=None, solution_module="OAI.Extra")
            jobs = {"library-001": job}
            self.assertEqual(math_builds.pending(directory, jobs), jobs)
            math_builds.compile_root(directory, work, "library-001", job, None, 4)
            work.build_module.assert_called_once_with("OAI.Extra", None, batch_size=4)
            self.assertEqual(math_builds.pending(directory, jobs), {})
            self.assertFalse((directory / "runs").exists())

    def test_snapshot_keeps_library_builds_out_of_checker_trials(self):
        with TemporaryDirectory() as tmp:
            root, work = Path(tmp), Mock()
            self.workspace(work, root, "Extra")
            job = dict(config=None, solution_module="OAI.Extra")
            math_builds.compile_root(root, work, "library-001", job, None, 4)
            (root / "images.json").write_text(json.dumps({"B": {"revision": "b" * 40}}))
            (root / "runs").mkdir()
            run = dict(task="A", input="1"*64, size=123, report={"outcome": "accept"})
            (root / "runs/A.json").write_text(json.dumps(run))
            snapshot = math_snapshot.snapshot(root)
            self.assertEqual(snapshot["trials"], [run])
            self.assertEqual(snapshot["source_builds"]["library-001"]["module"], "OAI.Extra")
            (root / "library-builds").rename(root / "source-builds")
            with self.assertRaisesRegex(ValueError, "Misplaced"):
                math_snapshot.snapshot(root)

    def test_all_includes_library_and_sources_of_completed_downloads(self):
        with (patch.dict(sys.modules, {"collect": Mock(), "math_download": Mock()}),
              patch.object(sys, "path", [str(Path(__file__).parent / "windows"), *sys.path])):
            import math_suite as suite

        catalog = Path(__file__).parent / "windows"
        jobs = math_cases.names(catalog / "jobs.csv")
        library = math_cases.library_jobs(catalog / "library-roots.txt")
        self.assertEqual(len(library), 512)
        self.assertEqual(len({j["solution_module"] for j in (jobs | library).values()}), 961)
        published = json.loads((catalog / "published.json").read_bytes())
        with (TemporaryDirectory() as tmp,
              patch.object(suite, "HERE", Path(tmp)),
              patch.object(suite, "names", return_value=jobs),
              patch.object(suite, "read", return_value=published),
              patch.object(suite, "images", return_value={}),
              patch.object(suite, "complete", return_value=True),
              patch.object(math_builds, "pending", side_effect=[jobs | library, {}]),
              patch.object(suite, "generated") as generate,
              patch.object(sys, "argv", ["math_suite.py", "--all", "--full"])):
            suite.main()
        generate.assert_called_once()
        self.assertEqual(generate.call_args.args[0], jobs | library)
        unmeasured = generate.call_args.kwargs["compile_only"]
        self.assertEqual(unmeasured, published.keys() | library.keys())
        self.assertEqual(len({jobs[n]["solution_module"] for n in unmeasured if n in jobs}), 23)

    def test_windows_aintlib_checkout_keeps_the_pin_and_checks_the_filtered_tree(self):
        marker = "100644 blob e69de29bb2d1d6434b8b29ae775ad8c2e48c5391\t2026-07-16T07:39:08Z\0"
        other = "100644 blob " + "1" * 40 + "\tSource.lean\0"
        git = Mock(side_effect=[marker + other, AINTLIB_TREE, None, AINTLIB_TREE, None, None])
        checkout_aintlib(git)
        self.assertEqual(git.call_args_list[1].kwargs["data"], other.encode())
        git.assert_called_with("update-ref", "--no-deref", "HEAD", AINTLIB, "0" * 40)
        for replies in ([other], [marker * 2], [marker.replace("e69de", "12345")],
                        [marker, "unexpected"], [marker, AINTLIB_TREE, None, "unexpected"]):
            git = Mock(side_effect=replies)
            with self.assertRaises(ValueError):
                checkout_aintlib(git)
            self.assertNotIn("update-ref", [c.args[0] for c in git.call_args_list])

    def test_later_roots_reuse_only_successful_batches_in_this_workspace(self):
        with TemporaryDirectory() as tmp, patch.object(modules, "retire"):
            work = Workspace(root=tmp)
            self.workspace(work, Path(tmp), "A", "B", "Shared")
            work.build_process = Mock()
            for root in ("A", "B", "Shared"):
                name = f"OAI.{root}"
                graph = {"OAI.Shared": set()}
                if root != "Shared":
                    graph[name] = {"OAI.Shared"}
                work.build_imports(name, graph, 1, None)
            calls = [call.args[0][-1] for call in work.build_process.call_args_list]
            self.assertEqual(calls, ["+OAI.Shared:olean", "+OAI.A:olean", "+OAI.B:olean",
                                     "+OAI.Shared:olean"])
            self.assertFalse(Workspace(root=tmp).compiled)

            work.compiled.clear()
            with self.assertRaisesRegex(ValueError, "no artifact"):
                work.build_imports("OAI.C", {"OAI.Shared": set(), "OAI.C": {"OAI.Shared"}}, 2, None)
            self.assertFalse(work.compiled)

    def test_bounded_builds_finish_imports_before_dependents(self):
        graph = {"Main": {"A", "B", "C"}, "A": {"Common"}, "B": {"Common"},
                 "C": set(), "Common": set()}
        for size in (1, 2, 3, len(graph) + 1):
            batches = list(build_batches(graph, size))
            order = [m for batch in batches for m in batch]
            self.assertCountEqual(order, graph.keys())
            self.assertTrue(all(1 <= len(batch) <= size for batch in batches))
            for m, imports in graph.items():
                for dep in imports:
                    self.assertLess(order.index(dep), order.index(m))
            self.assertEqual(batches, list(build_batches(dict(reversed(graph.items())), size)))
        with self.assertRaises(ValueError):
            list(build_batches(graph, 0))
        with self.assertRaises(ValueError):
            list(build_batches({"A": {"B"}, "B": {"A"}}, 2))

    def test_batched_chains_do_not_admit_parallel_siblings(self):
        graph = {"base": set(), **{f"child{i}": {"base"} for i in range(7)}}
        graph["join"] = set(graph) - {"base"}
        batches = list(build_batches(graph, 32, 2))
        self.assertCountEqual([m for batch in batches for m in batch], graph.keys())
        for batch in batches:
            self.assertLessEqual(sum(m.startswith("child") for m in batch), 2)
        for width in (0, 33):
            with self.assertRaises(ValueError):
                list(build_batches(graph, 32, width))

    def test_lake_targets_cover_chains_and_all_artifacts_are_required(self):
        graph = {f"OAI.C{i}": {f"OAI.C{i-1}"} if i else set() for i in range(6)}
        self.assertEqual([len(b) for b in build_batches(graph, 4, 1)], [4, 2])
        with TemporaryDirectory() as tmp, patch.object(modules, "retire") as retire:
            work = Workspace(root=tmp, batch_width=1)
            self.workspace(work, Path(tmp), *(f"C{i}" for i in range(6)))
            work.build_process = Mock()
            work.build_imports("OAI.C5", graph, 4, None)
            self.assertEqual([c.args[0][len(work.lake):] for c in work.build_process.call_args_list],
                             [["build", "+OAI.C3:olean"], ["build", "+OAI.C5:olean"]])
            self.assertEqual(set(work.compiled), graph.keys())
            self.assertEqual([len(c.args[1]["start"]) for c in retire.call_args_list], [4, 2])
            work.compiled.clear()
            (work.project / ".lake/build/lib/lean/OAI/C1.olean").unlink()
            with self.assertRaisesRegex(ValueError, "no artifact for OAI.C1"):
                work.build_imports("OAI.C5", graph, 4, None)
            self.assertFalse(work.compiled)

    def test_transitive_lifetimes_and_external_packages(self):
        # One module has two named jobs. A second imports it through a helper.
        jobs = {n: dict(solution_module="OAI." + n[0]) for n in ("A1", "A2", "B", "C")}
        graph = {"OAI.A": {"OAI.Shared"}, "OAI.B": {"OAI.Mid"}, "OAI.Mid": {"OAI.A"},
                 "OAI.C": {"OAI.Shared"}, "OAI.Shared": set()}
        packages = {m: set() for m in graph}
        packages["OAI.Mid"].add("External")
        plan = modules.schedule(jobs, graph, packages)
        self.assertEqual([s["jobs"] for s in plan], [["C"], ["A1", "A2"], ["B"]])
        self.assertEqual(plan[-1]["requires"], ["External"])
        self.assertEqual(modules.schedule(jobs, graph, packages, mathlib_only=True), plan[:2])
        self.assertEqual(plan[0]["retire"], ["OAI.C"])
        self.assertEqual(plan[-1]["retire"], ["OAI.A", "OAI.B", "OAI.Mid", "OAI.Shared"])
        for k in ("start", "retire"):
            self.assertCountEqual([m for step in plan for m in step[k]], graph.keys())
        graph["OAI.A"].add("OAI.Mid")
        with self.assertRaisesRegex(ValueError, "cycle"):
            modules.schedule(jobs, graph, packages)

    def test_minimal_queue_skips_indirect_external_imports(self):
        graph = {"OAI.A": {"OAI.B"}, "OAI.B": set()}
        packages = {"OAI.A": set(), "OAI.B": {"External"}}
        jobs = {"A": dict(solution_module="OAI.A")}
        self.assertEqual(modules.schedule(jobs, graph, packages, mathlib_only=True), [])
        self.assertEqual(modules.schedule(jobs, graph, packages)[0]["requires"], ["External"])

    def test_header_parser_failures_are_fatal_even_on_zero_exit(self):
        w = SimpleNamespace(run=Mock(return_value='{"imports":[{"errors":["missing"]}]}'),
                            project=Path("."), bin=Path("."))
        with self.assertRaisesRegex(ValueError, "missing"):
            modules.parse_graph(w, {"OAI.Example"})
        self.assertEqual(w.run.call_args.kwargs["data"], b"OAI/Example.lean\n")
        self.assertEqual(modules.source("HodgeConjecture.A"),
                         "ComparatorChallenges/HodgeConjectureCMAbelianVarieties/HodgeConjecture/A.lean")
        for unsafe in (".", "OAI../Example", "Mathlib.Init"):
            with self.assertRaises(ValueError):
                modules.local_path(unsafe)

    def test_retirement_only_counts_owned_products(self):
        with TemporaryDirectory() as tmp:
            work = Workspace(root=tmp)
            lib = work.project / ".lake/build/lib/lean/OAI"
            lib.mkdir(parents=True)
            for name in ("A.olean", "A.olean.private.hash", "A.lean", "A.unknown", "B.olean"):
                (lib / name).write_bytes(b"test")
            group = dict(start=["OAI.B"], retire=["OAI.A"])
            self.assertEqual(modules.retire(work, group), {"olean": 4, "olean.private.hash": 4})
            self.assertEqual(len(list(lib.iterdir())), 5)

    def test_finished_batch_keeps_imports_and_other_batches(self):
        with TemporaryDirectory() as tmp:
            work = Workspace(root=tmp)
            ir = work.project / ".lake/build/ir/OAI"
            lib = work.project / ".lake/build/lib/lean/OAI"
            ir.mkdir(parents=True)
            lib.mkdir(parents=True)
            for path in (ir / "A.setup.json", ir / "B.setup.json", ir / "A.c", lib / "A.olean"):
                path.write_bytes(b"test")
            batch = {"start": ("OAI.A",), "retire": ()}
            self.assertEqual(modules.retire(work, batch), {"setup.json": 4})

    def test_low_disk_recovery_only_selects_setup_files_for_pinned_modules(self):
        with TemporaryDirectory() as tmp, patch("math_prepare.subprocess.check_output") as git:
            work = Workspace(root=tmp, full=True)
            work.project.mkdir(parents=True)
            receipt = self.workspace(work, work.project, "A")
            receipt["project"] = str(work.project)
            work.receipt.write_text(json.dumps(receipt))
            ir = work.project / ".lake/build/ir"
            for name in ("OAI/A.setup.json", "OAI/B.setup.json", "OAI/A.c", "HodgeConjecture/X.setup.json"):
                (ir / name).parent.mkdir(parents=True, exist_ok=True)
                (ir / name).write_bytes(b"test")
            work.room = Mock(side_effect=HeadroomError("low disk"))
            pins = f"{math_cases.REVISION}\n{TREE}\n".encode()
            files = b"OAI/A.lean\0OAI/B.txt\0" + modules.source("HodgeConjecture.X").encode() + b"\0"
            git.side_effect = [pins, files, b"other checkout"]
            self.assertEqual(work.recover_setups(), {"setup.json": 8})
            self.assertIn(TREE, git.call_args.args[0])
            work.room.assert_not_called()
            with self.assertRaisesRegex(ValueError, "unexpected checkout"):
                work.recover_setups(apply=True)
            receipt["project"] += "-moved"
            work.receipt.write_text(json.dumps(receipt))
            with self.assertRaisesRegex(ValueError, "unexpected recovery directory"):
                work.recover_setups(apply=True)
            self.assertEqual(len(list(ir.rglob("*.setup.json"))), 3)


class Export(unittest.TestCase):
    rows = (b'{"in":1,"str":{"pre":0,"str":"OAI"}}\r\n'
            b'{"in":2,"str":{"pre":1,"str":"abc"}}\r\n'
            b'{"thm":{"name":2,"value":4}}\r\n'
            b'{"in":3,"str":{"pre":1,"str":"aux"}}\r\n'
            b'{"def":{"name":3,"value":7}}\r\n')
    roots = ["OAI.abc", "OAI.aux"]

    def test_names_alone_and_axioms_do_not_pass(self):
        with TemporaryDirectory() as tmp:
            file = Path(tmp) / "sample"
            file.write_bytes(self.rows)
            math_export.check_roots(file, self.roots)
            for old, new in ((b'"abc"', b'"abcd"'), (b'"thm"', b'"axiom"'),
                             (b'"name":3', b'"name":30'), (b'"value":7', b'"type":7')):
                file.write_bytes(self.rows.replace(old, new))
                with self.subTest(change=new), self.assertRaises(ValueError):
                    math_export.check_roots(file, self.roots)

    def test_export_all_roots_once_then_release_on_error(self):
        with TemporaryDirectory() as tmp:
            w = Workspace(root=tmp)
            (w.root / "tmp").mkdir()
            w.project.mkdir(parents=True)
            job = dict(config="sample.json", targets=" ".join(self.roots), solution_module="OAI.Example")
            config = dict(theorem_names=self.roots[:1], definition_names=self.roots[1:],
                          solution_module=job["solution_module"])
            (w.project / job["config"]).write_text(json.dumps(config))
            receipt = dict(math=math_cases.REVISION, lean=math_cases.LEAN, mathlib=math_cases.MATHLIB,
                           lean4export=math_cases.EXPORTER, full=False, config_sha256="a"*64,
                           exporter_sha256="b"*64)
            w.receipt.write_text(json.dumps(receipt))

            def generate(command, *, log, output):
                self.assertEqual(command[-4:], ["OAI.Example", "--", *self.roots])
                meta = {"lean": {"githash": math_cases.LEAN}, "format": {"version": "3.1.0"}}
                output.write(json.dumps({"meta": meta}).encode() + b"\n" + self.rows)

            w.build_process = generate
            with self.assertRaisesRegex(RuntimeError, "checker failed"):
                with math_export.solution("sample", job, w, None) as (path, digest, provenance):
                    self.assertTrue(path.exists())
                    self.assertEqual(provenance, receipt)
                    self.assertEqual(len(digest), 64)
                    raise RuntimeError("checker failed")
            self.assertEqual(list((w.root / "tmp").iterdir()), [])
