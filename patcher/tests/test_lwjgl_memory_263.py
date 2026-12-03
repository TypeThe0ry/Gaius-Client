"""Offline LWJGL overlay checks. Set GAIUS_LWJGL_263_LIBRARIES and GAIUS_MAVEN_REPOSITORY."""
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

ROOT = Path(__file__).resolve().parents[2]
RECIPE = Path('patcher/recipes/lwjgl-memory-263.py')
SCRIPTS = ROOT / 'port/scripts'
SRC = Path('port/overrides/libraries/lwjgl/src')
PACKAGE = Path('org/lwjgl/system')
BACKEND = PACKAGE / 'BrowserMemoryBackend.class'
LIBS = os.environ.get('GAIUS_LWJGL_263_LIBRARIES')
REPO = os.environ.get('GAIUS_MAVEN_REPOSITORY')
# javac 25, --release 21, fixed 26.3 browser backend (includes debug attributes).
BACKEND_SHA256 = 'c208a880588cb99a75d62f9dc3bf606f77e50ac17108057800e8443b01732469'


def run(*args, **kw):
    result = subprocess.run(args, text=True, capture_output=True, **kw)
    if result.returncode:
        raise AssertionError(f'{args[0]} exited {result.returncode}\n{result.stdout}{result.stderr}')
    return result.stdout


class GeneratorInputTest(unittest.TestCase):
    def test_wrong_pin_preserves_previous_result(self):
        with tempfile.TemporaryDirectory() as d:
            wrong, output = Path(d, 'wrong.jar'), Path(d, 'output.java')
            wrong.write_bytes(b'incorrect input')
            output.write_bytes(b'previous')
            result = subprocess.run([sys.executable, ROOT / RECIPE, wrong, output], capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b'wrong 26.3 LWJGL SHA-256', result.stderr)
            self.assertEqual(output.read_bytes(), b'previous')
            alias = Path(d, 'alias')
            os.link(wrong, alias)
            result = subprocess.run([sys.executable, ROOT / RECIPE, wrong, alias], capture_output=True)
            self.assertIn(b'output aliases the LWJGL input', result.stderr)
            self.assertEqual(wrong.read_bytes(), b'incorrect input')


