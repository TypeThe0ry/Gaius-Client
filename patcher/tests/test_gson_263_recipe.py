"""Set GAIUS_GSON_263_JAR, GAIUS_VINEFLOWER_JAR and GAIUS_MAVEN_REPOSITORY for offline integration."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

PATCHER = Path(__file__).resolve().parents[1]
TESTS = PATCHER / 'tests'
GENERATOR = Path('recipes/gson-263.py')
GSON = os.environ.get('GAIUS_GSON_263_JAR')
VINEFLOWER = os.environ.get('GAIUS_VINEFLOWER_JAR')
MAVEN = os.environ.get('GAIUS_MAVEN_REPOSITORY')
INTERNAL = 'com/google/gson/internal/'
# Expected source bytes for the 26.3 release, including notices and javac line mapping.
SOURCES = {
    INTERNAL + 'UnsafeAllocator.java': 'b37c2e2bfbd02e207d01de63bd791cc48efc0849a2ee939216d45271c0ae7c7b',
    INTERNAL + 'sql/SqlTypesSupport.java': '92735edb6b279ab76e1503cb4a2bb4e7bb94cf8e3ebafe8b4a4b42b723cd196d',
}
MISSING = {'Class ' + name + ' was not found' for name in (
    'java.sql.Date', 'java.io.ObjectStreamClass', 'java.io.ObjectInputStream')}


def run(*args, status=0):
    result = subprocess.run(args, capture_output=True, text=True)
    if result.returncode != status:
        raise AssertionError(f'{args[0]} exited {result.returncode}:\n{result.stdout}{result.stderr}')
    return result


class GsonRecipeTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.work = Path(temp.name)
        self.source = self.work / 'public tree/patcher'
        for path in (GENERATOR, *(p.relative_to(PATCHER) for p in PATCHER.glob('recipes/gson-263-*.gpatch')),
                     Path('tools/make_source_patches.py'), Path('toolchain.lock')):
            dest = self.source / path
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(PATCHER / path, dest)
        self.out = self.work / 'generated sources'

    def generate(self, gson, vineflower, status=0):
        return run(sys.executable, '-IB', self.source / GENERATOR, '--gson', gson,
                   '--vineflower', vineflower, '--out', self.out, status=status)

    def test_wrong_gson(self):
        wrong = self.work / 'wrong.jar'
        wrong.write_bytes(b'wrong jar')
        self.assertIn('wrong SHA-256 for 26.3 Gson', self.generate(wrong, wrong, status=1).stderr)
        self.assertFalse(self.out.exists())

    @unittest.skipUnless(GSON and VINEFLOWER, 'requires locked Gson and Vineflower')
    def test_replay_and_reject_drift(self):
        self.assertIn('wrong SHA-256 for locked Vineflower', self.generate(GSON, GSON, status=1).stderr)
        self.generate(GSON, VINEFLOWER)
        self.generate(GSON, VINEFLOWER)
        self.assertEqual({p.relative_to(self.out).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
                          for p in self.out.rglob('*.java')}, SOURCES)
        existing = self.out / next(iter(SOURCES))
        existing.write_bytes(b'other work')
        self.assertIn('different contents', self.generate(GSON, VINEFLOWER, status=1).stderr)
        self.assertEqual(existing.read_bytes(), b'other work')
        shutil.rmtree(self.out)
        patch = self.source / 'recipes/gson-263-SqlTypesSupport.gpatch'
        patch.write_text(patch.read_text().replace('result ', 'result 0', 1))
        self.assertIn('result does not match', self.generate(GSON, VINEFLOWER, status=1).stderr)
        self.assertFalse(self.out.exists())

    @unittest.skipUnless(GSON and VINEFLOWER and MAVEN, 'requires local Gson, Vineflower and TeaVM cache')
    def test_public_overlay_and_wasmgc_link(self):
        self.generate(GSON, VINEFLOWER)
        patched = self.work / 'gson.jar'
        classes = self.work / 'classes'
        run('javac', '--release', '21', '-proc:none', '-cp', GSON, '-d', classes, *(self.out / p for p in SOURCES))
        shutil.copyfile(GSON, patched)
        run('jar', '--update', '--file', patched, '-C', classes, '.')
        # JDK jar normalizes the multi-release module descriptor even on an empty update.
        repacked = self.work / 'repacked.jar'
        empty = self.work / 'empty'
        empty.mkdir()
        shutil.copyfile(GSON, repacked)
        run('jar', '--update', '--file', repacked, '-C', empty, '.')
        with ZipFile(repacked) as original, ZipFile(patched) as overlay:
            self.assertEqual(set(original.namelist()), set(overlay.namelist()))
            changed = {p for p in original.namelist() if original.read(p) != overlay.read(p)}
            self.assertEqual(changed, {INTERNAL + name + '.class' for name in (
                'UnsafeAllocator', 'UnsafeAllocator$1', 'sql/SqlTypesSupport')})

        artifacts = json.loads((self.source / 'toolchain.lock').read_text())['mavenRepository']['artifacts']
        teavm = []
        for pin in artifacts:
            path = pin['path']
            if path.endswith('.jar') and path.startswith(('org/teavm/', 'joda-time/', 'com/jcraft/jzlib/')):
                jar = Path(MAVEN) / path
                self.assertEqual(hashlib.sha256(jar.read_bytes()).hexdigest(), pin['sha256'], path)
                teavm.append(str(jar))
        probe = self.work / 'probe'
        run('javac', '--release', '21', '-proc:none', '-cp', os.pathsep.join([GSON, *teavm]), '-d', probe,
            TESTS / 'Gson263Probe.java', TESTS / 'Gson263WasmLink.java')
        for stock, jar in ((True, GSON), (False, patched)):
            cp = os.pathsep.join([str(probe), str(jar), *teavm])
            jvm = run('java', '-Xverify:all', '-cp', cp, 'Gson263Probe').stdout.splitlines()
            self.assertEqual(jvm, ['sql=true factories=3', 'constructor=0', 'missing-constructor=allocated'] if stock
                             else ['sql=false factories=0', 'constructor=26', 'missing-constructor=rejected'])
            destination = self.work / ('baseline' if stock else 'modified')
            destination.mkdir()
            link = run('java', '-XX:ActiveProcessorCount=2', '-cp', cp, 'Gson263WasmLink', destination,
                       status=1 if stock else 0)
            if stock:
                self.assertEqual(set(link.stdout.splitlines()), MISSING)
            else:
                self.assertEqual(link.stdout.strip(), 'WasmGC link OK')
                self.assertEqual((destination / 'probe.wasm').read_bytes()[:8], b'\0asm\x01\0\0\0')


if __name__ == '__main__':
    unittest.main()
