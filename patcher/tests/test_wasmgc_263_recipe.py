"""Focused 26.3 release contract tests. No launcher files, network or TeaVM build."""
import base64
import gzip
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('wasmgc263', ROOT / 'patcher/recipes/wasmgc-26.3.py')
recipe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recipe)


def put(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(data, dict):
        data = json.dumps(data)
    path.write_bytes(data.encode() if isinstance(data, str) else data)
    return path


def sha(data):
    return hashlib.sha256(data).hexdigest()


@unittest.skipUnless(os.name == 'posix' and shutil.which('bash') and shutil.which('jq'), 'requires Bash and jq')
class DispatchTest(unittest.TestCase):
    def test_locked_263_dispatch_and_nested_hotpath(self):
        # Use the existing suite's pinned and hostile-PATH synthetic toolchain.
        helper = importlib.util.spec_from_file_location('locked_fixture', Path(__file__).with_name('test_locked_wasm.py'))
        fixtures = importlib.util.module_from_spec(helper)
        helper.loader.exec_module(fixtures)
        fixture = fixtures.LockedWasmTest()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        fixture.script('port/scripts/build-version-release.sh', 'exit 91')
        shutil.copy2(ROOT / 'port/scripts/run-python.sh', fixture.root / 'port/scripts')
        put(fixture.root / 'patcher/recipes/wasmgc-26.3.py', '''
import os, subprocess, sys
# A native child may not transport Bash functions; hotpath must recreate its driver.
env = {k: v for k, v in os.environ.items() if not k.startswith('BASH_FUNC_')}
subprocess.run([sys.argv[1], 'patcher/build-release-locked.sh', '26.3', '--hotpath-only'], env=env, check=True)
''')
        subprocess.run(['bash', 'patcher/build-release-locked.sh', '26.3'], env={**fixture.env, 'PYTHON': sys.executable},
                       cwd=fixture.root, check=True, capture_output=True)
        self.assertEqual((fixture.root / 'dist/gaius-hotpath.wasm').read_bytes(), b'linked')
        self.assertFalse((fixture.root / 'ambient-used').exists())


class RecipeTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix='wasmgc recipe ')
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.build = self.root / 'workspace'
        self.dist = self.root / 'release'
        self.overlay = self.build / 'wasmgc overlay'
        self.resources = self.build / 'prepared'
        self.packs = self.build / 'prepared dist'
        put(self.overlay / 'TEAVM_TARGET', 'wasmgc\n')
        for name in (recipe.GUAVA, recipe.NETTY):
            put(self.overlay / 'libraries' / name, 'original')
        put(self.overlay / 'client-named-26.3-gaius.jar', 'fixture')
        for prefix in ('generated-resources', 'server-worker/generated-resources'):
            put(self.resources / prefix / 'dev/gaius/browser/minecraft-resources.txt', 'fixture')
        self.font = put(self.resources / 'generated-resources/assets/minecraft/font/unifont.zip', 'synthetic')
        put(self.packs / 'vanilla-assets.pack.gz', 'fixture')
        put(self.root / 'relay-nodes.json', {'kind': 'gaius-relay-registry', 'protocolVersion': 1,
                                           'nodes': [{'id': 'fixture'}]})
        put(self.root / 'port/web/singleplayer/server-worker-bootstrap.js', 'fixture')
        tools = self.root / 'port/work/tools'
        for name in recipe.SHADERS:
            put(tools / 'shader' / name, 'fixture')
        env = dict(GAIUS_BUILD_ROOT=str(self.build), GAIUS_DIST_DIRECTORY=str(self.dist),
                   GAIUS_OVERLAY_DIRECTORY=str(self.overlay), GAIUS_WASMGC_RESOURCE_ROOT=str(self.resources),
                   GAIUS_WASMGC_RESOURCE_DIST=str(self.packs), GAIUS_JAVA_HOME=str(tools / 'jdk'),
                   GAIUS_MAVEN_REPOSITORY=str(tools / 'maven'), GAIUS_SHADER_TOOLCHAIN_PREBUILT=str(tools / 'shader'),
                   GAIUS_KERNEL_DIRECTORY='must-not-inherit', GAIUS_KERNELS_PREPARED='1', GAIUS_PREPARE_ONLY='true',
                   GAIUS_FEATURES_KERNEL='0')
        for mock in (patch.dict(os.environ, env), patch.object(recipe, 'ROOT', self.root),
                     patch.object(recipe, 'UNIFONT_SHA1', recipe.digest(self.font, 'sha1')),
                     patch.object(sys, 'path', list(sys.path)), patch.object(recipe, 'run', self.run_step),
                     patch.object(recipe, 'compat', self.compat)):
            mock.start()
            self.addCleanup(mock.stop)
        self.events = []
        self.fault = None

    def compat(self, overlay, *args):
        jar = overlay / 'libraries' / recipe.GUAVA
        self.assertEqual(jar.read_text(), 'original')
        put(jar, 'worker')
        self.events.append('compat')

    def run_step(self, *args, env):
        command = Path(args[1]).name
        role = env['GAIUS_TEAVM_ROLE']
        client = role == 'client'
        dist = Path(env['GAIUS_DIST_DIRECTORY'])
        report = Path(env['GAIUS_BUILD_ROOT']) / ('' if client else 'server-worker')
        module = dist / ('classes.wasm' if client else 'singleplayer-server.wasm')
        sidecar = Path(str(module) + '.build.json')
        # Synthetic valid wasm modules differing only in the custom section name.
        body = b'\0asm\x01\0\0\0\0\x02\x01' + (b'c' if client else b'w')
        opt = {'applied': True, 'version': '133', 'input': {'sha256': sha(b'input')},
               'output': {'sha256': sha(body)}}

        def identity():
            put(sidecar, {'profile': {'id': '26.3'}, 'source': {'sha256': sha(b'different' if
                self.fault == 'mixed' and not client else b'source')}, 'artifact': {'name': module.name,
                'bytes': module.stat().st_size, 'sha256': recipe.digest(module)}})

        if command == 'build-release-locked.sh':
            self.assertEqual(args[2:], ('26.3', '--hotpath-only'))
            self.events.append('hotpath')
        elif command == 'build-wasmgc.sh':
            self.assertEqual(args[2:], ('--skip-overlays', '--role', role, *(['--release'] if client else []), '26.3'))
            self.assertEqual(env['GAIUS_WASMGC_RESOURCE_ROOT'], self.resources.as_posix())
            self.assertEqual(env['GAIUS_WASMGC_RESOURCE_DIST'], self.packs.as_posix())
            self.assertEqual(env['GAIUS_KERNELS_PREPARED'], '0')
            self.assertEqual(env['GAIUS_SKIP_KERNELS'], '0')
            self.assertEqual(env['GAIUS_KERNELS_STRICT'], '1')
            self.assertEqual(env['GAIUS_FEATURES_KERNEL'], '1', role)
            self.assertNotIn('GAIUS_KERNEL_DIRECTORY', env)
            self.assertNotIn('GAIUS_PREPARE_ONLY', env)
            self.assertEqual(env['GAIUS_TEA_OPTIMIZATION_LEVEL'], 'ADVANCED')
            self.assertEqual(env['GAIUS_TEAVM_MAX_HEAP'], '24g')
            self.assertEqual(env['CARGO_NET_OFFLINE'], 'true')
            overlay = Path(env['GAIUS_OVERLAY_DIRECTORY'])
            self.assertEqual((overlay / 'libraries' / recipe.GUAVA).read_text(), 'original' if client else 'worker')
            self.assertEqual((overlay / 'client-named-26.3-gaius.jar').read_text(), 'fixture')
            put(overlay / 'client-named-26.3-gaius.jar', role)
            put(module, body if client else b'worker before Binaryen')
            level = 'SIMPLE' if self.fault == 'simple' and not client else 'ADVANCED'
            put(report / 'generated-pom.xml', f'<configuration><optimizationLevel>{level}</optimizationLevel></configuration>')
            put(report / 'wasm-build.json', {'role': role, 'target': 'wasmgc', 'release': client,
                'optimization': 'ADVANCED', 'assertionsRemoved': True, 'telemetryStripped': True,
                'wasmOpt': opt if client else None})
            if client:
                put(report / 'wasm-opt.json', {**opt, 'seconds': 1})
                put(report / 'symbols/classes.wasm.sha256', sha(b'wrong' if self.fault == 'symbols' else body))
            identity()
            self.events.append(role)
        elif command == 'wasm-opt-release.sh':
            self.assertFalse(client)
            self.assertEqual(module, args[2])
            opt['input']['sha256'] = recipe.digest(module)
            if self.fault == 'skip':
                opt['applied'] = False
            if self.fault == 'digest':
                opt['output']['sha256'] = sha(b'old')
            put(args[4], body)
            put(args[6], {**opt, 'seconds': 2})
            self.events.append('opt')
        elif command == 'wasm-outline-init.mjs':
            self.assertFalse(client)
            self.assertEqual(module, args[2])
            self.events.append('outline')
        elif command == 'wasm-symbols.mjs':
            self.assertFalse(client)
            self.assertEqual(args[2:3], ('split',))
            self.assertEqual(module, args[3])
            self.assertEqual(args[4], '--out')
            put(args[5], b'symbols')
            self.events.append('symbols')
        elif command == 'gaius_build_identity.py':
            if args[2] == 'write':
                self.assertFalse(client)
                updated = recipe.read(args[-1])['wasmOpt']
                self.assertNotIn('seconds', updated)
                self.assertEqual(updated['output']['sha256'], recipe.digest(module))
                identity()
            self.assertEqual(recipe.read(sidecar)['artifact']['sha256'], recipe.digest(module))
            self.events.append(args[2])
        elif command == 'wasm-check.mjs':
            self.assertEqual(args[-1], module)
            subprocess.run(['node', ROOT / 'port/tools/wasm/wasm-check.mjs', module], check=True, capture_output=True)
        elif command == 'wp9-candidate-artifacts.sh':
            self.assertEqual(args[2], 'kernels')
            self.assertEqual(env['CARGO_NET_OFFLINE'], 'true')
            self.events.append('features-kernels')
        elif command == 'stage-train.py':
            train = args[2]
            self.assertEqual(args[3:8], ('--profile', '26.3', '--js-role', 'missing', '--require-atlas-prebake'))
            self.assertFalse((train / 'dist/wasm-26.3-client/singleplayer-server.js').exists())
            self.assertNotIn('GAIUS_RUST_BUILD_PROVENANCE', env)
            staged = args[9]
            parts = []
            index = {}
            lines = (train / 'READY.txt').read_text().splitlines()
            self.assertEqual(len(lines), 2)
            for line in lines:
                profile, tag, path, checksum = line.split()
                artifact = train / path
                self.assertEqual(profile, '26.3')
                self.assertEqual(checksum, recipe.digest(artifact))
                raw = artifact.read_bytes() if self.fault != 'embedded' or tag == 'client' else b'stale'
                stored = gzip.compress(raw, mtime=0)
                index[artifact.name] = {'bytes': len(stored), 'sha256': sha(stored), 'gzip': True}
                parts.append(f'<script type="text/x-gaius-b64" data-gaius-asset="{artifact.name}" data-part="0">'
                             + base64.b64encode(stored).decode() + '</script>')
            html = put(staged / 'portable-26.3/Gaius-26.3.html', '<script>window.__gaiusFilePayloads='
                       + json.dumps(index) + ';</script>' + ''.join(parts))
            site = put(staged / 'site-26.3/index.html', 'site').parent
            put(staged / 'STAGED.txt', {'pending': [], 'profiles': [{'profile': profile, 'jsRole': 'missing',
                'jsFallbackIncluded': self.fault == 'js', 'mixedProvenance': False, 'portable': str(html), 'site': str(site)}]})
            self.events.append('stage')
        elif command == 'kernel-mirror-gate.py':
            self.assertEqual(args[2], '26.3')
            self.events.append('mirror')  # test routing, not real kernel parity
        else:
            self.fail(f'unexpected subprocess: {args}')

    def test_stages_wasm_roles_only(self):
        recipe.release('bash')
        self.assertEqual(self.events, ['hotpath', 'client', 'verify', 'compat', 'singleplayer-worker',
                                       'opt', 'outline', 'symbols', 'write', 'verify', 'features-kernels', 'stage', 'mirror'])
        self.assertEqual((self.overlay / 'libraries' / recipe.GUAVA).read_text(), 'original')
        self.assertEqual((self.overlay / 'client-named-26.3-gaius.jar').read_text(), 'fixture')
        self.assertTrue((self.dist / 'Gaius.html').is_file())
        self.assertTrue((self.build / 'pages-site/index.html').is_file())

    def test_resource_and_overlay_preflight(self):
        for path, data, error in ((self.font, b'invalid', 'unifont'), (self.packs / 'vanilla-assets.pack.gz', b'', 'empty'),
                                  (self.overlay / 'TEAVM_TARGET', b'js', 'wasmgc overlay')):
            with self.subTest(path=path):
                original = path.read_bytes()
                put(path, data)
                with self.assertRaisesRegex(ValueError, error):
                    recipe.preflight(self.build)
                put(path, original)
        put(self.packs / 'index.html', 'stale JS dist')
        with self.assertRaisesRegex(ValueError, 'prepare-only'):
            recipe.preflight(self.build)

    def test_empty_exported_relay_registry_is_packaged_without_synthesizing_nodes(self):
        raw = b'{"kind":"gaius-relay-registry","protocolVersion":1,"nodes":[]}\r\n'
        selected = put(self.root / 'explicit input.json', raw)
        with patch.dict(os.environ, GAIUS_RELAY_NODES_FILE=str(selected)):
            recipe.release('bash')
        client_registry, = self.build.glob('wasmgc-26.3-*/dist/wasm-26.3-client/relay-nodes.json')
        self.assertEqual(client_registry.read_bytes(), raw)
        self.assertTrue(json.loads((self.root / 'relay-nodes.json').read_bytes())['nodes'])
        self.assertIn('stage', self.events)

    def test_failure_never_publishes(self):
        for self.fault, error in [('simple', 'POM'), ('skip', 'optimizer'), ('digest', 'optimizer'),
                                  ('symbols', 'digest'), ('mixed', 'provenance'), ('js', 'receipt'),
                                  ('embedded', 'embedded module')]:
            with self.subTest(fault=self.fault), patch.dict(os.environ):
                with self.assertRaisesRegex(ValueError, error):
                    recipe.release('bash')
                self.assertFalse((self.dist / 'Gaius.html').exists())
                self.assertFalse((self.build / 'pages-site').exists())


