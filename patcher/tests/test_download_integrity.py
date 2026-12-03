#!/usr/bin/env python3
"""Exercise download integrity paths without external requests or game builds."""

import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import io
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import tarfile
import tempfile
import threading
import unittest
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.request import build_opener


ROOT = Path(__file__).resolve().parents[2]


class DownloadIntegrity(unittest.TestCase):
    def setUp(self):
        self.work = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.bin = self.work / 'bin'
        self.bin.mkdir()
        self.env = {key: value for key, value in os.environ.items()
                    if not key.startswith('GAIUS_') and key not in ('BASH_ENV', 'NODE_OPTIONS')}
        self.stub('javac', 'echo javac 25.0.1')
        self.stub('java', 'exit 99')
        self.env.update(PATH=f'{self.bin}:{os.environ["PATH"]}', JAVA_HOME=str(self.work),
                        CALLS=str(self.work / 'calls'), FIXTURE=str(self.work))

    def run_fixture(self, *command):
        return subprocess.run(command, cwd=self.work, env=self.env, timeout=30,
                              capture_output=True, text=True)

    def copy(self, name):
        dest = self.work / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / name, dest)
        return dest

    def stub(self, name, body):
        target = self.bin / name
        target.write_text('#!/usr/bin/env bash\nset -euo pipefail\n' + body + '\n')
        target.chmod(0o755)

    def test_source_pins_cached_bytes_and_rejected_redirect(self):
        lock = self.copy('patcher/toolchain.lock')
        for name in ('patcher/recipes/apply-teavm-classlib.py', 'patcher/recipes/collections-modern-263.py',
                     'patcher/recipes/locked_source.py', 'patcher/tools/make_source_patches.py'):
            self.copy(name)
        module = runpy.run_path(str(self.work / 'patcher/recipes/locked_source.py'))
        pins = json.loads(lock.read_bytes())
        cache = self.work / 'cache'
        cache.mkdir()
        recipes = [('jspi', 'apply-teavm-classlib.py', 'jspi'),
                   ('collections263', 'collections-modern-263.py')]
        outputs = {}
        for group, *_ in recipes:
            for pin in pins['teavm']['sourceBlobs'][group]:
                body = f'// fixture for {pin["path"]}\n'.encode()
                digest = hashlib.sha256(body).hexdigest()
                pin.update(bytes=len(body), sha256=digest)
                (cache / digest).write_bytes(body)
                outputs[pin['path']] = body
        lock.write_text(json.dumps(pins))
        for group, recipe, *args in recipes:
            result = self.run_fixture('python3', '-IB', self.work / 'patcher/recipes' / recipe,
                                      *args, '--cache', cache, '--out', self.work / 'out')
            self.assertEqual(result.returncode, 0, result.stderr)
            for pin in pins['teavm']['sourceBlobs'][group]:
                self.assertEqual((self.work / 'out' / pin['path']).read_bytes(), outputs[pin['path']])
        hits = []

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                hits.append(self.path)
                self.send_response(302 if self.path == '/start' else 200)
                self.send_header('Location', '/second')
                self.end_headers()

            def log_message(self, *args):
                pass

        server = self.enterContext(HTTPServer(('127.0.0.1', 0), Handler))
        worker = threading.Thread(target=server.serve_forever)
        worker.start()
        self.addCleanup(worker.join)
        self.addCleanup(server.shutdown)
        with self.assertRaises(HTTPError) as raised:
            build_opener(module['RejectRedirects']()).open(
                f'http://127.0.0.1:{server.server_port}/start', timeout=5)
        with raised.exception as error:
            self.assertEqual(error.code, 302)
        self.assertEqual(hits, ['/start'])
        with patch.dict(module['read_source'].__globals__, {'build_opener': None}):
            with self.assertRaisesRegex(ValueError, 'invalid locked GitHub blob URL'):
                module['read_source']({'url': 'https://example.invalid/', 'path': 'fixture'}, 'test')
        pin = pins['teavm']['sourceBlobs']['collections263'][0]
        (cache / pin['sha256']).write_bytes(b'corrupt source')
        result = self.run_fixture('python3', '-IB', self.work / 'patcher/recipes/collections-modern-263.py',
                                  '--cache', cache, '--out', self.work / 'bad-out')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('SHA-256 mismatch', result.stderr)
        self.assertFalse((self.work / 'bad-out').exists())

    def test_rust_requires_opt_in_and_matching_lock(self):
        script = ROOT / 'patcher/selfbuild.sh'
        self.stub('python3', 'exit 94')  # Stop before relay/tool downloads on the old script.
        output = self.work / 'output'
        cmd = ('bash', script, '26.2', '--out', output)
        # Use separate siblings for the launcher and output.
        launcher = self.work / 'launcher'
        launcher.mkdir()
        result = self.run_fixture(*cmd, '--minecraft-dir', launcher)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn('Rust provisioning requires', result.stderr)
        self.assertFalse(output.exists())
        self.env.update(GAIUS_BUILD_OFFLINE='true', GAIUS_RUST_ONLINE='true')
        result = self.run_fixture(*cmd, '--provision')
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn('requires an already provisioned output', result.stderr)
        self.assertFalse(output.exists())
        fragment = script.read_text().split('rust=$(jq', 1)[1]
        fragment = fragment[fragment.index('    cargo_lock_sha='):fragment.index('    "${patcher[@]}" tools install')]
        self.copy('patcher/toolchain.lock')
        cargo_lock = self.copy('port/native/Cargo.lock')
        provision = self.work / 'patcher/recipes/provision-rust.sh'
        provision.parent.mkdir()
        provision.write_text('printf "provision-rust %s\\n" "$*" >> "$CALLS"\n')
        self.stub('cargo', 'printf "cargo %s\\n" "$*" >> "$CALLS"')
        cmd = ('bash', '-ec', 'source "$1"; root=$PWD; lock=patcher/toolchain.lock; output=$PWD/output\n' + fragment,
               'rust-fixture', ROOT / 'port/scripts/version-profile.sh')
        result = self.run_fixture(*cmd)
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = Path(self.env['CALLS']).read_text().splitlines()
        self.assertEqual(calls[0], f'provision-rust {self.work}/output')
        self.assertTrue(calls[1].startswith('cargo fetch --locked '), calls)
        cargo_lock.write_bytes(cargo_lock.read_bytes() + b'\n')
        result = self.run_fixture(*cmd)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn('Cargo.lock SHA-256 mismatch', result.stderr)
        self.assertEqual(Path(self.env['CALLS']).read_text().splitlines(), calls)

    def test_rustup_installs_only_from_the_verified_local_mirror(self):
        recipe = self.copy('patcher/recipes/provision-rust.sh')
        lock = self.copy('patcher/toolchain.lock')
        pins = json.loads(lock.read_bytes())
        artifacts = pins['wasm']['kernel']['rustupLinuxX64']
        responses = self.work / 'responses'
        responses.mkdir()
        for role, pin in artifacts.items():
            name = pin['url'].rsplit('/', 1)[1]
            if role == 'manifest':
                body = f'xz_url = "{artifacts["rustc"]["url"]}"\n'.encode()
            else:
                body = f'{role} fixture\n'.encode()
            (responses / name).write_bytes(body)
            pin.update(bytes=len(body), sha256=hashlib.sha256(body).hexdigest())
        lock.write_text(json.dumps(pins))
        self.stub('curl', '''url=${!#}
[[ " $* " == *' --max-redirs 0 '* ]]
printf '%s\n' "$url" >> "$CALLS"
while [[ "$1" != --output ]]; do shift; done
cp "$FIXTURE/responses/${url##*/}" "$2"''')
        self.stub('rustup', '''[[ $RUSTUP_DIST_SERVER == file://* && $RUSTUP_UPDATE_ROOT == "$RUSTUP_DIST_SERVER" ]]
cd "${RUSTUP_DIST_SERVER#file://}/dist"
sha256sum -c channel-rust-*.toml.sha256
grep -F "$RUSTUP_DIST_SERVER/dist/" channel-rust-*.toml
! grep -q 'https://' channel-rust-*.toml
printf 'rustup %s\n' "$*" >> "$CALLS"''')
        output = self.work / 'output'
        output.mkdir()
        result = self.run_fixture('bash', recipe, output)
        self.assertEqual(result.returncode, 0, result.stderr)
        calls_file = Path(self.env['CALLS'])
        calls = calls_file.read_text().splitlines()
        self.assertEqual(calls[:5], [a['url'] for a in artifacts.values()])
        self.assertIn('--no-self-update', calls[5])
        self.assertEqual(list(output.iterdir()), [])
        calls_file.unlink()
        bad = responses / artifacts['cargo']['url'].rsplit('/', 1)[1]
        old = bad.read_bytes()
        bad.write_bytes(b'X' + old[1:])
        result = self.run_fixture('bash', recipe, output)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn('FAILED', result.stdout)
        self.assertEqual(calls_file.read_text().splitlines(), calls[:3])
        self.assertEqual(list(output.iterdir()), [])

    def test_maven_locked_download_cache_and_offline_policy(self):
        wrapper = self.copy('port/mvnw')
        self.copy('port/config.json')
        self.copy('port/scripts/version-profile.sh')
        for profile in (ROOT / 'port/versions').glob('*.json'):
            self.copy(str(profile.relative_to(ROOT)))
        version = json.loads((self.work / 'port/config.json').read_bytes())['mavenVersion']
        name = f'apache-maven-{version}'
        lock = self.copy('patcher/toolchain.lock')
        original = json.loads(lock.read_bytes())
        with tarfile.open(self.work / 'response', 'w:gz') as tar:
            body = b'#!/bin/sh\nprintf "fixture Maven: %s\\n" "$*"\n'
            file = tarfile.TarInfo(f'{name}/bin/mvn')
            file.size, file.mode = len(body), 0o755
            tar.addfile(file, io.BytesIO(body))
        archive_bytes = (self.work / 'response').read_bytes()
        original['maven'].update(sha256=hashlib.sha256(archive_bytes).hexdigest(), bytes=len(archive_bytes))
        lock.write_text(json.dumps(original))
        self.stub('curl', '''printf '%s\\n' "$*" >> "$CALLS"
[[ $1 = --disable && " $* " = *" --proto =https "* && " $* " = *" --max-redirs 0 "* ]] || exit 90
[[ $MODE != redirect ]] || exit 47
while [[ $1 != --output ]]; do shift; done
cp "$FIXTURE/response" "$2"''')
        tools = self.work / 'port/work/tools'
        archive = tools / f'{name}-bin.tar.gz'
        self.env.update(MODE='good', GAIUS_BUILD_OFFLINE='true')
        result = self.run_fixture('bash', wrapper, '-v')
        self.assertIn('Missing offline Maven toolchain', result.stderr)
        self.assertFalse(Path(self.env['CALLS']).exists())
        self.env.pop('GAIUS_BUILD_OFFLINE')
        self.env['MODE'] = 'redirect'
        result = self.run_fixture('bash', wrapper, '-v')
        self.assertEqual(result.returncode, 47, result.stderr)
        self.assertFalse(archive.exists())
        self.env['MODE'] = 'good'
        (self.work / 'response').write_bytes(b'bad')
        result = self.run_fixture('bash', wrapper, '-v')
        self.assertIn('Apache Maven SHA-256 mismatch', result.stderr)
        self.assertFalse(archive.exists())
        self.assertEqual(list(tools.glob('.maven-download.*')), [])
        (self.work / 'response').write_bytes(archive_bytes)
        result = self.run_fixture('bash', wrapper, '-v')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), 'fixture Maven: -v')
        self.assertEqual(archive.read_bytes(), archive_bytes)
        shutil.rmtree(tools / name)
        archive.write_bytes(b'bad cached archive')
        result = self.run_fixture('bash', wrapper, '-v')
        self.assertIn('Apache Maven SHA-256 mismatch', result.stderr)
        calls = Path(self.env['CALLS']).read_text().splitlines()
        self.assertEqual(len(calls), 3)
        self.assertTrue(all(line.endswith(original['maven']['url']) for line in calls), calls)

    def test_fetch_version_verifies_bytes_before_publishing_metadata(self):
        script = self.copy('port/scripts/fetch-version.sh')
        self.copy('port/scripts/version-profile.sh')
        self.copy('port/config.json')
        profile = json.loads((ROOT / 'port/config.json').read_bytes())['versionProfile']
        version = json.loads(self.copy('port/' + profile).read_bytes())['id']
        self.stub('curl', '''url=${!#}
case "$url" in
  */version_manifest_v2.json)
    jq --arg url "${url%/*}/fixture-metadata" '.versions |= map(. + {url: $url})' "$FIXTURE/manifest" ;;
  */fixture-metadata)
    while [[ $1 != -o ]]; do shift; done
    cp "$FIXTURE/response" "$2" ;;
  *) exit 93 ;;
esac''')
        body = b'{"downloads": {"client": {"url": "", "sha1": ""}}}\n'
        (self.work / 'response').write_bytes(body)
        metadata = self.work / 'port/work' / version / 'version.json'
        metadata.parent.mkdir(parents=True)
        metadata.write_bytes(b'previous version metadata')
        entry = {'id': version}
        digest = hashlib.sha1(body).hexdigest()
        for entries, message in (([entry], 'invalid manifest entry'),
                                 ([dict(entry, sha1=digest)] * 2, 'duplicate or invalid manifest entry'),
                                 ([dict(entry, sha1=hashlib.sha1(body.strip()).hexdigest())], 'SHA-1 mismatch')):
            (self.work / 'manifest').write_text(json.dumps({'versions': entries}))
            result = self.run_fixture('bash', script)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(message, result.stderr)
            self.assertEqual(metadata.read_bytes(), b'previous version metadata')
        (self.work / 'manifest').write_text(json.dumps({'versions': [dict(entry, sha1=digest)]}))
        result = self.run_fixture('bash', script)
        self.assertIn('Fetching Minecraft', result.stdout)
        self.assertEqual(metadata.read_bytes(), body)
        self.assertEqual(list(metadata.parent.glob('.version.json.*')), [])

    def test_remote_profile_verifies_response_bytes_instead_of_json_value(self):
        version = '26.2'
        profile = json.loads((ROOT / f'port/versions/{version}.json').read_bytes())
        official = profile['official']
        body = (json.dumps({'id': version, 'type': profile['releaseType'], 'releaseTime': official['releaseTime'],
                            'downloads': {'client': {'sha1': official['clientSha1']},
                                          'server': {'sha1': official['serverSha1']}},
                            'assetIndex': {'id': official['assetIndexId'], 'sha1': official['assetIndexSha1']},
                            'javaVersion': {'majorVersion': profile['javaVersion']}}, indent=2) + '\n').encode()
        (self.work / 'response').write_bytes(body)
        preload = self.work / 'mock.cjs'
        preload.write_text('''const fs = require('node:fs');
const dir = process.env.FIXTURE;
global.fetch = async function (url, options) {
  if (options.redirect !== 'error') throw Error('redirect policy missing');
  const target = String(url);
  if (target.endsWith('/version_manifest_v2.json')) {
    const manifest = JSON.parse(fs.readFileSync(dir + '/manifest'));
    for (const entry of manifest.versions) entry.url = new URL('fixture-metadata', target).href;
    return Response.json(manifest);
  }
  if (target.endsWith('/fixture-metadata')) return new Response(fs.readFileSync(dir + '/response'));
  throw Error('unexpected test request');
};
''')
        entry = {'id': version, 'type': profile['releaseType']}
        for digest, expected in [(None, 'manifest SHA-1'), (hashlib.sha1(body.strip()).hexdigest(), 'metadata SHA-1'),
                                 (hashlib.sha1(body).hexdigest(), None)]:
            (self.work / 'manifest').write_text(json.dumps({'versions': [dict(entry, sha1=digest)]}))
            result = self.run_fixture('node', '--require', preload, ROOT / 'port/scripts/check-version-profile.mjs',
                                      '--profile', version, '--remote')
            if expected:
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(expected, result.stderr)
            else:
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertTrue(json.loads(result.stdout)['checkedRemoteMetadata'])


if __name__ == '__main__':
    unittest.main()
