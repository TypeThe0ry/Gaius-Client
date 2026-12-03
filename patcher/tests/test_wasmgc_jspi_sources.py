"""The JSPI cache is populated explicitly, then verified as a pair on every offline build."""
import hashlib
import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from urllib.error import HTTPError


RECIPE = Path(__file__).resolve().parents[1] / 'recipes/apply-teavm-classlib.py'
spec = importlib.util.spec_from_file_location('teavm_recipe', RECIPE)
recipe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recipe)


class JspiSources(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.cache, self.out = (Path(tmp.name) / p for p in ('cache', 'out'))
        self.files = {'lang/Thread.java': b'/* notice */\r\n', 'locks/Lock.java': b'line 1\n\nline 3\n'}
        self.pins = {k: {'path': k, 'bytes': len(v), 'sha256': hashlib.sha256(v).hexdigest()}
                     for k, v in self.files.items()}
        pins = patch.object(recipe, 'source_pins', return_value=self.pins.values())
        pins.start()
        self.addCleanup(pins.stop)

    def fetch(self):
        with patch.object(recipe, 'read_source', side_effect=list(self.files.values())) as get:
            recipe.jspi_sources(self.cache)
            self.assertEqual([c.args[0] for c in get.call_args_list], list(self.pins.values()))

    def test_offline_replay_preserves_bytes_without_fetch(self):
        self.fetch()
        with patch.object(recipe, 'read_source', side_effect=AssertionError):
            recipe.jspi_sources(self.cache)
            recipe.jspi_sources(self.cache, self.out)
        for name, data in self.files.items():
            self.assertEqual((self.out / name).read_bytes(), data)

    def test_missing_or_corrupt_second_source_preserves_outputs(self):
        self.fetch()
        second = self.cache / self.pins['locks/Lock.java']['sha256']
        existing = self.out / 'lang/Thread.java'
        existing.parent.mkdir(parents=True)
        existing.write_bytes(b'previous output')
        second.write_bytes(b'x' * second.stat().st_size)
        with patch.object(recipe, 'read_source', side_effect=AssertionError):
            with self.assertRaisesRegex(ValueError, 'mismatch'):
                recipe.jspi_sources(self.cache, self.out)
            second.unlink()
            with self.assertRaisesRegex(ValueError, 'missing'):
                recipe.jspi_sources(self.cache, self.out)
        self.assertEqual(existing.read_bytes(), b'previous output')
        self.assertFalse((self.out / 'locks/Lock.java').exists())

    def test_bad_download_does_not_populate_cache(self):
        with patch.object(recipe, 'read_source', side_effect=[b'/* notice */\r\n', b'bad']):
            with self.assertRaisesRegex(ValueError, 'mismatch'):
                recipe.jspi_sources(self.cache)
        self.assertFalse(self.cache.exists())

    def test_transient_gateway_error_retries_same_blob(self):
        error = HTTPError('https://example.invalid', 504, 'Gateway Timeout', {}, None)
        responses = [error, *self.files.values()]
        with patch.object(recipe, 'sleep') as delay, patch.object(recipe, 'read_source', side_effect=responses) as get:
            recipe.jspi_sources(self.cache)
        self.assertEqual(get.call_args_list[0].args[0], get.call_args_list[1].args[0])
        delay.assert_called_once_with(1)
        for name, data in self.files.items():
            self.assertEqual((self.cache / self.pins[name]['sha256']).read_bytes(), data)

    def test_persistent_gateway_error_leaves_cache_empty(self):
        error = HTTPError('https://example.invalid', 504, 'Gateway Timeout', {}, None)
        with patch.object(recipe, 'sleep'), patch.object(recipe, 'read_source', side_effect=error) as get:
            with self.assertRaises(HTTPError):
                recipe.jspi_sources(self.cache)
        self.assertEqual(get.call_count, 3)
        self.assertFalse(self.cache.exists())
