"""Pinned Windows prerequisites for one OAI solution at a time.

python math_prepare.py checkout
python math_prepare.py prepare
python math_prepare.py build --config QuasiRiemannHypothesis.json

Use --full with prepare and build for imports outside Mathlib. Run any
network-dependent preparation before timing. Nothing here invokes Kefir,
Comparator, a challenge, a default library build or a proof export.
"""
import argparse
from collections import deque
import ctypes as ct
from graphlib import TopologicalSorter
import hashlib
from itertools import batched
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory
import zipfile

from math_cases import EXPORTER as EXPORT, LEAN, MATHLIB, REVISION as MATH

ROOT = Path(r"D:\kfm-0a7d")
TREE = "3c4f656aec8dc5163e2d477d5c5267c50b92ab56"
TOOL = "lean-4.34.1-windows"
ARCHIVE = "457698d4e2132243e899ff32178d7ae63c16431d09ed9ad524d859c3581992af"
FILES = {
    "lakefile.lean": "ee45fe3b2f1ecf8fbdb0513b00fc6ed9195a612db9327cd76fc9b792de63190f",
    "lean-toolchain": "d5edba4e4b8faad9c1baeadb265716d20d03be4d1a2647dc5e35b0c0325bea7b",
    "lake-manifest.json": "b0848e3682e0e50761a717d4ea92a40321db8d695a22d3790b3e8b8b13814168",
}
MINIMAL = "kefir_min.lean"
AINTLIB = "160e446617a2168c34c95bbe7a76c4105b392434"
AINTLIB_TREE = "509b36fa4e4b0be1b9a46f6cfd8b4409ce42568c"


class HeadroomError(OSError):
    """The resource guard stopped a step and no compiler is still running."""


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def pins(directory):
    rows = json.loads((directory / "lake-manifest.json").read_bytes())["packages"]
    deps = {r["name"].strip("«»"): r for r in rows}
    check(len(rows) == len(deps), "duplicate package name")
    return deps


def minimal_config(project):
    # Retain the package options and all library declarations, including the
    # custom source root for the Hodge helpers. No other Git package is
    # required, so the hooks that patch those packages must also stay out.
    original = (project / "lakefile.lean").read_text(encoding="utf8")
    start = original.index("require «fixed-point-theorems»")
    end = original.index("private def preResolutionPatchNames")
    direct = original.index("require mathlib from git")
    return (original[:start] + original[direct:end]).encode("utf8")


