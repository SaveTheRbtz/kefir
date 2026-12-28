"""Generate one theorem demanding many fields of the same record."""

import argparse
import itertools
import json
from pathlib import Path


def generate(width, order, invalid=False, dependent=False):
    """Use a power of two so the consumer stays a balanced tree."""
    if width < 4 or width & (width - 1):
        raise ValueError("width must be a power of two of at least four")
    orders = ("up", "down", "gap", "mixed") if dependent else ("up", "down", "alternate")
    if order not in orders:
        raise ValueError(f"expected one of {orders}")
    path = Path(__file__).resolve().parents[2] / "tests/recursor_fields.ndjson"
    fixture = [json.loads(line) for line in path.read_text().splitlines()]
    # Keep Switch and Parcel's names and rebuild its constructor and recursor.
    parcel = 83
    switch = 3
    stop = next(i for i, row in enumerate(fixture) if row.get("ie") == parcel)
    data = fixture[:stop + 1] + [row for row in fixture if 31 <= row.get("in", 0) <= 35]
    ids = itertools.count(parcel + 1)

    def expr(tag, value):
        index = next(ids)
        data.append({"ie": index, tag: value})
        return index

    def var(index):
        return expr("bvar", index)

    def const(name):
        return expr("const", dict(name=name, us=[]))

    def app(fn, arg):
        return expr("app", dict(fn=fn, arg=arg))

    def pi(name, domain, body):
        return expr("forallE", dict(binderInfo="default", name=name, type=domain, body=body))

    def lam(name, domain, body):
        return expr("lam", dict(binderInfo="default", name=name, type=domain, body=body))

    def declare(name, label, typ, value=None):
        data.append({"in": name, "str": {"pre": 0, "str": label}})
        item = dict(name=name, type=typ, levelParams=[])
        if value is None:
            item.update(isUnsafe=False)
            data.append({"axiom": item})
            return const(name)
        item.update(all=[name], value=value)
        data.append({"thm": item})

    def spine(head):
        for index in reversed(range(width)):
            head = app(head, var(index))
        return head

    def bind(binder, body):
        body = binder(31, last, body)
        for _ in range(width - 1):
            body = binder(31, switch, body)
        return body

    # In the dependent case the final field has type Tag of the first.
    last = switch
    if dependent:
        tag = declare(36, "Tag", pi(31, switch, 0))
        last = app(tag, var(width - 2))
    typ = bind(pi, parcel)
    minor = bind(pi, app(var(width), spine(const(30))))
    motive = pi(25, parcel, 2)
    rhs = lam(34, motive, lam(33, minor, bind(lam, spine(var(width)))))
    rec = pi(34, motive, pi(33, minor, pi(25, parcel, app(var(2), var(0)))))
    spec = next(row["inductive"] for row in fixture[stop:] if "inductive" in row)
    assert spec["ctors"][0]["name"] == 30
    spec["ctors"][0].update(numFields=width, type=typ)
    spec["recs"][0].update(type=rec)
    spec["recs"][0]["rules"][0].update(nfields=width, rhs=rhs)
    data.append({"inductive": spec})

    def field(index, record):
        return expr("proj", dict(typeName=29, idx=index, struct=record))

    first = 37 if dependent else 36
    x = declare(first, "first", parcel)
    y = declare(first + 1, "second", parcel)
    join = declare(first + 2, "join", pi(31, switch, pi(31, switch, switch)))
    claim = declare(first + 3, "Claim", 1)
    end = declare(first + 4, "done", pi(31, switch, claim))
    if dependent:
        consume = declare(42, "consume", pi(31, parcel, pi(31, app(tag, field(0, var(0))), switch)))
        # Cross the subjects without changing either field index.
        checks = [app(app(consume, x), field(width - 1, y if invalid else x)),
                  app(app(consume, y), field(width - 1, y))]
        early = [field(i, subject) for i in range(width - 1) for subject in (x, y)]
        terms = {"up": early + checks, "down": checks + early[::-1],
                 "mixed": early[:4] + checks + early[4:], "gap": early[2:4] + checks}[order]
    else:
        indices = reversed(range(width)) if order == "down" else range(width)
        subjects = (x, y) if order == "alternate" else (x,)
        terms = [field(width if invalid and i == width - 1 else i, subject)
                 for i in indices for subject in subjects]
    while len(terms) > 1:
        terms = [app(app(join, a), b) for a, b in zip(terms[::2], terms[1::2], strict=True)]
    declare(43 if dependent else 41, "allFields", claim, app(end, terms[0]))
    # Reach the worker path without adding any more expressions.
    return b" " * (8 << 20) + b"".join(
        json.dumps(row, separators=(",", ":")).encode() + b"\n" for row in data)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("width", type=int)
    cli.add_argument("path", type=Path)
    cli.add_argument("--order", default="up", help="up, down, alternate, or mixed/gap with --dependent")
    cli.add_argument("--dependent", action="store_true")
    cli.add_argument("--invalid", action="store_true", help="bad index or mismatched dependent subject")
    args = cli.parse_args()
    try:
        payload = generate(args.width, args.order, args.invalid, args.dependent)
    except ValueError as error:
        cli.error(str(error))
    with args.path.open("xb") as file:
        file.write(payload)
