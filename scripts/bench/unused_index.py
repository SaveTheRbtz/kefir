"""Generate a conversion where an ordinary definition can discard an expensive index."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, depth, variant="unused", *, applied=False):
    """Only the constant family permits changing the base of the index."""
    if depth < 0 or variant not in ("unused", "observed", "ill"):
        raise ValueError("expected a nonnegative depth and a known control")
    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = terms["Export"](output)
    app, lam, pi = terms["app"], terms["lam"], terms["pi"]
    ty = export.write_expression("sort", export.level("succ", 0))
    prop = export.write_expression("sort", 0)
    export.declare("axiom", "A", ty)
    export.declare("axiom", "a", "A")
    export.declare("axiom", "b", "A")
    export.declare("axiom", "G", pi("x", "A", "A"))
    export.declare("axiom", "P", prop)
    export.declare("axiom", "Q", pi("x", "A", prop))
    body = app("Q", "x") if variant == "observed" else "P"
    export.declare("def", "I", pi("x", "A", prop), lam("x", "A", body), height=1)

    # A shared function doubles the number of G applications per level.
    twice = export.lower(lam("f", pi("x", "A", "A"), lam("x", "A", app("f", app("f", "x")))))
    function = export.lower("G")
    for _ in range(depth):
        function = export.lower(app(twice, function))

    left = app(function, "a")
    right = app(function, "A" if variant == "ill" else "b")
    if applied:
        # Force the checker to instantiate both the inferred type and the domain.
        indexed = app("I", "z")
        export.declare("axiom", "h", pi("z", "A", indexed))
        export.declare("axiom", "k", pi("z", "A", pi("u", indexed, "P")))
        proof = app("k", right, app("h", left))
    else:
        export.declare("axiom", "h", app("I", left))
        export.declare("axiom", "k", pi("u", app("I", right), "P"))
        proof = app("k", "h")
    export.declare("thm", "test", "P", proof)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("depth", type=int)
    cli.add_argument("destination", type=Path)
    cli.add_argument("--variant", choices=("unused", "observed", "ill"), default="unused")
    cli.add_argument("--applied", action="store_true", help="instantiate both type indices at the call")
    args = cli.parse_args()
    with args.destination.open("x", encoding="ascii", newline="\n") as out:
        generate(out, args.depth, args.variant, applied=args.applied)