class Workspace:
    revision = MATH
    tree = TREE
    challenges = 456

    def __init__(self, root=ROOT, full=False, toolchain=None, *, batch_width=None):
        self.root = Path(root).resolve()
        self.full = full
        # Only successful batches in this workspace can supply imports.
        self.compiled = set()
        self.batch_width = batch_width
        self.project = self.root / "m" / "lean"
        self.packages = self.project / ".lake/packages"
        self.x = self.root / "x"
        self.exporter = self.x / ".lake/build/bin/lean4export.exe"
        self.tools = Path(toolchain).resolve() if toolchain else self.root / TOOL
        self.bin = self.tools / "bin"
        self.lake = [str(self.bin / "lake.exe"), "--quiet", "--no-ansi"]
        if not self.full:
            self.lake += ["--file=" + MINIMAL]
        self.receipt = self.root / ("full.json" if self.full else "minimal.json")
        env = self.env = os.environ.copy()
        for key in ("LEAN_PATH", "LEAN_SRC_PATH", "ELAN_TOOLCHAIN", "LAKE_PACKAGES_DIR",
                    "MATHLIB_CACHE_GET_URL", "MATHLIB_CACHE_FROM", "MATHLIB_CACHE_REPO_SCOPE"):
            env.pop(key, None)
        env.update(PATH=str(self.bin) + os.pathsep + env["PATH"],
                   LEAN_SYSROOT=str(self.tools), MATHLIB_NO_CACHE_ON_UPDATE="1",
                   MATHLIB_CACHE_DIR=str(self.root / "cache"),
                   TMP=str(self.root / "tmp"), TEMP=str(self.root / "tmp"),
                   LEAN_ABORT_ON_PANIC="1", GIT_TERMINAL_PROMPT="0")
        i = int(env.get("GIT_CONFIG_COUNT", "0"))
        for key, value in (("core.autocrlf", "false"), ("core.longpaths", "true")):
            env[f"GIT_CONFIG_KEY_{i}"] = key
            env[f"GIT_CONFIG_VALUE_{i}"] = value
            i += 1
        env["GIT_CONFIG_COUNT"] = str(i)

    def room(self):
        free = shutil.disk_usage(self.root).free
        if free < 32 << 30:
            raise HeadroomError(f"Only {free / 2**30:.2f} GiB available on D: before next step")

    def recover_setups(self, *, apply=False):
        """After the compiler exits, release its disposable setup files under the host lease."""
        from math_cases import verify_export
        from math_library import module_name
        from math_modules import retire

        receipt = json.loads(self.receipt.read_bytes())
        verify_export(receipt, revision=self.revision)
        check(receipt["full"] == self.full and receipt["project"] == str(self.project)
              and self.project.resolve() == self.project,
              "unexpected recovery directory")

        # A stopped batch can leave too little disk for even run()'s entry
        # check. Read only Git metadata. The pinned tree, not the contents of
        # the build directory, determines which setup files we own.
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.project.parent, env=self.env)

        check(git("rev-parse", "HEAD", "HEAD:lean").decode().splitlines() == [self.revision, self.tree],
              "unexpected checkout for recovery")
        paths = git("ls-tree", "-rz", "--name-only", self.tree, "--", "OAI", "ComparatorChallenges")
        modules = (module_name(p) for p in paths.decode().split("\0") if p.endswith(".lean"))
        return retire(self, dict(start=modules, retire=()), apply=apply)

    def run(self, cwd, *args, read=False, optional=False, data=None):
        self.room()
        if not read and not optional:
            print(f"[{cwd}] {subprocess.list2cmdline(args)}", flush=True)
        result = subprocess.run(args, cwd=cwd, env=self.env, input=data,
                                stdout=subprocess.PIPE if read else None,
                                stderr=subprocess.DEVNULL if optional else None, check=not optional)
        if optional:
            return result.returncode == 0
        if read:
            return result.stdout.decode("utf8").strip()

    def repo(self, path, url, rev, sparse=False):
        # A partial, shallow fetch plus sparse checkout materializes lean/
        # only. Other repositories also fetch a single pinned revision.
        check(re.fullmatch(r"https://github\.com/[A-Za-z0-9._-]+/[A-Za-z0-9._-]+", url), url)
        check(re.fullmatch("[0-9a-f]{40}", rev), rev)
        path.mkdir(exist_ok=True, parents=True)

        def git(*args, **options):
            return self.run(path, "git", *args, **options)

        if not (path / ".git").exists():
            check(not any(path.iterdir()), f"nonempty checkout destination {path}")
            git("init", "--quiet")
            git("config", "--local", "core.autocrlf", "false")
            git("config", "--local", "core.longpaths", "true")
            git("remote", "add", "origin", url)
        check(git("remote", "get-url", "origin", read=True) == url, f"unexpected remote at {path}")
        if not git("rev-parse", "--verify", "--quiet", "HEAD", optional=True, read=True):
            extra = []
            if sparse:
                git("config", "remote.origin.promisor", "true")
                git("config", "remote.origin.partialclonefilter", "blob:none")
                git("sparse-checkout", "set", "--no-cone", "--stdin", data=b"/lean/\n")
                extra.append("--filter=blob:none")
            git("fetch", "--depth=1", "--no-tags", *extra, "origin", rev)
            if rev == AINTLIB:
                checkout_aintlib(git)
            else:
                git("checkout", "--quiet", "--detach", rev)
        check(git("rev-parse", "HEAD", read=True) == rev, f"unexpected revision at {path}")

    def checkout(self):
        self.repo(self.project.parent, "https://github.com/openai/math.git", self.revision, sparse=True)
        self.verify_checkout()
        print("Verified lean/ at", self.revision, flush=True)

    def verify_checkout(self):
        self.verify_sources()
        # A Windows checkout may translate LF text files into CRLF. Ask
        # Git to compare their cleaned contents against the pinned tree.
        self.run(self.project.parent, "git", "-c", "core.autocrlf=true",
                 "diff", "--quiet", "HEAD", "--", "lean")

    def verify_sources(self):
        check(self.run(self.project, "git", "rev-parse", "HEAD", read=True) == self.revision, self.revision)
        check(self.run(self.project, "git", "rev-parse", "HEAD:lean", read=True) == self.tree, self.tree)
        for name, expected in FILES.items():
            data = (self.project / name).read_bytes().replace(b"\r\n", b"\n")
            check(hashlib.sha256(data).hexdigest() == expected, f"wrong {name}")
        check(len(list((self.project / "ComparatorChallenges").rglob("*.json"))) == self.challenges,
              "incomplete challenge checkout")

    def install(self):
        if not self.tools.exists():
            check(self.tools == self.root / TOOL, f"missing custom toolchain {self.tools}")
            url = f"https://github.com/leanprover/lean4/releases/download/v4.34.1/{TOOL}.zip"
            archive = self.root / (TOOL + ".zip")
            if not archive.exists():
                tmp = archive.with_suffix(".part")
                self.run(self.root, "curl.exe", "--disable", "--proto", "=https",
                         "--location", "--fail", "--retry", "3", "--silent", "--show-error",
                         "--output", str(tmp), url)
                check(sha(tmp) == ARCHIVE, "Lean archive digest mismatch")
                tmp.replace(archive)
            check(sha(archive) == ARCHIVE, "Lean archive digest mismatch")
            stage = self.root / "tmp" / "lean-dist"
            with zipfile.ZipFile(archive) as zipfile_in:
                zipfile_in.extractall(stage)
            (stage / TOOL).rename(self.tools)
        for name in ("lean.exe", "lake.exe", "leantar.exe"):
            check((self.bin / name).is_file(), "missing " + name)
        check(self.run(self.root, str(self.bin / "lean.exe"), "--githash", read=True) == LEAN, LEAN)
        # Invoke the actual 4.34.1 binaries throughout. No elan shims and no
        # modification to the exporter's upstream 4.34.0 toolchain marker.
        self.repo(self.x, "https://github.com/leanprover/lean4export.git", EXPORT)
        self.run(self.x, "git", "diff", "--quiet", "HEAD")
        self.build_process([str(self.bin / "lake.exe"), "build", "lean4export"], cwd=self.x)
        check(self.exporter.is_file(), str(self.exporter))

    def deps(self):
        deps = pins(self.project)
        check(len(deps) == 59 and deps["mathlib"]["rev"] == MATHLIB, "unexpected dependency set")
        ml = self.packages / "mathlib"
        self.repo(ml, deps["mathlib"]["url"], MATHLIB)
        check((ml / "lean-toolchain").read_bytes().strip() ==
              (self.project / "lean-toolchain").read_bytes().strip(), "Mathlib toolchain mismatch")
        shared = pins(ml)
        check(len(shared) == 8, "unexpected Mathlib manifest")
        for key, spec in shared.items():
            check(all(spec[n] == deps[key][n] for n in ("url", "rev", "subDir")), key)
        for key in (deps if self.full else shared):
            if key == "mathlib":
                continue
            check(re.fullmatch("[A-Za-z0-9_-]+", key), key)
            spec = deps[key]
            self.repo(self.packages / key, spec["url"], spec["rev"])
        for key in ["mathlib", *shared]:
            self.run(self.packages / key, "git", "diff", "--quiet", "HEAD")
        if not self.full:
            path = self.project / MINIMAL
            content = minimal_config(self.project)
            if not path.exists():
                path.write_bytes(content)
            check(path.read_bytes() == content, "minimal project definition changed")
            return
        # The full upstream configuration runs 11 patches on load and 16
        # more on update. Apply those pinned files explicitly to the pinned
        # roots so that no unpinned branch is resolved by a lake update.
        patches = sorted((self.project / "patches").glob("*-lean4341.patch"))
        check(len(patches) == 27, "missing compatibility patches")
        for patch in patches:
            key = patch.name.removesuffix("-lean4341.patch")
            check(key in deps, key)
            cwd = self.packages / key  # also the repo root for lemmata/lean
            # Lake checks the on-disk file again while loading the project.
            data = subprocess.check_output(["git", "cat-file", "blob", f"{self.revision}:lean/patches/{patch.name}"],
                                           cwd=self.project, env=self.env)
            restore_patch_bytes(patch, data)
            path = str(patch.resolve())
            reverse = ("git", "apply", "--reverse", "--check", path)
            if not self.run(cwd, *reverse, optional=True):
                self.run(cwd, "git", "apply", "--check", path)
                self.run(cwd, "git", "apply", path)
            self.run(cwd, *reverse)

    def prepare(self):
        self.checkout()
        self.install()
        self.deps()
        # Mathlib's checker compares the pins to its own package manifest.
        self.build_process([*self.lake, "--reconfigure", "exe", "cache", "get"])
        ml = self.packages / "mathlib"
        check((ml / ".lake/build/lib/lean/Mathlib.olean").is_file(), "Mathlib cache incomplete")
        self.run(ml, "git", "diff", "--quiet", "HEAD")
        self.verify_sources()
        record = dict(math=self.revision, mathlib=MATHLIB, lean=LEAN, lean4export=EXPORT,
                      full=self.full, project=str(self.project), lake=self.lake,
                      config_sha256=sha(self.project / ("lakefile.lean" if self.full else MINIMAL)),
                      exporter=str(self.exporter), exporter_sha256=sha(self.exporter))
        self.receipt.write_text(json.dumps(record, indent=2) + "\n", encoding="utf8")
        print("Ready:", self.receipt, flush=True)

    def build_process(self, command, log=None, output=None, *, cwd=None):
        # Lake may create several compiler processes. Terminate only this
        # invocation's process tree if host or disk headroom is exhausted.
        self.room()
        with subprocess.Popen(command, cwd=cwd or self.project, env=self.env,
                              stdout=output or log, stderr=log) as child:
            while True:
                try:
                    if child.wait(timeout=2):
                        raise subprocess.CalledProcessError(child.returncode, command)
                    return
                except subprocess.TimeoutExpired:
                    mem = (ct.c_ulonglong * 8)()
                    mem[0] = ct.sizeof(mem)
                    ok = ct.windll.kernel32.GlobalMemoryStatusEx(ct.byref(mem))
                    if (ok and min(mem[2], mem[4]) >= 8 << 30 and
                            shutil.disk_usage(self.root).free >= 16 << 30):
                        continue
                    if child.poll() is None:
                        stop = subprocess.run(["taskkill.exe", "/T", "/F", "/PID", str(child.pid)])
                        if stop.returncode:
                            # A failed stop is not a completed Lake invocation.
                            raise OSError("Could not stop the compiler process tree")
                    raise HeadroomError("Insufficient host or disk headroom")

    def build(self, configs, log=None, *, batch_size=None):
        check(configs, "specify --config, no default build")
        sources = self.project / "ComparatorChallenges"
        modules = {}
        for config in configs:
            check(re.fullmatch(r"(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_-]+\.json", config), config)
            row = json.loads((sources / config).read_bytes())
            modules[row["solution_module"]] = None
        for mod in modules:
            self.build_module(mod, log, batch_size=batch_size)

    def build_module(self, mod, log=None, *, batch_size=None):
        from math_modules import parse_graph, source

        check(re.fullmatch(r"(?:OAI|ComparatorChallenges)(?:\.[A-Za-z0-9_]+)+", mod), mod)
        check((self.project / source(mod)).is_file(), mod)
        self.verify_sources()
        receipt = json.loads(self.receipt.read_bytes())
        check(receipt["lake"] == self.lake and receipt["exporter_sha256"] == sha(self.exporter),
              "prepare this mode and toolchain first")
        check(receipt["config_sha256"] == sha(self.project / ("lakefile.lean" if self.full else MINIMAL)),
              "project definition changed")
        check(self.run(self.packages / "mathlib", "git", "rev-parse", "HEAD", read=True) == MATHLIB,
              "Mathlib pin changed")
        if batch_size is None:
            self.build_process([*self.lake, "build", f"+{mod}:olean"], log)
        else:
            graph, _ = parse_graph(self, [mod])
            self.build_imports(mod, graph, batch_size, log)
        artifact = self.project / ".lake/build/lib/lean" / (mod.replace(".", "/") + ".olean")
        check(artifact.is_file(), f"no artifact for {mod}")
        print("Built", mod, flush=True)

    def build_imports(self, root, graph, batch_size, log):
        from math_modules import local_path, retire

        # Lake still validates the entire transitive closure of each target.
        # Always request this root, even when an earlier root imported it.
        pending = {m: deps - self.compiled for m, deps in graph.items()
                   if m == root or m not in self.compiled}
        for batch in build_batches(pending, batch_size, self.batch_width):
            # Lake waits for each imported module's artifacts. Request the
            # outermost targets and verify every intermediate output below.
            imports = {p for m in batch for p in pending[m]} if self.batch_width else set()
            targets = [f"+{m}:olean" for m in batch if m not in imports]
            self.build_process([*self.lake, "build", *targets], log)
            for module in batch:
                path = self.project / ".lake/build/lib/lean" / local_path(module).with_suffix(".olean")
                check(path.is_file() and path.stat().st_size, f"no artifact for {module}")
            self.compiled.update(batch)
            retire(self, {"start": batch, "retire": ()}, apply=True)


