"""Offline collections recipe checks. Set GAIUS_COLLECTIONS_263_CACHE and GAIUS_MAVEN_REPOSITORY for javac."""
import hashlib
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


RECIPE = Path(__file__).resolve().parents[1] / 'recipes/collections-modern-263.py'
spec = importlib.util.spec_from_file_location('collections_modern_recipe', RECIPE)
recipe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recipe)

PACKAGE = Path('org/teavm/classlib/java/util')
NAMES = ('TCollectionsModernSupport.java', 'THashMap.java')


class SourceCacheTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.cache = Path(tmp.name) / 'cache'
        self.out = Path(tmp.name) / 'src'
        self.data = {name: (name + '\r\n').encode() for name in NAMES}
        self.pins = {k: {'path': (PACKAGE / k).as_posix(), 'bytes': len(v),
                         'sha256': hashlib.sha256(v).hexdigest()} for k, v in self.data.items()}
        self.enterContext(patch.object(recipe, 'source_pins', return_value=self.pins.values()))

    def fetch(self, responses):
        with patch.object(recipe, 'read_source', side_effect=responses) as get:
            recipe.stage_sources(self.cache)
            self.assertEqual([c.args[0] for c in get.call_args_list], list(self.pins.values()))

    def test_offline_replay_is_byte_exact(self):
        self.fetch(self.data.values())
        with patch.object(recipe, 'read_source', side_effect=AssertionError('network')):
            recipe.stage_sources(self.cache)
            for _ in range(2):
                recipe.stage_sources(self.cache, self.out)
            for name, data in self.data.items():
                self.assertEqual((self.out / PACKAGE / name).read_bytes(), data)

    def test_invalid_second_download_publishes_neither(self):
        first, second = self.data.values()
        for invalid in (second[:-1], second + b'x', bytes(len(second))):
            with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, 'mismatch'):
                self.fetch([first, invalid])
            self.assertFalse(self.cache.exists())

    def test_missing_or_corrupt_dependency_preserves_existing_output(self):
        self.fetch(self.data.values())
        dep = self.cache / self.pins['THashMap.java']['sha256']
        dest = self.out / PACKAGE / 'TCollectionsModernSupport.java'
        dest.parent.mkdir(parents=True)
        dest.write_bytes(b'previous')
        with patch.object(recipe, 'read_source', side_effect=AssertionError('network')):
            dep.write_bytes(bytes(dep.stat().st_size))
            with self.assertRaisesRegex(ValueError, 'mismatch'):
                recipe.stage_sources(self.cache, self.out)
            dep.unlink()
            with self.assertRaisesRegex(ValueError, 'missing cached THashMap'):
                recipe.stage_sources(self.cache, self.out)
        self.assertEqual(dest.read_bytes(), b'previous')
        self.assertFalse(dest.with_name('THashMap.java').exists())


@unittest.skipUnless(os.getenv('GAIUS_COLLECTIONS_263_CACHE') and os.getenv('GAIUS_MAVEN_REPOSITORY'),
                     'requires provisioned source cache, local TeaVM 0.15.0 and release javac')
class CompileTest(unittest.TestCase):
    def test_release_class_bytes(self):
        tea = Path(os.environ['GAIUS_MAVEN_REPOSITORY']) / 'org/teavm'
        jars = [tea / a / '0.15.0' / (a + '-0.15.0.jar') for a in ('teavm-classlib', 'teavm-interop', 'teavm-core')]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run([sys.executable, '-IB', RECIPE, '--cache', os.environ['GAIUS_COLLECTIONS_263_CACHE'],
                            '--out', root / 'src'], check=True)
            subprocess.run(['javac', '--release', '21', '-proc:none', '-sourcepath', '', '-cp',
                            os.pathsep.join(map(str, jars)), '-d', root / 'classes',
                            *(root / 'src' / PACKAGE / name for name in NAMES)], check=True)
            # Fresh build of the fixed 26.3 sources using release javac, including LineNumberTable.
            expected = {'TCollectionsModernSupport': '866a4bfb978cef97b8c0dcdf44f0da329440c00a5843dc5917af7a3d649ae6db',
                        'THashMap$TreeEntry': '7ddf88fb1a4fe214bb9f9e3248293e845233d34b1f6aa4e2c008b414f6504094'}
            for name, digest in expected.items():
                data = (root / 'classes' / PACKAGE / (name + '.class')).read_bytes()
                self.assertEqual(hashlib.sha256(data).hexdigest(), digest, name)


if __name__ == '__main__':
    unittest.main()
