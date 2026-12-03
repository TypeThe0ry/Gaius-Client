#!/usr/bin/env python3

import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
NAMES = ("light", "mesher", "noise", "worldgen")
VARIANTS = ("baseline", "simd")


def fixture(directory, features=False):
    directory.mkdir(parents=True)
    manifest = {"schema": 1, "kernels": {}}
    for name in NAMES:
        kinds = ["example"]
        if features and name == "worldgen":
            kinds += ["features", "load_features", "placement"]
        variants = {}
        for variant in VARIANTS:
            filename = f"{name}.{variant}.wasm"
            data = f"{features}:{filename}".encode()
            (directory / filename).write_bytes(data)
            variants[variant] = {"file": filename, "bytes": len(data),
                                 "sha256": hashlib.sha256(data).hexdigest()}
        manifest["kernels"][name] = {"kinds": kinds, "variants": variants}
    if features:
        # Only the kernels segment can come from the FEATURES manifest.
        manifest["scripts"] = ["do-not-install.js"]
        (directory / "extra.wasm").write_bytes(b"not a variant")
    else:
        manifest["scripts"] = ["keep.js"]
        manifest["metadata"] = {"retain": True}
        (directory / "keep.js").write_bytes(b"original script")
    (directory / "kernels.json").write_text(json.dumps(manifest), encoding="utf-8")
    return manifest


class FeaturesKernelOverlayTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.train = self.root / "train"
        self.client = self.train / "dist/wasm-26.3-client/kernels"
        self.features = self.root / "features"
        self.default_manifest = fixture(self.client)
        self.features_manifest = fixture(self.features, features=True)
        self.before = self.snapshot()

    def snapshot(self):
        return {path.name: path.read_bytes() for path in self.client.iterdir()}

    def run_overlay(self, source):
        return subprocess.run([sys.executable, HERE / "overlay-features-kernels.py", source, self.client],
                              text=True, capture_output=True)

    def test_candidate_builds_separately_and_overlays_only_eight_variants(self):
        # A stand-in for the native build, so the wrapper can run without Cargo
        # or game artifacts. It fails if pointed at an existing kernel dist.
        scripts = self.root / "scripts"
        scripts.mkdir()
        for filename in ("wp9-candidate-artifacts.sh", "overlay-features-kernels.py"):
            shutil.copyfile(HERE / filename, scripts / filename)
        native = self.root / "native"
        native.mkdir()
        (native / "build-wasm-variants.sh").write_text('''set -eu
[[ $# == 3 && $1 == --features-kernel && $2 == --out ]]
[[ "$3" == "$PWD/train/kernels-features-out" ]]
[[ -z $(ls -A -- "$3") ]]
cp -- features/* "$3/"
''', encoding="utf-8")
        subprocess.run(["bash", scripts / "wp9-candidate-artifacts.sh", "kernels", self.train],
                       cwd=self.root, check=True, capture_output=True, text=True)
        self.assertEqual(self.snapshot().keys(), self.before.keys())
        self.assertEqual((self.client / "keep.js").read_bytes(), self.before["keep.js"])
        for name in NAMES:
            for variant in VARIANTS:
                filename = f"{name}.{variant}.wasm"
                self.assertEqual((self.client / filename).read_bytes(), (self.features / filename).read_bytes())
        manifest = json.loads((self.client / "kernels.json").read_text(encoding="utf-8"))
        self.assertEqual(manifest, {**self.default_manifest, "kernels": self.features_manifest["kernels"]})

    def test_invalid_last_variant_does_not_write_any_destination_file(self):
        last = self.features / "worldgen.simd.wasm"
        last.write_bytes(b"x" * last.stat().st_size)
        result = self.run_overlay(self.features)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("size or SHA-256 mismatch", result.stderr)
        self.assertEqual(self.snapshot(), self.before)

    def test_missing_variant_does_not_write_any_destination_file(self):
        (self.features / "worldgen.simd.wasm").unlink()
        result = self.run_overlay(self.features)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not a regular kernel file", result.stderr)
        self.assertEqual(self.snapshot(), self.before)

    def test_in_place_overlay_is_rejected(self):
        result = self.run_overlay(self.client)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("must be different", result.stderr)
        self.assertEqual(self.snapshot(), self.before)


if __name__ == "__main__":
    unittest.main()
