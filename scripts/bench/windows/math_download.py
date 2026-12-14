"""Fetch a published solution and authenticate the exact uncompressed export."""

from compression import zstd
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def download(name, spec, directory):
    url = spec["url"]
    if not re.fullmatch(r"https://math\.mit\.edu/~drew/[a-z0-9-]+/exports/" + re.escape(name) +
                        r"\.solution\.ndjson\.zst", url):
        raise ValueError(f"Unexpected solution address for {name}")
    archive = directory / (name + ".ndjson.zst")
    if not archive.exists():
        tmp = archive.with_suffix(".download")
        subprocess.run(["curl.exe", "--disable", "--proto", "=https", "--fail", "--retry", "3",
                        "--location", "--silent", "--show-error", "--max-time", "900",
                        "--output", str(tmp), url], check=True)
        if tmp.stat().st_size != spec["compressed_bytes"]:
            raise ValueError("archive length " + name)
        tmp.replace(archive)
    return archive


def fetch(name, spec, directory, lean):
    target = directory / (name + ".ndjson")
    if not target.exists():
        if shutil.disk_usage(directory).free < 32 << 30:
            raise OSError("Keep 32 GiB free on drive D before extraction")
        archive = download(name, spec, directory)
        opts = {zstd.DecompressionParameter.window_log_max: 30}
        with TemporaryDirectory(dir=directory) as stage:
            path = Path(stage) / target.name
            with zstd.open(archive, "rb", options=opts) as stream, path.open("wb") as out:
                while chunk := stream.read(1 << 20):
                    if out.tell() + len(chunk) > 32 << 30 or shutil.disk_usage(directory).free < 16 << 30:
                        raise OSError("Uncompressed size or disk guard")
                    out.write(chunk)
            if digest(path) != spec["sha256"]:
                raise ValueError("input checksum " + name)
            path.rename(target)
    with target.open("rb") as stream:
        meta = json.loads(stream.readline(16384))["meta"]
    if meta["format"]["version"] != "3.1.0" or meta["lean"]["githash"] != lean:
        raise ValueError(meta)
    return spec["sha256"]
