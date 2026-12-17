"""Find proof sources outside the OpenAI Comparator solution builds."""
import hashlib
import json
from pathlib import Path

from math_cases import names
from math_modules import HODGE, parse_graph, source

ROOTS = "0d827dc3de25e860dc27f33cdf425f242a1fae570114e956faadee5bb607b917"


def load(path=Path(__file__).with_name("library-roots.txt")):
    data = path.read_bytes().replace(b"\r\n", b"\n")
    if hashlib.sha256(data).hexdigest() != ROOTS:
        raise ValueError("Unexpected OpenAI library root list")
    # Keep short, stable log and receipt names on Windows. No Comparator
    # config or export exists for these modules.
    return {f"library-{i:03}": dict(config=None, solution_module=module)
            for i, module in enumerate(data.decode().splitlines(), 1)}


def module_name(filename):
    path = Path(filename)
    if path.is_relative_to(HODGE / "HodgeConjecture"):
        path = path.relative_to(HODGE)
    name = ".".join(path.with_suffix("").parts)
    if source(name) != filename:
        raise ValueError(f"Ambiguous Lean source {filename}")
    return name


def remaining_roots(graph, solutions):
    # Every module with no importer needs its own build unless already a
    # solution. Verify the union by traversal so a disconnected cycle fails.
    roots = graph.keys() - solutions
    for imports in graph.values():
        roots.difference_update(imports)
    todo = list(roots | solutions)
    seen = set()
    while todo:
        module = todo.pop()
        if module not in seen:
            seen.add(module)
            todo.extend(graph[module])
    if seen != graph.keys():
        raise ValueError("Library build roots leave unreachable sources")
    return sorted(roots)


def discover(work, jobs):
    work.verify_checkout()
    paths = work.run(work.project, "git", "ls-tree", "-r", "-z", "--name-only", "HEAD",
                     "--", "OAI", "ComparatorChallenges", read=True)
    modules = {module_name(p) for p in paths.split("\0") if p.endswith(".lean")}
    statements = {json.loads((work.project / j["config"]).read_bytes())["challenge_module"]
                  for j in jobs.values()}
    solutions = {j["solution_module"] for j in jobs.values()}
    if not statements <= modules or not solutions <= modules - statements:
        raise ValueError("Missing challenge or solution sources")
    graph, _ = parse_graph(work, modules - statements)
    if graph.keys() != modules - statements:
        raise ValueError("Build includes sources outside the tracked proof library")
    roots = remaining_roots(graph, solutions)
    print(f"{len(graph)} sources covered by {len(solutions)} solutions and {len(roots)} library roots")
    return roots


if __name__ == "__main__":
    from math_prepare import Workspace

    here = Path(__file__).resolve().parent
    actual = discover(Workspace(), names(here / "jobs.csv"))
    expected = load()
    if actual != [job["solution_module"] for job in expected.values()]:
        raise SystemExit("Library roots differ from the pinned source tree")
