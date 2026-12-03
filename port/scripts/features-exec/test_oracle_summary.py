#!/usr/bin/env python3
"""Focused regressions for strict world coverage and summary parse failures."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SUMMARY = Path(__file__).with_name("oracle_summary.py")
PAIR = "515151:-700,-700,8,8"
TAG = "515151--700--700-8x8"
EXPECTED_CHUNKS = 64
EXPECTED_VOXELS = 6_291_456


class OracleSummaryRegressionTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(
            prefix="gaius-oracle-summary-", dir=os.environ.get("TMPDIR")
        )
        self.addCleanup(self.temp.cleanup)
        self.out = Path(self.temp.name)
        world = {
            "differs": {},
            "chunks": EXPECTED_CHUNKS,
            "voxels": EXPECTED_VOXELS,
            "voxelsStateDiff": 0,
        }
        files = {
            f"cmp/{TAG}.compare": "COMPARE jobs=100 identical=100 mismatches=0 declined=0 errors=0\n",
            f"cmp/{TAG}.report": "HANDOFF kernel=compare jobs=100 handed=100 declined=0{} kernelErrors=0 installFailures=0 tickRejected=0 frontierNotReady=0 worldDecline=null\n",
            f"cmp/{TAG}.tracediff.txt": "TRACEDIFF chunks=100 diverging=0 onlyA=0 onlyB=0\n",
            f"cmp/{TAG}.cmp.json": json.dumps(world),
            f"cmp/{TAG}.poicmp": "poilog identical\n",
            f"e2e/{TAG}.cmp.json": json.dumps(world),
            f"e2e/{TAG}.poicmp": "poilog identical\n",
            f"e2e/{TAG}.report": "HANDOFF kernel=exec jobs=100 handed=100 declined=0 kernelErrors=0 installFailures=0 tickRejected=0 frontierNotReady=0 worldDecline=null\n",
        }
        for relative, content in files.items():
            path = self.out / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8")

    def run_summary(self, raw_required=False):
        env = os.environ.copy()
        env["RUN_CMP"] = "1"
        env["RUN_E2E"] = "1"
        env["RAW_BYTES_REQUIRED"] = "1" if raw_required else "0"
        env.pop("ORACLE_ALLOW_MISMATCH", None)
        return subprocess.run(
            [sys.executable, str(SUMMARY), str(self.out), PAIR],
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )

    def test_raw_byte_only_difference_fails_strict_gate_with_full_buffer_diagnostics(self):
        for kind in "cmp", "e2e":
            path = self.out / f"{kind}/{TAG}.cmp.json"
            world = json.loads(path.read_text(encoding="utf-8"))
            world.update(
                differs={"RAW nbt bytes (no light)": 1},
                rawByteChecks=EXPECTED_CHUNKS,
                rawByteMismatches=1,
                rawByteFirstDiffs=[
                    {"chunk": "-700,-700", "offset": 264, "length_a": 35027, "length_b": 35027}
                ],
            )
            path.write_text(json.dumps(world), encoding="utf-8")

        result = self.run_summary(raw_required=True)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("rawByteDiffs=1", result.stdout)
        self.assertIn("e2e world/POI differs", result.stderr)

    def test_raw_byte_gate_requires_one_comparison_per_chunk(self):
        result = self.run_summary(raw_required=True)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("exact raw-byte comparisons=0, expected one per chunk (64)", result.stderr)

    def set_declines(self, structure, regular=0):
        declined = structure + regular
        handed = 100 - declined
        compare = self.out / f"cmp/{TAG}.compare"
        compare.write_text(
            f"COMPARE jobs={handed} identical={handed} mismatches=0 declined=0 errors=0\n",
            encoding="utf-8",
        )
        reasons = []
        if structure:
            reasons.append(f"structure start in suffix steps={structure}")
        if regular:
            reasons.append(f"neighbour status full={regular}")
        encoded = "{" + ", ".join(reasons) + "}"
        report = (
            f"HANDOFF kernel=compare jobs=100 handed={handed} declined={declined}{encoded} "
            "kernelErrors=0 installFailures=0 tickRejected=0 frontierNotReady=0 worldDecline=null\n"
        )
        (self.out / f"cmp/{TAG}.report").write_text(report, encoding="utf-8")
        (self.out / f"cmp/{TAG}.tracediff.txt").write_text(
            f"TRACEDIFF chunks={handed} diverging=0 onlyA=0 onlyB=0\n", encoding="utf-8"
        )
        e2e_report = (
            f"HANDOFF kernel=exec jobs=100 handed={handed} declined={declined}{encoded} "
            "kernelErrors=0 installFailures=0 tickRejected=0 frontierNotReady=0 worldDecline=null\n"
        )
        (self.out / f"e2e/{TAG}.report").write_text(e2e_report, encoding="utf-8")

    def test_accepts_complete_515151_region(self):
        result = self.run_summary()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_accepts_empty_heightmap_diagnostic(self):
        for kind in "cmp", "e2e":
            path = self.out / f"{kind}/{TAG}.report"
            with path.open("a", encoding="utf-8") as stream:
                stream.write("HEIGHTMAP masks in snapshots (bit = Heightmap.Types ordinal: WORLD_SURFACE): {}\n")

        result = self.run_summary()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def set_structure_only_no_dispatch(self):
        self.set_declines(structure=100)
        for kind in "cmp", "e2e":
            path = self.out / f"{kind}/{TAG}.report"
            with path.open("a", encoding="utf-8") as stream:
                stream.write("HEIGHTMAP masks in snapshots (bit = Heightmap.Types ordinal: WORLD_SURFACE): {}\n")
        (self.out / f"cmp/{TAG}.jvm.f.trace").write_text("", encoding="utf-8")
        # A missing Rust trace makes tracediff.py emit a diagnostic, not a
        # TRACEDIFF record. The original traces remain the source of truth.
        (self.out / f"cmp/{TAG}.tracediff.txt").write_text(
            "FileNotFoundError: missing Rust trace\n", encoding="utf-8"
        )

    def test_structure_only_no_dispatch_counts_jobs_but_still_fails(self):
        self.set_structure_only_no_dispatch()
        for rust_trace_exists in False, True:
            with self.subTest(rust_trace_exists=rust_trace_exists):
                if rust_trace_exists:
                    (self.out / f"cmp/{TAG}.rust.trace").write_text("", encoding="utf-8")
                result = self.run_summary()
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn("cmp identical=0", result.stderr)
                self.assertIn("e2e handed=0", result.stderr)
                self.assertIn("TOTAL regions=1 jobs=100 identical=0 mismatches=0 declined=100 errors=0", result.stdout)
                self.assertIn("TRACEDIFF not-applicable structure-only zero-dispatch verified-empty", result.stdout)
                self.assertNotIn("malformed", result.stderr)
                self.assertNotIn("trace", result.stderr)

    def test_structure_only_no_dispatch_rejects_nonempty_traces(self):
        self.set_structure_only_no_dispatch()
        for suffix, label in (("rust.trace", "Rust"), ("jvm.f.trace", "Java")):
            with self.subTest(trace=label):
                path = self.out / f"cmp/{TAG}.{suffix}"
                path.write_text("unexpected feature execution\n", encoding="utf-8")
                result = self.run_summary()
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(f"zero-dispatch {label} trace is not empty", result.stderr)
                self.assertIn("invalid-traces", result.stdout)
                self.assertNotIn("verified-empty", result.stdout)
                self.assertNotIn("Traceback", result.stderr)
                path.write_text("", encoding="utf-8")

    def test_structure_only_no_dispatch_requires_java_trace(self):
        self.set_structure_only_no_dispatch()
        (self.out / f"cmp/{TAG}.jvm.f.trace").unlink()

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("zero-dispatch Java trace is not empty", result.stderr)
        self.assertNotIn("verified-empty", result.stdout)

    def test_zero_dispatch_structure_tags_still_must_agree(self):
        for kind in "cmp", "e2e":
            with self.subTest(kind=kind):
                self.set_structure_only_no_dispatch()
                path = self.out / f"{kind}/{TAG}.report"
                path.write_text(
                    path.read_text(encoding="utf-8").replace(
                        "structure start in suffix steps=100", "neighbour status full=100"
                    ), encoding="utf-8",
                )
                result = self.run_summary()
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(f"{kind} regularDeclined=100/100 exceeds 10%", result.stderr)
                self.assertIn("structure-start decline count differs between cmp and e2e", result.stderr)

    def test_zero_dispatch_still_requires_exact_raw_bytes(self):
        self.set_structure_only_no_dispatch()
        for kind in "cmp", "e2e":
            path = self.out / f"{kind}/{TAG}.cmp.json"
            world = json.loads(path.read_text(encoding="utf-8"))
            world.update(rawByteChecks=EXPECTED_CHUNKS, rawByteMismatches=0, rawByteFirstDiffs=[])
            if kind == "e2e":
                world.update(
                    differs={"RAW nbt bytes (no light)": 1}, rawByteMismatches=1,
                    rawByteFirstDiffs=[{"chunk": "-700,-700", "offset": 0, "length_a": 1, "length_b": 1}],
                )
            path.write_text(json.dumps(world), encoding="utf-8")

        result = self.run_summary(raw_required=True)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("e2e world/POI differs", result.stderr)
        self.assertIn("rawByteDiffs=1", result.stdout)

    def test_dispatched_jobs_still_require_trace_diff(self):
        (self.out / f"cmp/{TAG}.tracediff.txt").unlink()
        (self.out / f"cmp/{TAG}.jvm.f.trace").write_text("", encoding="utf-8")
        (self.out / f"cmp/{TAG}.rust.trace").write_text("", encoding="utf-8")

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("missing cmp trace diff", result.stderr)
        self.assertNotIn("not-applicable", result.stdout)

    def test_rejects_crlf_compare_record(self):
        path = self.out / f"cmp/{TAG}.compare"
        path.write_text(
            "COMPARE jobs=100 identical=100 mismatches=0 declined=0 errors=0\r\n",
            encoding="utf-8",
        )

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("malformed cmp compare", result.stderr)
        self.assertIn("contains a CR", result.stderr)

    def test_rejects_crlf_poi_record(self):
        path = self.out / f"cmp/{TAG}.poicmp"
        path.write_text("poilog identical\r\n", encoding="utf-8")

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("malformed cmp POI comparison", result.stderr)

    def test_rejects_one_chunk_e2e_dump_for_515151_region(self):
        path = self.out / f"e2e/{TAG}.cmp.json"
        world = json.loads(path.read_text(encoding="utf-8"))
        world["chunks"] = 1
        world["voxels"] = 98_304
        path.write_text(json.dumps(world), encoding="utf-8")

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(
            "e2e world size invalid chunks=1 voxels=98304 expected_chunks=64 expected_voxels=6291456",
            result.stderr,
        )
        self.assertNotIn("Traceback", result.stderr)

    def test_missing_cmp_report_fails_cleanly(self):
        (self.out / f"cmp/{TAG}.report").unlink()

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("missing cmp handoff report", result.stderr)
        self.assertNotIn("Traceback", result.stderr)

    def test_structure_start_declines_are_reported_separately(self):
        self.set_declines(structure=72)

        result = self.run_summary()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("structureDeclined=72 regularDeclined=0", result.stdout)
        self.assertIn("structureOnlyExempt=yes", result.stdout)
        self.assertIn("structure_declined=72 regular_declined=0", result.stdout)
        self.assertIn("structure_only_exempt_regions=1", result.stdout)
        self.assertIn("e2e_structure_declined=72 e2e_regular_declined=0", result.stdout)
        self.assertIn("e2e_structure_only_exempt_regions=1", result.stdout)

    def test_regular_declines_still_fail_the_ten_percent_gate(self):
        self.set_declines(structure=60, regular=12)

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("cmp regularDeclined=12/100 exceeds 10%", result.stderr)
        self.assertIn("e2e regularDeclined=12/100 exceeds 10%", result.stderr)

    def test_structure_declines_are_excluded_but_regular_declines_are_gated(self):
        self.set_declines(structure=60, regular=5)

        result = self.run_summary()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("structureDeclined=60 regularDeclined=5 structureOnlyExempt=no", result.stdout)
        self.assertIn("structure_declined=60 regular_declined=5", result.stdout)

    def test_structure_tags_cannot_hide_regular_declines(self):
        self.set_declines(structure=60, regular=11)
        report = self.out / f"cmp/{TAG}.report"
        report.write_text(
            report.read_text(encoding="utf-8").replace(
                "structure start in suffix steps=60, neighbour status full=11",
                "structure start in suffix steps=71",
            ),
            encoding="utf-8",
        )

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("e2e regularDeclined=11/100 exceeds 10%", result.stderr)
        self.assertIn("structure-start decline count differs between cmp and e2e", result.stderr)

    def test_structure_reason_counts_must_match_declines(self):
        self.set_declines(structure=72)
        report = self.out / f"cmp/{TAG}.report"
        report.write_text(
            report.read_text(encoding="utf-8").replace("steps=72", "steps=71"),
            encoding="utf-8",
        )

        result = self.run_summary()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("decline reason counts do not match declined jobs", result.stderr)
        self.assertNotIn("Traceback", result.stderr)

    def test_generic_cmp_kernel_decline_uses_e2e_reason_without_false_mismatch(self):
        (self.out / f"cmp/{TAG}.compare").write_text(
            "COMPARE jobs=100 identical=99 mismatches=0 declined=1 errors=0\n",
            encoding="utf-8",
        )
        (self.out / f"cmp/{TAG}.report").write_text(
            "HANDOFF kernel=compare jobs=100 handed=100 declined=0{} kernelErrors=0 "
            "installFailures=0 tickRejected=0 frontierNotReady=0 worldDecline=null\n",
            encoding="utf-8",
        )
        (self.out / f"cmp/{TAG}.tracediff.txt").write_text(
            "TRACEDIFF chunks=99 diverging=0 onlyA=1 onlyB=0\n",
            encoding="utf-8",
        )
        (self.out / f"e2e/{TAG}.report").write_text(
            "HANDOFF kernel=exec jobs=100 handed=99 declined=1{kernel: IllegalStateException=1} "
            "kernelErrors=1 installFailures=0 tickRejected=0 frontierNotReady=0 worldDecline=null\n",
            encoding="utf-8",
        )

        result = self.run_summary()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("declined=1 structureDeclined=0 regularDeclined=1", result.stdout)
        self.assertNotIn("decline reasons do not match", result.stderr)


if __name__ == "__main__":
    unittest.main()
