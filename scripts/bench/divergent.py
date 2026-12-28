"""Generate shared DAGs that differ in unused bound variables across two paths."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, depth, variant="ok", *, mode="link"):
    """Keep a common outer variable, choose the nearest binder or corrupt an argument."""
    if depth < 1 or variant not in ("ok", "nearest", "ill") or mode not in ("index", "type", "link"):
        raise ValueError("expected positive depth, a known variant and a known mode")
    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = terms["Export"](output)
    app, pi, lam = terms["app"], terms["pi"], terms["lam"]
    ty = export.write_expression("sort", export.level("succ", 0))
    prop = export.write_expression("sort", 0)
    export.declare("axiom", "A", ty)
    export.declare("axiom", "a", "A")
    export.declare("axiom", "b", "A")
    export.declare("axiom", "J", pi("x", "A", pi("y", "A", "A")))
    export.declare("axiom", "P", pi("x", "A", prop))

    # On the left, the same lambda sees two different arguments. Its body
    # refers past all of them to x unless the newest binder is requested.
    # On the right x remains at index zero. Both sides share their children.
    left = export.write_expression("bvar", 0 if variant == "nearest" else depth)
    right = export.write_expression("bvar", 0)
    for _ in range(depth):
        shared = export.lower(lam("r", "A", left))
        first = app(shared, "A" if variant == "ill" else "a")
        left = export.lower(app("J", first, app(shared, "b")))
        right = export.lower(app("J", right, right))

    # Exercise the same equality as a result index, inside a declared type,
    # or while checking the next argument of a dependent application.
    if mode == "index":
        export.declare("axiom", "make", pi("z", "A", app("P", "z")))
        proof = app("make", left)
    elif mode == "type":
        export.declare("axiom", "seed", pi("x", "A", app("P", left)))
        proof = app("seed", "x")
    else:
        export.declare("axiom", "seed", pi("x", "A", app("P", right)))
        export.declare("axiom", "use", pi("z", "A", pi("w", app("P", "z"), app("P", "z"))))
        proof = app("use", left, app("seed", "x"))
    export.declare("thm", "lemma", pi("x", "A", app("P", right)), lam("x", "A", proof))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("depth", type=int)
    cli.add_argument("destination", type=Path)
    cli.add_argument("--variant", choices=("ok", "nearest", "ill"), default="ok")
    cli.add_argument("--mode", choices=("index", "type", "link"), default="link")
    args = cli.parse_args()
    with args.destination.open("x", encoding="ascii", newline="\n") as dest:
        generate(dest, args.depth, args.variant, mode=args.mode)