def restore_patch_bytes(patch, blob):
    """Undo only Git's LF-to-CRLF checkout of an authenticated patch."""
    current = patch.read_bytes()
    if current == blob:
        return
    check(not patch.is_symlink() and current == blob.replace(b"\n", b"\r\n"),
          f"unexpected local changes in {patch}")
    with TemporaryDirectory(dir=patch.parent) as tmp:
        source = Path(tmp) / patch.name
        source.write_bytes(blob)
        source.replace(patch)


def checkout_aintlib(git):
    # Git for Windows rejects colons even when the path is excluded by
    # sparse checkout. Omit exactly the pinned empty marker at the root.
    # The index records that deletion against the original detached commit.
    marker = "2026-07-16T07:39:08Z"
    entry = "100644 blob e69de29bb2d1d6434b8b29ae775ad8c2e48c5391\t" + marker
    entries = git("ls-tree", "-z", AINTLIB, read=True).split("\0")
    check(entries.count(entry) == 1 and entries[-1] == "", "unexpected AINTLIB tree")
    entries.remove(entry)
    tree = git("mktree", "-z", read=True, data="\0".join(entries).encode())
    check(tree == AINTLIB_TREE, "unexpected Windows AINTLIB tree")
    git("read-tree", "-m", "-u", tree)
    check(git("write-tree", read=True) == tree, "incomplete AINTLIB index")
    git("diff", "--quiet")
    git("update-ref", "--no-deref", "HEAD", AINTLIB, "0" * 40)


