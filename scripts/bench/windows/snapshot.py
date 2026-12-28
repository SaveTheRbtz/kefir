"""Collect the local D: benchmark receipts without retaining files or process IDs."""
from collect import HERE, NATIVE, arena, image, read, require, save

def main():
    specs = read(HERE / "revs.json")
    data = dict(original=specs["original16"]["revision"], current=specs["current16"]["revision"],
                inputs=dict(arena=arena.digest(HERE / "cases.json"),
                            **{k:v[2] for k, v in NATIVE.items()}),
                bytes=dict(arena=sum(c["size"] for c in read(HERE/"cases.json")),
                           **{k:v[1] for k, v in NATIVE.items()}),
                images={}, trials=[], timeouts=[])
    for name, spec in specs.items():
        if name == "original96":  # Older directories still list the retired GRH build.
            continue
        exe, receipt = image(spec, name.startswith("original"))
        info = {field: receipt[field] for field in ("rust", "mode", "profile_sha256", "target",
            "cpu", "opt_level", "lto", "codegen_units", "overflow_checks", "features",
            "allocator", "training_sha256", "invalid_sha256", "source_archive_sha256")}
        info.update(source=spec["manifest"], budget=spec["budget"], revision=spec["revision"])
        data["images"][receipt["sha256"]] = info
        for task in (("grh",) if spec["budget"] == 96 else ("arena", "ns")):
            for path in sorted(HERE.glob(f"{task}-{spec['key']}-shared-*.json")):
                row = read(path)
                require(row["binary"] == receipt["sha256"], path)
                if row.get("status") == "timeout":
                    data["timeouts"].append(row)
                    continue
                if row["report"]:
                    rep = row["report"]
                    row["report"] = {k:rep[k] for k in ("outcome","code","checked_declarations",
                        "accounting","location") if k in rep}
                data["trials"].append(row)
    save(HERE / "zen3.json", data)
    print(len(data["trials"]), "run records")

if __name__ == "__main__":
    main()
