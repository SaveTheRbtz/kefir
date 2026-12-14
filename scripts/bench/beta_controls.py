"""Check whether beta reduction preserves sharing across distinct applications."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, depth, uses, *, reject=False):
    if depth < 0 or uses < 1:
        raise ValueError("expected nonnegative depth and a positive number of uses")
    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = terms["Export"](output)
    app, pi, lam = terms["app"], terms["pi"], terms["lam"]
    prop = export.write_expression("sort", 0)
    ty = export.write_expression("sort", export.level("succ", 0))
    export.declare("axiom", "A", ty)
    export.declare("axiom", "a", "A")
    export.declare("axiom", "b", "A")
    export.declare("axiom", "P", pi("x", "A", prop))
    target = export.lower(app("P", "a"))
    export.declare("axiom", "p", target)
    export.declare("axiom", "F", pi("x", "A", pi("q", app("P", "x"), pi("r", target, target))))

    # A closed identity function under any number of nested beta redexes.
    # Pass expression IDs between iterations to keep generator stack use flat.
    identity = export.lower(lam("x", "A", "x"))
    for _ in range(depth):
        identity = export.lower(lam("x", "A", app(identity, "x")))

    proof = export.lower("p")
    for i in range(uses):
        # Bypass Export's interner for just this call site. All sites share
        # the function. Only the innermost invalid use demands evidence of P b.
        arg = export.lower("b" if reject and i == 0 else "a")
        call = next(export.expressions)
        export.emit({"ie": call, "app": dict(fn=identity, arg=arg)})
        proof = export.lower(app("F", call, "p", proof))
    export.declare("thm", "test", target, proof)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("depth", type=int)
    cli.add_argument("uses", type=int)
    cli.add_argument("destination", type=Path)
    cli.add_argument("--reject", action="store_true")
    args = cli.parse_args()
    with args.destination.open("x", encoding="ascii", newline="\n") as out:
        generate(out, args.depth, args.uses, reject=args.reject)
