"""Generate a Lean export with shared application prefixes.

The final declaration checks prefixes in the chosen order. The value
case also demands comparison in a dependent index. Both invalid variants
change only the last request, after any earlier prefixes can be cached.
"""
import argparse
from pathlib import Path
from runpy import run_path

ORDERS = ("forward", "reverse", "once")
DEMAND = ("type", "value")
VARIANTS = ("valid", "argument", "result")


def generate(out, depth, order="forward", demand="type", variant="valid"):
    if depth < 1 or order not in ORDERS or demand not in DEMAND or variant not in VARIANTS:
        raise ValueError("expected a positive depth and known options")
    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    ex = terms["Export"](out)
    app, lam, pi = terms["app"], terms["lam"], terms["pi"]
    typ = ex.write_expression("sort", ex.level("succ", 0))
    ex.declare("axiom", "A", typ)
    ex.declare("axiom", "B", typ)
    ex.declare("axiom", "a", "A")
    ex.declare("axiom", "other", "B")
    ex.declare("axiom", "join", pi("x", "A", pi("y", "A", "A")))
    if demand == "type":
        ex.declare("axiom", "use", pi("T", typ, pi("x", "T", "A")))
    else:
        prop = ex.write_expression("sort", 0)
        ex.declare("axiom", "P", pi("T", typ, pi("x", "T", prop)))
        family = app("P", "T", "x")
        ex.declare("axiom", "make", pi("T", typ, pi("x", "T", family)))
        ex.declare("axiom", "use", pi("T", typ, pi("x", "T", pi("p", family, "A"))))

    # One shared suffix of the function type per prefix of the call.
    types = [ex.lower("A")]
    for _ in range(depth):
        types.append(ex.lower(pi("x", "A", types[-1])))
    ex.declare("axiom", "f", types[-1])
    prefixes = [ex.lower("f")]
    for _ in range(depth):
        prefixes.append(ex.lower(app(prefixes[-1], "a")))
    indices = list(range(1, depth + 1))
    if order == "reverse":
        indices.reverse()
    if order == "once":
        indices = indices[-1:]
    calls = []
    for i in indices:
        ty, val = types[depth - i], prefixes[i]
        if i == indices[-1]:
            if variant == "argument":
                val = ex.lower(app(prefixes[i - 1], "other"))
            if variant == "result":
                ty = types[depth - i + 1]
        if demand == "type":
            term = app("use", ty, val)
        else:
            # Compare a prefix with its beta expansion inside an index.
            wrapped = app(lam("v", ty, "v"), val)
            term = app("use", ty, val, app("make", ty, wrapped))
        calls.append(ex.lower(term))
    while len(calls) > 1:
        # Keep the consumer balanced so its depth grows logarithmically.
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
    cli.add_argument("--demand", choices=DEMAND, default="type")
    cli.add_argument("--variant", choices=VARIANTS, default="valid")
    args = cli.parse_args()
    if args.depth < 1:
        cli.error("depth must be positive")
    with args.path.open("x", encoding="ascii", newline="\n") as out:
        generate(out, args.depth, args.order, args.demand, args.variant)
