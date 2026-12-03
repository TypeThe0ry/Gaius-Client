#!/usr/bin/env python3
"""Regression checks for the portable kernel mirror release gate."""

from copy import deepcopy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


GATE = Path(__file__).resolve().with_name("kernel-mirror-gate.py")
PORT = GATE.parents[1]


def module(table_json, worker=False):
    attrs = ('type="text/plain" data-gaius-worker-script' if worker else 'data-gaius-boot-module')
    return f'<script {attrs}="kernels/kernel-mirror.js">\n' \
           f'globalThis.__gaiusKernelSemantics = {table_json};\n</script>'


def portable(page, worker=None):
    return module(json.dumps(page)) + module(json.dumps(page if worker is None else worker), worker=True)


class KernelMirrorGateTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name)
        self.tables = {}
        for profile in sorted((PORT / "versions").glob("*.json")):
            profile_id = profile.stem
            table = PORT / "mc" / "profiles" / profile_id / "kernel-semantics.json"
            self.tables[profile_id] = json.loads(table.read_text(encoding="utf-8"))
        self.profile = next(key for key, table in self.tables.items() if table["kernels"]["mesher"]["enabled"])
        self.table = self.tables[self.profile]

    def write(self, name, content):
        path = self.directory / name
        path.write_text(content, encoding="utf-8")
        return path

    def run_gate(self, profile, *args):
        return subprocess.run([sys.executable, str(GATE), profile, *map(str, args)],
                              cwd=self.directory, capture_output=True, text=True, check=False)

    def check_failure(self, page, diagnostic):
        result = self.run_gate(self.profile, self.write("bad.html", page))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(diagnostic, result.stderr)

    def test_all_repository_profiles_with_and_without_named_jar_table(self):
        for profile, table in self.tables.items():
            with self.subTest(profile=profile):
                # Worker first mirrors the Wasm-only builder. Key order is immaterial.
                html = self.write("portable.html", module(json.dumps(table, sort_keys=True), worker=True)
                                  + module(json.dumps(table)))
                named = self.write("named.json", json.dumps(table, indent=2))
                for args, parity in (([], "skipped"), (["--named-jar-table", named], "exact")):
                    result = self.run_gate(profile, *args, html)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertIn(f"tables=2 namedJarParity={parity} profileContract=exact", result.stdout)

    def test_missing_duplicate_and_misplaced_scripts(self):
        text = json.dumps(self.table)
        page, worker = module(text), module(text, worker=True)
        cases = [
            ("", "missing page"),
            (page, "missing Worker"),
            (worker, "missing page"),
            (page + page, "duplicate page"),
            (page + worker + worker, "duplicate Worker"),
            (page + "<!--" + worker + "-->", "missing Worker"),
            (page + worker.replace('type="text/plain" ', ""), "inert text/plain"),
            (page + worker.replace("<script ", '<script src="elsewhere.js" '), "expected inline"),
            (page + worker.replace("</script>", ""), "unterminated script"),
            (page + worker + f"<script>globalThis.__gaiusKernelSemantics = {text};</script>", "outside page"),
        ]
        for html, diagnostic in cases:
            with self.subTest(diagnostic=diagnostic):
                self.check_failure(html, diagnostic)

    def test_malformed_and_duplicate_assignments(self):
        text = json.dumps(self.table)
        for bad, diagnostic in (
            (module('{"profile":}'), "malformed kernel table"),
            (module(text.replace('"enabled": true', '"enabled": true, "enabled": true', 1)), "duplicate JSON key"),
            (module(text.replace('"schemaVersion": 1', '"schemaVersion": NaN')), "invalid JSON constant"),
            (module(text).replace(";\n", "\n", 1), "semicolon"),
            (module(text).replace("</script>", f"globalThis.__gaiusKernelSemantics = {text};</script>"), "extra kernel table"),
        ):
            with self.subTest(diagnostic=diagnostic):
                self.check_failure(bad + module(text, worker=True), diagnostic)

    def test_strict_worker_contract(self):
        for path, value, diagnostic in (
            (("schemaVersion",), True, "expected schemaVersion 1"),
            (("profile",), "wrong-profile", "expected profile"),
            (("kernels", "ore", "enabled"), 0, "ore.enabled"),
            (("kernels", "ore", "reasons"), ["PROFILE_DEFAULT_OFF", "UNVERIFIED_LOCK"], "ore.reasons"),
            (("kernels", "mesher", "enabled"), False, "mesher.enabled"),
            (("kernels", "extra"), {}, "kernel inventory"),
        ):
            with self.subTest(path=path):
                worker = deepcopy(self.table)
                parent = worker
                for key in path[:-1]:
                    parent = parent[key]
                parent[path[-1]] = value
                self.check_failure(portable(self.table, worker), "Worker: " + diagnostic)

    def test_quarantined_mesher_cannot_be_enabled(self):
        for profile, table in self.tables.items():
            if not table["kernels"]["mesher"]["enabled"]:
                worker = deepcopy(table)
                worker["kernels"]["mesher"] = {"enabled": True, "reasons": []}
                result = self.run_gate(profile, self.write("quarantine.html", portable(table, worker)))
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn("Worker: mesher.enabled must be false", result.stderr)

    def test_new_profile_requires_nonblank_mesher_quarantine(self):
        # Run a copy with isolated metadata to exercise a profile absent from this checkout.
        scripts = self.directory / "scripts"
        versions = self.directory / "versions"
        scripts.mkdir()
        versions.mkdir()
        gate = scripts / GATE.name
        gate.write_bytes(GATE.read_bytes())
        profile = "future-profile"
        table = deepcopy(self.table)
        table["profile"] = profile
        table["kernels"]["mesher"] = {"enabled": False, "reasons": ["PROFILE_DEFAULT_OFF"]}
        html = self.write("future.html", portable(table))
        approval = {"enabled": {name: item["enabled"] for name, item in table["kernels"].items()}}
        for reason in (None, "  ", "Pending parity review"):
            with self.subTest(reason=reason):
                if reason is not None:
                    approval["quarantined"] = {"mesher": reason}
                (versions / f"{profile}.json").write_text(
                    json.dumps({"id": profile, "kernelMirror": approval}), encoding="utf-8")
                result = subprocess.run([sys.executable, str(gate), profile, str(html)],
                                        capture_output=True, text=True, check=False)
                if reason and reason.strip():
                    self.assertEqual(result.returncode, 0, result.stderr)
                else:
                    self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                    self.assertIn("quarantin", result.stderr)

    def test_wrong_named_jar_table_and_batch_exit_status(self):
        html = self.write("good.html", portable(self.table))
        named = self.write("named.json", json.dumps({**self.table, "profile": "wrong-profile"}))
        result = self.run_gate(self.profile, html, "--named-jar-table", named)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("named.json: expected profile", result.stderr)
        result = self.run_gate(self.profile, self.directory / "missing.html", html)
        self.assertEqual(result.returncode, 1)
        self.assertIn("missing.html", result.stderr)
        self.assertIn(f"PASS {html}", result.stdout)


if __name__ == "__main__":
    unittest.main()