class WorkerCompatTest(unittest.TestCase):
    def test_transformed_classes_execute(self):
        asm = os.environ.get('GAIUS_TEST_ASM_CLASSPATH')
        if not asm:
            jars = [Path('/usr/share/java') / (s + '.jar') for s in ('asm', 'asm-tree')]
            if not all(p.is_file() for p in jars):
                self.skipTest('set GAIUS_TEST_ASM_CLASSPATH to local ASM and ASM Tree')
            asm = os.pathsep.join(map(str, jars))
        if not all(shutil.which(t) for t in ('java', 'javac')):
            self.skipTest('requires a JDK')
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tools = work / 'tools'
            classes = work / 'classes'
            sources = ROOT / 'port/tools/src/main/java'
            subprocess.run(['javac', '-cp', asm, '-sourcepath', sources, '-d', tools,
                ROOT / 'patcher/recipes/WorkerOverlayCompat.java',
                sources / 'dev/gaius/tools/AbstractSpliteratorBrowserPatcher.java'], check=True)
            guava = put(work / 'Captured.java', '''
                import java.util.Spliterators.AbstractSpliterator;
                public class Captured extends AbstractSpliterator<Object> {
                    public Captured(String s, long n, int flags) { super(n + s.length(), flags | 4); }
                    public boolean tryAdvance(java.util.function.Consumer<? super Object> f) { return false; }
                }''')
            netty = put(work / 'AsciiString.java', '''
                package io.netty.util;
                public class AsciiString {
                    byte[] value = {0,0,(byte)0x80,(byte)0xff,0};
                    int arrayOffset() { return 1; }
                    public String toString(int a, int b) { return new String(value, 0, a + arrayOffset(), b-a); }
                }''')
            probe = put(work / 'Probe.java', '''
                public class Probe {
                    public static void main(String[] args) {
                        var s = new Captured("abc", 1L << 40, 16);
                        if (s.estimateSize() != (1L << 40) + 3 || s.characteristics() != 20) throw new AssertionError();
                        String text = new io.netty.util.AsciiString().toString(1, 3);
                        if (text.length() != 2 || text.charAt(0) != 128 || text.charAt(1) != 255) throw new AssertionError();
                    }
                }''')
            subprocess.run(['javac', '--release', '17', '-d', classes, guava, netty, probe], check=True)
            java = ['java', '-cp', str(tools) + os.pathsep + asm]
            for kind, name in [('guava', 'Captured.class'), ('netty', 'io/netty/util/AsciiString.class')]:
                jar = work / (kind + '.jar')
                with ZipFile(jar, 'w') as z:
                    z.write(classes / name, name)
                if kind == 'guava':
                    out = work / 'base-overlay'
                    subprocess.run([*java, 'dev.gaius.tools.AbstractSpliteratorBrowserPatcher', jar, out], check=True)
                    with ZipFile(jar, 'w') as z:
                        z.write(out / name, name)
                subprocess.run([*java, 'WorkerOverlayCompat', kind, jar, work / (kind + '-fixed.jar')], check=True)
            cp = os.pathsep.join(map(str, [work / 'guava-fixed.jar', work / 'netty-fixed.jar', classes]))
            subprocess.run(['java', '-Xverify:all', '-cp', cp, 'Probe'], check=True)


if __name__ == '__main__':
    unittest.main()
