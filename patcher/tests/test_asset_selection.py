import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
FETCH = ROOT / "port/scripts/fetch-version.sh"
sys.path.insert(0, str(ROOT / "patcher/tools"))
from generate_asset_selection import SLOT, generate, serialize_selection


class AssetSelectionTest(unittest.TestCase):
    def test_offline_fetch_includes_the_release_language_objects(self):
        fetch = FETCH.read_text(encoding="utf-8")
        locales = re.search(r"^browser_locales=\(([a-z_ ]+)\)$", fetch, re.MULTILINE)
        self.assertIsNotNone(locales)
        builder = (ROOT / "port/scripts/build-teavm.sh").read_text(encoding="utf-8")
        extra = re.search(r"^gaius_extra_locales=\(([a-z_ ]+)\)$", builder, re.MULTILINE)
        self.assertIsNotNone(extra)
        self.assertEqual(locales[1].split(), ["zh_cn", "es_es", *extra[1].split()])
        self.assertIn('for locale in zh_cn es_es "${gaius_extra_locales[@]}"; do', builder)
        self.assertIn('"pack.mcmeta"', fetch)

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.profile = root / "profile.json"
        self.index = root / "index.json"
        self.lock = root / "lock.json"
        self.output = root / "metadata" / SLOT
        self.ui_sound = "minecraft/sounds/ui/stonecutter/cut2.ogg"
        self.objects = {self.ui_sound: {"hash": "2" * 40},
                        "minecraft/sounds/music/excluded.ogg": {"hash": "not selected"}}
        # Get the required baseline keys from the live plan, so the fixture carries no duplicate asset table.
        self.write_index()
        plan = json.loads(subprocess.check_output(["bash", str(FETCH), "--asset-selection-plan", self.index]))
        self.assertIn("pack.mcmeta", plan["exact"])
        self.objects.update({path: {"hash": "1" * 40} for path in plan["exact"] if path not in self.objects})
        self.write_index()
        self.expected = serialize_selection(plan)
        self.lock.write_text(json.dumps({SLOT: hashlib.sha256(self.expected).hexdigest()}))

    def write_index(self):
        self.index.write_text(json.dumps({"objects": self.objects}))
        official = {"assetIndexSha1": "0" * 40,
                    "assetIndexSha1Alternates": [hashlib.sha1(self.index.read_bytes()).hexdigest()]}
        self.profile.write_text(json.dumps({"id": "test", "official": official}))

    def run_generator(self):
        return generate(self.index, self.profile, self.output, self.lock)

    def test_exact_bytes_and_idempotent_install(self):
        profile, count, digest = self.run_generator()
        self.assertEqual((profile, count), ("test", len(self.objects) - 1))
        self.assertEqual(self.output.read_bytes(), self.expected)
        self.assertEqual(self.run_generator(), (profile, count, digest))
        self.assertEqual(list(self.output.parent.iterdir()), [self.output])

    def test_refuses_changed_selection_without_output(self):
        del self.objects[self.ui_sound]
        self.write_index()
        with self.assertRaisesRegex(ValueError, "generated asset selection SHA-256 mismatch"):
            self.run_generator()
        self.assertFalse(self.output.exists())

    def test_refuses_wrong_index_without_output(self):
        self.index.write_bytes(self.index.read_bytes() + b" ")
        with self.assertRaisesRegex(ValueError, "asset index SHA-1 mismatch"):
            self.run_generator()
        self.assertFalse(self.output.exists())

    def test_refuses_missing_exact_key_even_on_pinned_index(self):
        del self.objects["minecraft/sounds.json"]
        self.write_index()
        with self.assertRaisesRegex(ValueError, "lacks a required exact selection"):
            self.run_generator()
        self.assertFalse(self.output.exists())

    def test_refuses_conflicting_destination(self):
        self.output.parent.mkdir(parents=True)
        self.output.write_bytes(b"existing\n")
        with self.assertRaisesRegex(ValueError, "existing asset selection differs"):
            self.run_generator()
        self.assertEqual(self.output.read_bytes(), b"existing\n")
