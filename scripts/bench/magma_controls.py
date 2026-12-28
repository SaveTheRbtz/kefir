"""Recreate the finite-domain controls in PERFORMANCE-STUDIES.md from pinned Arena inputs."""

import argparse
from hashlib import sha256
import json
from pathlib import Path


# Original domain and the expression ID of countermodel.op's outer lambda.
SOURCES = {
    "41333e6e8c06623d8064583e040d2983148ca7d2c6e98b6604c0fc98ef8b7102": (7, 6244),
    "36895459051bfb2494aa6a5c8542b36581c74f03a5cbe59282874e2068a47a32": (21, 6241),
}
# Fields containing expression IDs in the suffix of these two pinned exports.
EXPRESSION_FIELDS = {"ie", "fn", "arg", "type", "body", "value", "struct", "rhs"}


def shift_expressions(row, after, count):
    if isinstance(row, list):
        for item in row:
            shift_expressions(item, after, count)
    if isinstance(row, dict):
        for field, value in row.items():
            if field in EXPRESSION_FIELDS and type(value) is int and value > after:
                row[field] += count
            else:
                shift_expressions(value, after, count)


def write_control(source, output, domain, operation, prefix):
    data = source.read_bytes()
    source_key = sha256(data).hexdigest()
    if source_key not in SOURCES:
        raise ValueError("expected a pinned magma-list-pair-n7 or magma-list-pair-n21 export")
    old_domain, root = SOURCES[source_key]
    rows = [json.loads(line) for line in data.splitlines()]
    split = next(i for i, row in enumerate(rows) if row.get("def", {}).get("value") == root)
    expr = {row["ie"]: row for row in rows[:split] if "ie" in row}
    outer = expr[root]["lam"]
    inner = expr[outer["body"]]["lam"]
    applied = expr[inner["body"]]["app"]
    fin_mk_at_domain = expr[applied["fn"]]["app"]["fn"]
    zero = next(i for i, row in expr.items() if row.get("natVal") == "0")
    x = next(i for i, row in expr.items() if row.get("bvar") == 1)

    # Supply all three bodies to every arm. Only the final choice of operation varies.
    extra = []

    def insert(tag, fields):
        slot = root + len(extra) + 1
        extra.append({"ie": slot, tag: fields})
        return slot

    def app(fn, arg):
        return insert("app", {"fn": fn, "arg": arg})

    def body(term):
        return insert("lam", {**outer, "body": insert("lam", {**inner, "body": term})})

    predecessor = insert("natVal", str(domain - 1))
    zero_lt_succ = insert("const", {"name": 1096, "us": []})  # Nat.zero_lt_succ
    zero_body = body(app(app(fin_mk_at_domain, zero), app(zero_lt_succ, predecessor)))
    projection = body(x)
    for row in rows:
        if row.get("natVal") in (str(old_domain), str(old_domain - 1)):
            row["natVal"] = str(domain + int(row["natVal"]) - old_domain)
    for row in rows[split:]:
        shift_expressions(row, root, len(extra))
    rows[split]["def"]["value"] = {"arithmetic": root, "zero": zero_body, "projection": projection}[operation]
    rows[split:split] = extra
    if prefix:
        rows.pop()  # Omit only the final countermodel declaration.
    with output.open("x", encoding="utf-8", newline="\n") as stream:
        for row in rows:
            stream.write(json.dumps(row, sort_keys=True, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("domain", type=int)
    parser.add_argument("operation", choices=("arithmetic", "zero", "projection"))
    parser.add_argument("--prefix", action="store_true")
    args = parser.parse_args()
    if args.domain < 2:
        parser.error("the counterexample needs at least two elements")
    write_control(args.source, args.output, args.domain, args.operation, args.prefix)
