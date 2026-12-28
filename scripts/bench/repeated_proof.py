"""A dependent rule consumes the same checked proof twice at every level."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(out, depth, variant="valid"):
    if depth < 1 or variant not in ("valid", "premise", "result"):
        raise ValueError("expected a positive depth and a known control")
    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    ex = terms["Export"](out)
    app, pi = terms["app"], terms["pi"]
    sort = ex.write_expression("sort", ex.level("succ", 0))
    ex.declare("axiom", "A", sort)
    ex.declare("axiom", "P", pi("x", "A", ex.write_expression("sort", 0)))
    for name in ("a", "b"):
        ex.declare("axiom", name, "A")
        ex.declare("axiom", "p" + name, app("P", name))
    family = app("P", "x")
    rule = pi("x", "A", pi("left", family, pi("right", family, family)))
    ex.declare("axiom", "join", rule)
    # Pass the same expression ID twice. A nested Python term would
    # expand the generator's own work along both paths.
    proof = ex.lower("pa")
    for level in range(depth):
        right = "pb" if variant == "premise" and level + 1 == depth else proof
        proof = ex.lower(app("join", "a", proof, right))
    goal = app("P", "b" if variant == "result" else "a")
    ex.declare("thm", "root", goal, proof)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("depth", type=int)
    cli.add_argument("path", type=Path)
    cli.add_argument("--variant", choices=("valid", "premise", "result"), default="valid")
    args = cli.parse_args()
    if args.depth < 1:
        cli.error("depth must be positive")
    with args.path.open("x", encoding="ascii", newline="\n") as out:
        generate(out, args.depth, args.variant)
