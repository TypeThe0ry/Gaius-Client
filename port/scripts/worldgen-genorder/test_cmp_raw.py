#!/usr/bin/env python3
"""Exact raw NBT buffer comparisons and first-difference reporting."""
import gzip
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


CMP = Path(__file__).with_name("cmp.py")


class RawNbtComparisonTests(unittest.TestCase):
    def test_raw_difference_is_diagnostic_and_reports_first_differing_offset(self):
        with tempfile.TemporaryDirectory(prefix="cmp-raw-") as temporary:
            root = Path(temporary)
            raw_a = root / "raw-a"
            raw_b = root / "raw-b"
            raw_a.mkdir()
            raw_b.mkdir()
            left = b"vanilla-nbt"
            right = b"vanilla-mbt"
            name = "chunk_4_-2.nbt.gz"
            for directory, data in ((raw_a, left), (raw_b, right)):
                with gzip.open(directory / name, "wb") as stream:
                    stream.write(data)

            def dump(path, data):
                path.write_text(
                    "\n".join(
                        (
                            "SUMMARY ops=1",
                            "CHUNK 4 -2 FULL",
                            "VOX 0*1",
                            "BN plains",
                            "BIO 0*1",
                            "RAW %d %s" % (len(data), hashlib.sha256(data).hexdigest()),
                        )
                    )
                    + "\n",
                    encoding="utf-8",
                )

            dump_a = root / "a.txt"
            dump_b = root / "b.txt"
            dump_a.write_text("", encoding="utf-8")
            dump_b.write_text("", encoding="utf-8")
            dump(dump_a, left)
            dump(dump_b, right)
            result_json = root / "compare.json"
            result = subprocess.run(
                [
                    sys.executable,
                    str(CMP),
                    str(dump_a),
                    str(dump_b),
                    "--json",
                    str(result_json),
                    "--raw-a-dir",
                    str(raw_a),
                    "--raw-b-dir",
                    str(raw_b),
                ],
                check=True,
                text=True,
                capture_output=True,
                env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"},
            )
            self.assertIn("RAW_BYTES exact_buffer_checks=1 mismatches=1", result.stdout)
            self.assertIn("RAW_BYTES first-diff chunk=4,-2 offset=8 lengths=11/11", result.stdout)
            data = json.loads(result_json.read_text(encoding="utf-8"))
            self.assertEqual(data["differs"]["RAW nbt bytes (no light)"], 1)
            self.assertTrue(all(value == 0 for key, value in data["differs"].items()
                                if key != "RAW nbt bytes (no light)"))
            self.assertEqual(data["rawByteChecks"], 1)
            self.assertEqual(data["rawByteMismatches"], 1)
            self.assertEqual(data["rawByteFirstDiffs"][0]["offset"], 8)


if __name__ == "__main__":
    unittest.main()
