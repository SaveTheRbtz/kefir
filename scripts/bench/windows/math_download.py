"""Fetch a published solution and authenticate the exact uncompressed export."""

from compression import zstd
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory


def download(name, spec, directory):
    url = spec["url"]
    if not re.fullmatch(r"https://math\.mit\.edu/~drew/[a-z0-9-]+/exports/" + re.escape(name) +
                        r"\.solution\.ndjson\.zst", url):
        raise ValueError(f"Unexpected solution address for {name}")
    archive = directory / (name + ".ndjson.zst")
    if not archive.exists():
        with TemporaryDirectory(dir=directory) as stage:
            tmp = Path(stage) / archive.name
            subprocess.run(["curl.exe", "--disable", "--proto", "=https", "--fail", "--retry", "3",
                            "--location", "--silent", "--show-error", "--max-time", "900",
                            "--output", str(tmp), url], check=True)
            if tmp.stat().st_size != spec["compressed_bytes"]:
                raise ValueError("archive length " + name)
            tmp.replace(archive)
    return archive


@contextmanager
def fetch(name, spec, directory, lean):
    """Keep only the compressed input after the pair, even on an exception."""
    if shutil.disk_usage(directory).free < 32 << 30:
        raise OSError("Keep 32 GiB free on drive D before extraction")
    archive = download(name, spec, directory)
    opts = {zstd.DecompressionParameter.window_log_max: 30}
    with TemporaryDirectory(dir=directory) as stage:
        path = Path(stage) / (name + ".ndjson")
        digest = hashlib.sha256()
        with zstd.open(archive, "rb", options=opts) as stream, path.open("wb") as out:
            while chunk := stream.read(1 << 20):
                if out.tell() + len(chunk) > 32 << 30 or shutil.disk_usage(directory).free < 16 << 30:
                    raise OSError("Uncompressed size or disk guard")
                digest.update(chunk)
                out.write(chunk)
        if digest.hexdigest() != spec["sha256"]:
            raise ValueError("input checksum " + name)
        with path.open("rb") as stream:
            meta = json.loads(stream.readline(16384))["meta"]
        if meta["format"]["version"] != "3.1.0" or meta["lean"]["githash"] != lean:
            raise ValueError(meta)
        yield path, spec["sha256"]
