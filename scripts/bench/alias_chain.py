"""Demand each prefix of a type alias chain in a single declaration."""

import argparse
from pathlib import Path
from runpy import run_path


ORDERS = ("forward", "reverse", "flat")


def generate(out, depth, order="forward", reject=False):
    if depth < 1 or order not in ORDERS:
        raise ValueError("expected a positive depth and a known order")
    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    ex = terms["Export"](out)
    app, pi = terms["app"], terms["pi"]
    typ = ex.write_expression("sort", ex.level("succ", 0))
    ex.declare("axiom", "A", typ)
    ex.declare("axiom", "B", typ)
    ex.declare("axiom", "a", "A")
    ex.declare("axiom", "other", "B")
    ex.declare("axiom", "join", pi("x", "A", pi("y", "A", "A")))

    # Exposing the function type of f_i requires unfolding T_i. The
    # flat control points every definition directly at the function type.
    for i in range(depth):
        body = pi("x", "A", "A") if i == 0 or order == "flat" else f"T{i - 1}"
        ex.declare("def", f"T{i}", typ, body)
        ex.declare("axiom", f"f{i}", f"T{i}")

    indices = range(depth)
    if order == "reverse":
        indices = reversed(indices)
    calls = []
    for pos, i in enumerate(indices, start=1):
        arg = "other" if reject and pos == depth else "a"
        calls.append(ex.lower(app(f"f{i}", arg)))

    # Balance the consumer so that its own nesting grows logarithmically.
    while len(calls) > 1:
        pairs = zip(calls[::2], calls[1::2])
        layer = [ex.lower(app("join", a, b)) for a, b in pairs]
        if len(calls) % 2:
            layer.append(calls[-1])
        calls = layer
    ex.declare("def", "root", "A", calls[0])


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("depth", type=int)
    cli.add_argument("path", type=Path)
    cli.add_argument("--order", choices=ORDERS, default="forward")
    cli.add_argument("--reject", action="store_true", help="give the last call an argument of type B")
    args = cli.parse_args()
    if args.depth < 1:
        cli.error("depth must be positive")
    with args.path.open("x", encoding="ascii", newline="\n") as out:
        generate(out, args.depth, args.order, args.reject)
