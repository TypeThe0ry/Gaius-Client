"""Offline: set GAIUS_LOGUTILS_263_LIBRARIES to official/libraries. Integration uses
the sibling versions/26.3/26.3.json, or an explicit GAIUS_VERSION_METADATA path.
"""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
RECIPE = HERE.parent / 'recipes/BrowserLogUtils263.java'
SCRIPTS = HERE.parents[1] / 'port/scripts'
LIBS = os.environ.get('GAIUS_LOGUTILS_263_LIBRARIES')
JDK = os.environ.get('GAIUS_JAVA_HOME') or os.environ.get('JAVA_HOME')
JAVA = str(Path(JDK, 'bin/java')) if JDK else 'java'
JAVAC = str(Path(JDK, 'bin/javac')) if JDK else 'javac'


def logging_stage(script, root, work, overlay, metadata, version):
    # Run the real top-level logging call and its helpers, without starting Maven or TeaVM.
    stage = r'''
set -euo pipefail
source "$1"
source <(sed -nE '
  /^(target_source_root|extrefs_native_path|select_library_version_dir|build_library_overlay)\(\) \{$/,/^}$/p
  /^slf4j_path=/p
  /^mojang_logging_path=/,/^joml_path=/{ /^joml_path=/!p; }
' "$2")
'''
    env = dict(os.environ, root=str(root), work=str(work), overlay_work=str(overlay),
               version=version, teavm_target='wasmgc', GAIUS_VERSION_METADATA=str(metadata))
    if JDK:
        env['PATH'] = str(Path(JDK, 'bin')) + os.pathsep + env['PATH']
    return subprocess.run(['bash', '-c', stage, 'logging-stage', SCRIPTS / 'version-profile.sh', script],
                          cwd=root, env=env, text=True, capture_output=True)


@unittest.skipUnless(LIBS, 'requires the official 26.3 libraries (GAIUS_LOGUTILS_263_LIBRARIES)')
class BrowserLogUtils263Test(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.work = Path(temporary.name)
        # The public generator must work detached from git, the private overlay and its patches.
        self.root = self.work / 'public tree'
        recipes = self.root / 'patcher/recipes'
        recipes.mkdir(parents=True)
        self.recipe = Path(shutil.copy(RECIPE, recipes))
        self.log = Path(LIBS, 'com/mojang/logging/1.7.12/logging-1.7.12.jar').resolve()
        self.api = Path(LIBS, 'org/slf4j/slf4j-api/2.0.17/slf4j-api-2.0.17.jar').resolve()
        self.output = self.work / 'overlay.jar'

    def generate(self, log, api, out, check=True):
        return subprocess.run([JAVA, self.recipe, log, api, out], cwd=self.work, check=check,
                              capture_output=True, text=True)

    def test_pins_and_input_alias(self):
        self.output.write_bytes(b'previous result')
        for log, api in ((self.api, self.api), (self.log, self.log)):
            failed = self.generate(log, api, self.output, check=False)
            self.assertNotEqual(failed.returncode, 0)
            self.assertIn('wrong SHA-256:', failed.stderr)
            self.assertEqual(self.output.read_bytes(), b'previous result')
        # Exercise input protection on a disposable copy, not on the official cache.
        self.output.write_bytes(self.log.read_bytes())
        failed = self.generate(self.output, self.api, self.output, check=False)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn('aliases an input', failed.stderr)
        self.assertEqual(self.log.read_bytes(), self.output.read_bytes())

    def test_overlay_and_contract(self):
        self.generate(self.log, self.api, self.output)
        first = self.output.read_bytes()
        self.generate(self.log, self.api, self.output)
        self.assertEqual(self.output.read_bytes(), first)
        target = 'com/mojang/logging/LogUtils'
        with ZipFile(self.log) as base, ZipFile(self.output) as actual:
            self.assertCountEqual(actual.namelist(), base.namelist() + [target + '$GaiusMarker.class'])
            self.assertEqual([n for n in base.namelist() if actual.read(n) != base.read(n)], [target + '.class'])
            for suffix in ('.class', '$GaiusMarker.class'):
                data = actual.read(target + suffix)
                self.assertEqual(int.from_bytes(data[6:8], 'big'), 65)  # --release 21
                for banned in (b'java/lang/StackWalker', b'org/apache/logging/log4j'):
                    self.assertNotIn(banned, data)
        observed = self.probe(self.output)
        self.assertIn('OK: logger/defer/marker/serialization', observed)
        # Optional external oracle for a private checkout; never used by generate().
        if oracle := os.environ.get('GAIUS_LOGUTILS_ORACLE_CLASSES'):
            self.assertEqual(self.probe(oracle), observed)

    def probe(self, implementation):
        subprocess.run([JAVAC, '-proc:none', '--release', '21', '-cp', os.pathsep.join(map(str, (self.log, self.api))),
                        '-d', self.work, HERE / 'BrowserLogUtilsProbe.java'], check=True)
        cp = os.pathsep.join(map(str, (self.work, implementation, self.api)))
        return subprocess.run([JAVA, '-Xverify:all', '-ea', '-cp', cp, 'BrowserLogUtilsProbe'],
                              check=True, stdout=subprocess.PIPE, text=True).stdout

    def test_build_overlays_logging_stage(self):
        libs = Path(LIBS).resolve()
        metadata = Path(os.getenv('GAIUS_VERSION_METADATA', libs.parent / 'versions/26.3/26.3.json')).resolve()
        if not metadata.is_file():
            self.skipTest('requires official 26.3 version metadata: ' + str(metadata))
        inputs, overlays = self.work / 'inputs', self.work / 'overlays'
        for jar in (self.log, self.api):
            dest = inputs / 'libraries' / jar.relative_to(libs)
            dest.parent.mkdir(parents=True)
            shutil.copyfile(jar, dest)
        output = overlays / 'libraries' / self.log.relative_to(libs)

        def stage(version):
            return logging_stage(SCRIPTS / 'build-overlays.sh', self.root, inputs, overlays, metadata, version)

        result = stage('26.3')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.generate(self.log, self.api, self.output)
        expected = self.output.read_bytes()
        self.assertEqual(output.read_bytes(), expected)
        self.assertIn('OK: logger/defer/marker/serialization', self.probe(output))

        (inputs / 'libraries' / self.api.relative_to(libs)).write_bytes(b'wrong pin')
        failed = stage('26.3')
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn('wrong SHA-256:', failed.stderr)
        self.assertEqual(output.read_bytes(), expected)

        # The public fixture lacks the private LogUtils override. Earlier profiles
        # use the same pinned recipe in this checkout, so restore the valid input.
        shutil.copyfile(self.api, inputs / 'libraries' / self.api.relative_to(libs))
        legacy = stage('26.2')
        self.assertEqual(legacy.returncode, 0, legacy.stderr)
        self.assertEqual(output.read_bytes(), expected)


if __name__ == '__main__':
    unittest.main()
