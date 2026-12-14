"""Generate a small typed application whose discarded operand doubles in cost."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, depth, variant="ok"):
    """The valid result is P a. Mutants fail at the operand or the final proof."""
    if depth < 0 or variant not in ("ok", "ill", "mismatch"):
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
    export.declare("axiom", "P", pi("x", "A", prop))
    target = app("P", "a")
    export.declare("axiom", "p", target)
    export.declare("axiom", "use", pi("x", "A", pi("h", app("P", "x"), target)))

    # Each source node doubles the number of G applications under strict evaluation.
    twice = export.lower(lam("f", pi("x", "A", "A"), lam("x", "A", app("f", app("f", "x")))))
    function = export.lower("G")
    for _ in range(depth):
        function = export.lower(app(twice, function))

    operand = app(function, "A" if variant == "ill" else "a")
    discard = lam("z", "A", "b" if variant == "mismatch" else "a")
    proof = app("use", app(discard, operand), "p")
    export.declare("thm", "test", target, proof)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("depth", type=int)
    cli.add_argument("destination", type=Path)
    cli.add_argument("--variant", choices=("ok", "ill", "mismatch"), default="ok")
    args = cli.parse_args()
    with args.destination.open("x", encoding="ascii", newline="\n") as out:
        generate(out, args.depth, args.variant)