@unittest.skipUnless(LIBS and REPO, 'requires local official libraries and Maven cache')
class BackendIntegrationTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.work = Path(temp.name)
        self.root = self.work / 'public tree'
        self.jar = Path(LIBS) / 'org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3.jar'
        self.joml = Path(LIBS) / 'org/joml/joml/1.10.9/joml-1.10.9.jar'
        self.teavm = [Path(REPO, 'org/teavm', a, '0.15.0', a + '-0.15.0.jar')
                      for a in ('teavm-jso', 'teavm-interop', 'teavm-platform', 'teavm-core', 'teavm-jso-apis')]
        self.common = self.work / 'common'
        (self.root / RECIPE.parent).mkdir(parents=True)
        for path in (RECIPE, RECIPE.with_suffix('.java.in'), Path('patcher/toolchain.lock')):
            shutil.copyfile(ROOT / path, self.root / path)
        # Exercise the default lookup under the detached root, including paths with spaces.
        lock = json.loads((self.root / 'patcher/toolchain.lock').read_bytes())['vineflower']
        tool = Path('port/work/tools') / lock['file']
        (self.root / tool.parent).mkdir(parents=True)
        shutil.copyfile(os.environ.get('GAIUS_VINEFLOWER_JAR') or ROOT / tool, self.root / tool)
        # Stage only publicly distributable source roots, detached from the project checkout.
        for variant in ('main', 'target-wasmgc'):
            shutil.copytree(ROOT / SRC / variant, self.root / SRC / variant)

    def stage(self, target):
        script = '''
set -eu -o pipefail
source "$1/version-profile.sh"
source <(sed -nE '/^(target_source_root|select_library_version_dir|javac_source_argfile|strip_long_path_prefix|javac_with_source_argfile|build_library_overlay)\\(\\) \\{$/,/^}$/p' "$1/build-overlays.sh")
build_library_overlay lwjgl "$2" "$root/port/overrides/libraries/lwjgl/src/main/java" "$3"
'''
        out = self.work / (target + '.jar')
        env = dict(os.environ, root=str(self.root), overlay_work=str(self.work / target),
                   version='26.3', teavm_target=target, teavm_version='0.15.0',
                   java_classpath_separator=os.pathsep, java_client_jar='', java_classlib_classes=str(self.common),
                   java_work_classpath=str(self.joml), java_maven_repository=REPO)
        env.pop('GAIUS_VINEFLOWER_JAR', None)
        run('bash', '-c', script, 'lwjgl-stage', SCRIPTS, self.jar, out, env=env)
        with ZipFile(out) as jar:
            return out, jar.read(str(BACKEND))

    def test_wrong_tool_preserves_previous_result(self):
        bad_tool = self.work / 'wrong.jar'
        bad_tool.write_bytes(b'incorrect input')
        previous = self.work / 'BrowserMemoryBackend.java'
        previous.write_bytes(b'previous')
        env = dict(os.environ, GAIUS_VINEFLOWER_JAR=str(bad_tool))
        result = subprocess.run([sys.executable, self.root / RECIPE, self.jar, previous], env=env,
                                capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b'wrong SHA-256 for locked Vineflower', result.stderr)
        self.assertEqual(previous.read_bytes(), b'previous')

    def test_public_abi_and_calls(self):
        js, data = self.stage('js')
        self.assertEqual(int.from_bytes(data[6:8], 'big'), 65)
        self.assertEqual(hashlib.sha256(data).hexdigest(), BACKEND_SHA256)
        asm = os.pathsep.join(str(Path(REPO, 'org/ow2/asm', a, '9.10.1', a + '-9.10.1.jar'))
                              for a in ('asm', 'asm-tree'))
        src = ROOT / 'port/tools/src/main/java/dev/gaius/tools'
        tools = self.work / 'tools'
        run('javac', '--release', '21', '-sourcepath', '', '-proc:none', '-cp', asm, '-d', tools,
            *(src / (a + '.java') for a in ('LwjglMemoryPatcher', 'NativeMethodFallbackPatcher',
                                              'MultiReleaseEntries', 'ArchivePaths')))
        # Match production order, so the native fallback sees the already-patched MemoryUtil.
        for step in ('LwjglMemoryPatcher', 'NativeMethodFallbackPatcher'):
            patched = self.work / step
            run('java', '-cp', str(tools) + os.pathsep + asm, 'dev.gaius.tools.' + step, js, patched)
            run('jar', '--update', '--file', js, '-C', patched, '.')
        base = self.root / SRC / 'main/java' / PACKAGE
        cp = os.pathsep.join(map(str, [self.jar, self.joml, *self.teavm]))
        run('javac', '--release', '21', '-sourcepath', '', '-proc:none', '-cp', cp, '-d', self.common,
            base / 'BrowserMemory.java', ROOT / 'patcher/tests/LwjglMemory263Probe.java')
        result = run('java', '-Xverify:all', '-cp', os.pathsep.join(map(str, [js, self.common, self.joml, *self.teavm])),
                     'org.lwjgl.system.LwjglMemory263Probe')
        self.assertIn('OK 112 concrete ABI methods', result)

    def test_wasmgc_sources_and_version_shadow(self):
        # A stale or private version-specific source must never enter the compiler argfile.
        shadow = self.root / SRC / 'versions/3.4.3/java' / BACKEND.with_suffix('.java')
        shadow.parent.mkdir(parents=True)
        shadow.write_text('intentional compile error if selected')
        src = ROOT / 'port/overrides/classlib/src/target-wasmgc/java/dev/gaius/browser'
        run('javac', '--release', '21', '-sourcepath', '', '-proc:none', '-cp', os.pathsep.join(map(str, self.teavm)),
            '-d', self.common, src / 'JsArrays.java', src / 'wasm/LinearMemory.java')
        _, wasm_class = self.stage('wasmgc')
        _, js_class = self.stage('js')
        self.assertEqual(hashlib.sha256(wasm_class).hexdigest(), BACKEND_SHA256)
        self.assertEqual(wasm_class, js_class)


if __name__ == '__main__':
    unittest.main()
