"""Generate proofs with distinct binders over one shared capture."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, width, count):
    if not 2 <= width <= 31 or count < 2 or count & (count - 1):
        raise ValueError("expected width 2–31 and a power of two count of at least two")

    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = terms["Export"](output)
    pi, lam, app = terms["pi"], terms["lam"], terms["app"]
    prop = export.write_expression("sort", 0)
    export.declare("axiom", "P", prop)
    export.declare("axiom", "S", pi("A", prop, pi("f", pi("z", "A", prop), prop)))

    def result(domain, capture):
        return app("S", domain, lam("z", domain, capture))

    # The final argument varies the lambda domain. Its body refers only
    # to the first argument, at the far end of the checked prefix.
    signature = pi("D", prop, result("D", "x0"))
    for i in reversed(range(width - 1)):
        signature = pi(f"x{i}", prop, signature)
    export.declare("axiom", "K", signature)
    export.declare("axiom", "join", pi("a", "P", pi("b", "P", "P")))
    export.declare("axiom", "use", pi("A", prop, pi("s", result("A", "P"), "P")))

    # Repeated calls within one proof allow the checker to compile K's
    # signature after its first use. Pair leaves to keep depth logarithmic.
    leaves = []
    prefix = ["P"] * (width - 1)
    for i in range(count):
        domain = f"D{i}"
        export.declare("axiom", domain, prop)
        leaves.append(app("use", domain, app("K", *prefix, domain)))
    # One very large tree can exhaust the attempt before reaching K.
    # Keep each proof within the bounds measured for this control.
    for start in range(0, count, 32):
        batch = leaves[start:start + 32]
        while len(batch) > 1:
            batch = [app("join", left, right)
                     for left, right in zip(batch[::2], batch[1::2], strict=True)]
        export.declare("thm", f"G{start}", "P", batch[0])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("width", type=int)
    parser.add_argument("count", type=int)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        generate(stream, args.width, args.count)