def build_batches(graph, batch_size, width=None):
    """Keep each Lake invocation within a bounded set of new local imports."""
    check(batch_size > 0, "batch size must be positive")
    deps = {m: sorted(graph[m]) for m in sorted(graph)}
    order = TopologicalSorter(deps)
    if width is None:
        yield from batched(order.static_order(), batch_size)
        return
    check(0 < width <= batch_size, "invalid batch width")
    order.prepare()
    ready = deque(order.get_ready())
    while ready:
        wave = [ready.popleft() for _ in range(min(width, len(ready)))]
        batch = []
        while wave:
            batch.extend(wave)
            order.done(*wave)
            # Each new module must extend a different chain by a direct
            # import. Siblings of a single predecessor can run concurrently,
            # so only one can claim that predecessor's place in this batch.
            tips = set(wave)
            following = []
            for mod in order.get_ready():
                parent = next((p for p in deps[mod] if p in tips), None)
                if parent is None:
                    ready.append(mod)
                else:
                    tips.remove(parent)
                    following.append(mod)
            # End the batch if other ready work could fill a wider wave.
            if len(batch) + len(following) > batch_size or (ready and len(following) < width):
                ready.extend(following)
                break
            wave = following
        yield tuple(batch)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["checkout", "prepare", "build", "recover-setups"])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--toolchain", type=Path)
    parser.add_argument("--full", action="store_true")
    parser.add_argument("--config", action="append")
    parser.add_argument("--batch-size", type=int, help="limit new local modules per Lake build")
    args = parser.parse_args()
    if args.batch_size is not None and (args.action != "build" or args.batch_size < 1):
        parser.error("--batch-size requires build and a positive integer")
    run = Workspace(args.root, args.full, args.toolchain)
    check(os.name == "nt" and run.root.drive.upper() == "D:", "use a dedicated D: directory on Windows")
    if args.action == "recover-setups":
        print("Released setup bytes", sum(run.recover_setups(apply=True).values()))
        run.room()
        return
    (run.root / "tmp").mkdir(parents=True, exist_ok=True)
    if args.action == "checkout":
        run.checkout()
    elif args.action == "prepare":
        run.prepare()
    else:
        run.build(args.config, batch_size=args.batch_size)


if __name__ == "__main__":
    main()
