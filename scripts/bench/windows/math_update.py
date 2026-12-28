"""Build the proof sources added or affected after the timed OpenAI release."""
import argparse
from graphlib import TopologicalSorter
import json
from pathlib import Path

import math_builds
from math_cases import build_receipts, compiled_modules, library_jobs, names
from math_library import proof_graph, remaining_roots
from math_modules import source
from math_prepare import ROOT, TOOL, Workspace, check


class Update(Workspace):
    revision = "d8a83e95f2784780115951f4e26343f0de305676"
    tree = "ac71a816c7f07c0023df4f035b7829c98d00d0e6"
    challenges = 458

    def __init__(self, full=False):
        super().__init__(Path(r"D:\kfm-d8a8"), full, ROOT / TOOL, batch_width=4)


def files(work):
    """Compare pinned Git objects independently of checkout line endings."""
    data = work.run(work.project, "git", "ls-tree", "-rz", "--full-tree", work.tree, read=True)
    return {path: info for info, path in (line.split("\t", 1) for line in data.split("\0") if line)}


def affected(graph, changed):
    """A valid old root needs byte-identical inputs throughout its import closure."""
    invalid = set(changed)
    for name in TopologicalSorter(graph).static_order():
        if not graph[name].isdisjoint(invalid):
            invalid.add(name)
    return invalid


def inventory(previous, work, jobs, library):
    previous.verify_checkout()
    current = updated_jobs(work, jobs)
    graph, solutions = proof_graph(work, current)
    before, after = files(previous), files(work)
    # New configs add roots. Changed statements belong to Comparator. Reject
    # a toolchain, dependency or patch change before considering any reuse.
    def inputs(tree):
        return {p: v for p, v in tree.items()
                if not p.startswith(("docs/", "OAI/", "ComparatorChallenges/")) and p != "formalization.yaml"}

    check(inputs(before) == inputs(after) and before.keys() <= after.keys(), "Build inputs changed")
    check(all(before[j["config"]] == after[j["config"]] for j in jobs.values()), "Changed configuration")
    check(remaining_roots(graph, solutions) == sorted(j["solution_module"] for j in library.values()),
          "Additional library roots changed")
    changed = {m for m in graph if before.get(path := source(m)) != after[path]}
    invalid = affected(graph, changed)
    roots = current | library
    rebuild = {k for k, j in roots.items() if j["solution_module"] in invalid}
    print(len(graph), "proof sources,", len(solutions), "solutions,", len(library), "library roots,",
          len(changed), "changed inputs,", len(invalid), "affected modules,", sorted(rebuild), flush=True)
    return roots, invalid


def updated_jobs(work, jobs):
    current = jobs.copy()
    for name in ("Beal", "FermatLastTheorem"):
        path = f"ComparatorChallenges/{name}.json"
        cfg = json.loads((work.project / path).read_bytes())
        current[name] = dict(config=path, solution_module=cfg["solution_module"])
    check(len(current) == work.challenges, "Incomplete update")
    return current


def pending(directory, jobs, invalid, old, revision):
    direct = compiled_modules(jobs, [], build_receipts(directory / revision), revision=revision)
    built = (old - invalid) | direct
    return {k: j for k, j in jobs.items() if j["solution_module"] not in built}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("plan", "prepare", "changes", "complete", "audit"))
    parser.add_argument("--single", action="store_true", help="retry one local module at a time")
    args = parser.parse_args()
    from math_suite import HERE, generated

    full = args.action == "complete"
    work = Update(full=full)
    if args.single:
        work.batch_width = 1
    if args.action in ("plan", "prepare", "complete"):
        (work.root / "tmp").mkdir(parents=True, exist_ok=True)
        if args.action == "plan":
            work.checkout()
        else:
            work.prepare()
        if args.action == "prepare":
            return
    catalog = Path(__file__).parent
    jobs, library = names(catalog / "jobs.csv"), library_jobs()
    roots, invalid = inventory(Workspace(), work, jobs, library)
    if args.action == "plan":
        return
    old = math_builds.coverage(HERE, jobs | library)
    def outstanding():
        missing = pending(HERE, roots, invalid, old, work.revision)
        if args.action == "changes":
            return {k: j for k, j in missing.items() if j["solution_module"] in invalid}
        return missing

    missing = outstanding()
    if missing and args.action != "audit":
        generated(missing, None, source_workspace=work, compile_only=missing,
                  batch_size=1 if args.single else 32)
        missing = outstanding()
    check(not missing, f"Missing {len(missing)} source builds: {sorted(missing)[:12]}")
    verified = {j["solution_module"] for j in roots.values()}
    if args.action == "changes":
        verified &= invalid
    print("Verified", len(verified), "roots", work.revision)


if __name__ == "__main__":
    main()
