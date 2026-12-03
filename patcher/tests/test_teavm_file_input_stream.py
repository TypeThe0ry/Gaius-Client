"""Offline stream recipe checks. Set GAIUS_MAVEN_REPOSITORY and GAIUS_VINEFLOWER_JAR.

The repository must include the 0.15.0 classlib sources classifier alongside the
locked binary artifacts. The compiler uses the exported BrowserFilePersistence.
"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

PATCHER = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(PATCHER / 'tools'))
from make_source_patches import apply_script

PACKAGE = 'org/teavm/classlib/java/io'
BROWSER = PATCHER.parent / 'port/overrides/classlib/src/main/java/dev/gaius/browser'
SOURCE_SHA = 'e3a36f2a8cbd8cc0b1b8614f845b8e4923507311006d38ca6e9681ce04632df3'
ACCESSOR = 'Lorg/teavm/runtime/fs/VirtualFileAccessor;'


def check_jar(test, path, size, digest):
    raw = path.read_bytes()
    test.assertEqual(len(raw), size, str(path))
    test.assertEqual(hashlib.sha256(raw).hexdigest(), digest, str(path))
    return path


def check_stream(test, name, recipe, vineflower_sha, tip_sha, probe_body, descriptors):
    """Compare one independently reconstructed stream with the published ABI and byte pins."""
    if not (os.environ.get('GAIUS_MAVEN_REPOSITORY') and os.environ.get('GAIUS_VINEFLOWER_JAR')):
        test.skipTest('set GAIUS_MAVEN_REPOSITORY and GAIUS_VINEFLOWER_JAR for the offline probe')
    repo = Path(os.environ['GAIUS_MAVEN_REPOSITORY']).resolve()
    lock = json.loads((PATCHER / 'toolchain.lock').read_bytes())
    test.assertEqual(lock['teavm']['version'], '0.15.0')
    jars = {}
    for pin in lock['teavm']['artifacts']:
        path = repo / pin['path']
        artifact = path.parents[1].name
        if (artifact in {'teavm-classlib', 'teavm-core', 'teavm-interop', 'teavm-jso', 'teavm-jso-apis',
                         'teavm-platform'} and path.name == f'{artifact}-0.15.0.jar'):
            jars[artifact] = check_jar(test, path, pin['bytes'], pin['sha256'])
    classlib = jars['teavm-classlib']
    sources = check_jar(test, classlib.with_name(classlib.stem + '-sources.jar'), 1793455, SOURCE_SHA)
    vf_pin = lock['vineflower']
    vf = check_jar(test, Path(os.environ['GAIUS_VINEFLOWER_JAR']).resolve(), vf_pin['bytes'], vf_pin['sha256'])
    with tempfile.TemporaryDirectory(prefix='gaius-file-stream-') as tmp:
        work = Path(tmp)
        with ZipFile(classlib) as binary, ZipFile(sources) as source:
            cls = work / (name + '.class')
            cls.write_bytes(binary.read(f'{PACKAGE}/{name}.class'))
            base = source.read(f'{PACKAGE}/{name}.java').decode('utf-8')
        decompiled = work / 'decompiled'
        decompiled.mkdir()
        subprocess.run(['java', '-Dfile.encoding=UTF-8', '-jar', vf, '-ind=    ', '-log=WARN', cls, decompiled],
                       cwd=work, check=True)
        vf_source = (decompiled / (name + '.java')).read_text(encoding='utf-8')
        test.assertEqual(hashlib.sha256(vf_source.encode()).hexdigest(), vineflower_sha)

        patch = (PATCHER / 'recipes' / recipe).read_text(encoding='utf-8')
        with test.assertRaisesRegex(ValueError, 'base does not match'):
            apply_script(patch, base + '\n')
        with test.assertRaisesRegex(ValueError, 'result does not match'):
            apply_script(patch.replace('result ' + tip_sha, 'result ' + '0' * 64, 1), base)
        generated = work / 'overlay' / PACKAGE / (name + '.java')
        generated.parent.mkdir(parents=True)
        generated.write_bytes(apply_script(patch, base).encode('utf-8'))
        test.assertEqual(hashlib.sha256(generated.read_bytes()).hexdigest(), tip_sha)

        classes = work / 'classes'
        empty = work / 'empty-sourcepath'
        classes.mkdir()
        empty.mkdir()
        cp = os.pathsep.join(map(str, jars.values()))
        javac = ['javac', '--release', '21', '-encoding', 'UTF-8', '-proc:none', '-sourcepath', empty, '-d', classes]
        probe = work / 'Probe.java'
        probe.write_text(f'import {PACKAGE.replace("/", ".")}.{name};\n'
                         'import org.teavm.runtime.fs.VirtualFileAccessor;\n'
                         'class Probe {\n' + probe_body + '\n}\n', encoding='utf-8')
        original = subprocess.run([*javac, '-XDrawDiagnostics', '-cp', cp, probe], cwd=work,
                                  capture_output=True, text=True)
        test.assertEqual(original.returncode, 1, original.stderr)
        test.assertIn('compiler.err.cant.apply', original.stderr)
        test.assertIn(name, original.stderr)
        support = [BROWSER / f'{cls}.java' for cls in ('BrowserFilePersistence', 'HostLoop', 'JsArrays')]
        subprocess.run([*javac, '-cp', cp, generated, *support], cwd=work, check=True)
        subprocess.run([*javac, '-cp', str(classes) + os.pathsep + cp, probe], cwd=work, check=True)
        bytecode = subprocess.check_output(['javap', '-c', '-p', '-cp', classes, 'Probe'], cwd=work, text=True)
        for desc in descriptors:
            test.assertIn(f'{PACKAGE}/{name}."<init>":{desc}', bytecode)


class FileInputStreamTest(unittest.TestCase):
    def test_public_source_and_constructor(self):
        # Expected SHA-256 of the reconstructed source for the 26.3 release.
        check_stream(self, 'TFileInputStream', 'teavm-file-input-stream.gpatch',
                     'cb78a505dd8a4ccbf7b63893065d92791f55b507cbe28b7ca0e0c47717718759',
                     'd4fae1f782d71cd1d3243598931e0f014bc3609961f1bff35e4f7c961b8929aa',
                     '    static TFileInputStream open(String path, VirtualFileAccessor accessor) {\n'
                     '        return new TFileInputStream(path, accessor);\n    }',
                     [f'(Ljava/lang/String;{ACCESSOR})V'])


if __name__ == '__main__':
    unittest.main()
