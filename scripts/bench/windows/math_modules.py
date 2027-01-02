"""Plan the order of the local Lean builds and reclaim their final artifacts.

Only Lean's header parser runs here. A finished compiler batch may release its
setup JSON. Reclaim compiled artifacts only after all builds, exports and
attempts for a group have ended, with retire(w, group, apply=True).
Reuse the same plan in order on resume. Never point at a user checkout.
"""
from collections import Counter, defaultdict
import json
import os
from pathlib import Path
import re
import stat

LOCAL = {"OAI", "ComparatorChallenges", "HodgeConjecture"}
BASE = {"Init", "Lean", "Std", "Lake", "Mathlib", "Aesop", "Batteries", "Qq",
        "ProofWidgets", "Cli", "ImportGraph", "LeanSearchClient", "Plausible"}
HODGE = Path("ComparatorChallenges/HodgeConjectureCMAbelianVarieties")
# Lake generates these imports under .lake/build. Leave their construction
# to the full project build and keep them out of the checkout inventory.
GENERATED = {"OAI.Geometry.PlaneColoring." + name for name in (
    "Band.CertificateData", "Parity.Verified.Jobs", "Pipes.CertRaw.Jobs",
    "Sixfold.Cut.Jobs", "Sixfold.TileVerified.Jobs",
)}


def local_path(name):
    if name.split(".", 1)[0] not in LOCAL or not re.fullmatch(r"[\w'-]+(?:\.[\w'-]+)*", name):
        raise ValueError(f"unexpected local module {name!r}")
    return Path(*name.split("."))


def source(name):
    path = local_path(name).with_suffix(".lean")
    return (HODGE / path if path.parts[0] == "HodgeConjecture" else path).as_posix()


def parse_graph(w, roots, progress=None):
    # Lean 4.34.1 Shell.lean:489. Nonempty 'errors' do not set an error exit.
    graph, extra = {}, {}
    next_names = set(roots)
    while next_names:
        names = sorted(next_names)
        next_names.clear()
        for i in range(0, len(names), 1024):
            part = names[i:i+1024]
            lines = "".join(source(name) + "\n" for name in part).encode()
            text = w.run(w.project, str(w.bin / "lean.exe"), "--deps-json", "--stdin",
                         read=True, data=lines)
            for name, row in zip(part, json.loads(text)["imports"], strict=True):
                if row["errors"]:
                    raise ValueError((name, row["errors"]))
                deps = graph[name] = set()
                extra[name] = set()
                for imp in row["result"]["imports"]:
                    mod = re.sub(r"«([\w'-]+)»", r"\1", imp["module"])
                    prefix = mod.split(".", 1)[0]
                    if mod in GENERATED:
                        extra[name].add(mod)
                    elif prefix in LOCAL:
                        deps.add(mod)
                        next_names.add(mod)
                    elif prefix not in BASE:
                        extra[name].add(prefix)
            if progress and len(graph) // 10_000 != (len(graph) - len(part)) // 10_000:
                progress(len(graph))
        next_names.difference_update(graph)
    return graph, extra


def schedule(jobs, graph, extra, *, mathlib_only=False):
    grouped = defaultdict(list)
    for name, row in jobs.items():
        grouped[row["solution_module"]].append(name)
    roots = sorted(grouped)
    # Propagate root-owner bitsets from importers to imports in topological order.
    owners = {m: 0 for m in graph}
    for i, root in enumerate(roots):
        owners[root] = 1 << i
    indegree = Counter(d for deps in graph.values() for d in deps)
    ready = [m for m in graph if not indegree[m]]
    blocks, outside = defaultdict(list), defaultdict(set)
    while ready:
        m = ready.pop()
        mask = owners[m]
        if not mask:
            raise ValueError(f"unreachable source {m}")
        blocks[mask].append(m)
        outside[mask].update(extra[m])
        for dep in graph[m]:
            owners[dep] |= mask
            indegree[dep] -= 1
            if not indegree[dep]:
                ready.append(dep)
    if any(indegree.values()):
        raise ValueError("source import cycle")
    members = {r: [mask for mask in blocks if mask & (1 << i)] for i, r in enumerate(roots)}
    requires = {r: sorted(set().union(*(outside[k] for k in members[r]))) for r in roots}
    done, active, plan = 0, 0, []
    todo = {r: 1 << i for i, r in enumerate(roots)}
    while todo:
        # Finish minimal packages first. Additional live module count is a
        # scheduling heuristic only. Actual bytes require a disk watchdog.
        def score(r):
            opened = sum(len(blocks[k]) for k in members[r] if not k & done)
            closed = sum(len(blocks[k]) for k in members[r] if k & ~done == todo[r])
            return bool(requires[r]), opened - closed, opened, r
        r = min(todo, key=score)
        start = sorted(m for k in members[r] if not k & done for m in blocks[k])
        done |= todo.pop(r)
        end = sorted(m for k in members[r] if not k & ~done for m in blocks[k])
        active += len(start)
        plan.append(dict(module=r, jobs=sorted(grouped[r]), requires=requires[r],
                         peak_modules=active, start=start, retire=end))
        active -= len(end)
    if active:
        raise ValueError("unclosed ownership")
    # The full schedule puts all Mathlib-only roots first. Stop at this
    # prefix so a subsequent full pass can still reuse shared dependencies.
    if mathlib_only:
        return [step for step in plan if not step["requires"]]
    return plan


FAMILIES = {
    "lib/lean": {"olean", "olean.server", "olean.private", "ilean", "ir.sig", "ir", "trace"},
    "ir": {"setup.json", "c", "bc", "ltar"},
}


def retire(w, step, *, apply=False):
    """Group as a lifetime boundary. Return logical bytes by suffix; compare disk free separately."""
    if apply and (os.name != "nt" or w.project.drive.upper() != "D:"):
        raise ValueError("only dedicated D: workspace")
    if apply:
        w.compiled.difference_update(step["retire"])
    by_dir = defaultdict(dict)
    for m in step["start"]:
        p = local_path(m)
        by_dir["ir", p.parent][p.name] = {"setup.json"}
    for m in step["retire"]:
        p = local_path(m)
        for folder, suffixes in FAMILIES.items():
            by_dir[folder, p.parent][p.name] = suffixes
    sizes = Counter()
    for (sub, parent), filenames in by_dir.items():
        folder = w.project / ".lake/build" / sub / parent
        if not folder.is_dir():
            continue
        if folder.resolve(strict=True) != w.project.resolve(strict=True) / ".lake/build" / sub / parent:
            raise ValueError(f"redirected artifact directory {folder}")
        with os.scandir(folder) as entries:
            for e in entries:
                stem, _, suffix = e.name.partition(".")
                if suffix.removesuffix(".hash") not in filenames.get(stem, ()):
                    continue
                st = e.stat(follow_symlinks=False)
                if not stat.S_ISREG(st.st_mode) or getattr(st, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
                    raise ValueError(f"unexpected artifact {e.path}")
                sizes[suffix] += st.st_size
                if apply:
                    os.unlink(e.path)
    return dict(sizes)
