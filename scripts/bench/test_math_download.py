from hashlib import sha256
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from windows import math_cases


@unittest.skipUnless(sys.version_info >= (3, 14), "Windows runner uses Python 3.14")
class PublishedExport(unittest.TestCase):
    @patch("shutil.disk_usage")
    def test_verified_publication(self, disk_usage):
        disk_usage.return_value.free = 64 << 30
        from compression import zstd
        from windows import math_download

        payload = (b'{"meta":{"format":{"version":"3.1.0"},"lean":{"githash":"' +
                   math_cases.LEAN.encode() + b'"}}}\n')
        data = zstd.compress(payload)
        spec = dict(url="https://math.mit.edu/~drew/erh/exports/Example.solution.ndjson.zst",
                    compressed_bytes=len(data), sha256=sha256(payload).hexdigest())
        with TemporaryDirectory() as directory:
            path = Path(directory)
            packed = path / "Example.ndjson.zst"
            packed.write_bytes(data)
            with self.assertRaisesRegex(ValueError, "input checksum"):
                with math_download.fetch("Example", dict(spec, sha256="0"*64), path, math_cases.LEAN):
                    self.fail("Unverified export")
            self.assertEqual(list(path.iterdir()), [packed])
            with math_download.fetch("Example", spec, path, math_cases.LEAN) as (target, digest):
                self.assertEqual(digest, spec["sha256"])
                self.assertEqual(target.read_bytes(), payload)
            self.assertEqual(list(path.iterdir()), [packed])
            with self.assertRaisesRegex(RuntimeError, "interrupted"):
                with math_download.fetch("Example", spec, path, math_cases.LEAN):
                    raise RuntimeError("interrupted")
            self.assertEqual(list(path.iterdir()), [packed])
            with self.assertRaisesRegex(ValueError, "Unexpected solution"):
                math_download.download("Other", spec, path)
