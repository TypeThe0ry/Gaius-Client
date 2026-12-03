#!/usr/bin/env python3
"""Generate and verify build metadata in a user's local work directory."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = 'port/native/kernel-mirror.toml'
LOCK = 'patcher/local-metadata.lock'
PROFILE_FILES = ('kernel-mirror.lock', 'patch-manifest.js.json', 'patch-manifest.wasmgc.json',
                 'spi.fingerprint', 'usage.lock')


def digest(path, algorithm='sha256'):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, algorithm).hexdigest()


def require_pin(path, expected, algorithm='sha256'):
    if not expected or digest(path, algorithm) != expected:
        raise ValueError(f'{algorithm.upper()} mismatch: {path}')


def profiles(root):
    return {file.stem: json.loads(file.read_bytes()) for file in sorted((root / 'port/versions').glob('*.json'))}


def profile_slots(profile):
    return [f'port/mc/profiles/{profile}/{name}' for name in PROFILE_FILES]


def payload(scratch, out, slots, pins):
    # Validate the entire batch before installing any outputs. Existing differing data
    # belongs to another build and must never be silently overwritten.
    for slot in slots:
        require_pin(scratch / slot, pins[slot])
        target = out / slot
        if not target.resolve().is_relative_to(out):
            raise ValueError(f'metadata target escapes its directory: {target}')
        if target.exists() or target.is_symlink():
            if target.is_symlink():
                raise ValueError(f'refusing local metadata symlink: {target}')
            require_pin(target, pins[slot])
    for slot in slots:
        target = out / slot
        target.parent.mkdir(parents=True, exist_ok=True)
        if not target.resolve().is_relative_to(out):
            raise ValueError(f'metadata target escapes its directory: {target}')
        try:
            os.link(scratch / slot, target)
        except FileExistsError:
            if target.is_symlink():
                raise ValueError(f'refusing local metadata symlink: {target}') from None
            require_pin(target, pins[slot])
        print(f'METADATA_OK {pins[slot]} {slot}', flush=True)


def check_inputs(work, selected):
    for version, profile in selected.items():
        official = profile['official']
        folder = work / version
        require_pin(folder / 'client-original.jar', official['clientSha1'], 'sha1')
        if mapping := official['clientMappingsSha1']:
            require_pin(folder / 'client-mappings.txt', mapping, 'sha1')


def run(root, *command):
    env = {**os.environ, 'GAIUS_MAVEN_OFFLINE': 'true', 'GAIUS_ASSETS_OFFLINE': 'true',
           'GAIUS_BUILD_OFFLINE': 'true'}
    subprocess.run(command, cwd=root, env=env, check=True)


def generate_kernel(root, work, scratch, selected, pins, manifest, node):
    destination = scratch / MANIFEST
    destination.parent.mkdir(parents=True, exist_ok=True)
    if manifest is not None or (root / MANIFEST).is_file():
        # The private path keeps using the existing reviewed source file.
        manifest = manifest or root / MANIFEST
        require_pin(manifest, pins[MANIFEST])
        shutil.copyfile(manifest, destination)
    else:
        # One merged TOML contains rows from all versions even for a single lock.
        check_inputs(work, profiles(root))
        run(root, node, root / 'port/tools/kernelmirror/generate-watch.mjs', work, destination)
        require_pin(destination, pins[MANIFEST])
    slots = [MANIFEST]
    for version, profile in selected.items():
        slot = profile_slots(version)[0]
        if pins[slot] != profile['kernelMirror']['lockSha256']:
            raise ValueError(f'kernel mirror pins disagree: {version}')
        jar = 'client-original.jar' if profile['clientDistribution'] == 'named' else 'client-named.jar'
        run(root, node, root / 'port/tools/kernelmirror/kernelmirror.mjs', 'generate',
            '--root', root, '--profile', version, '--jar', work / version / jar,
            '--manifest', destination, '--out-dir', scratch / 'port/mc/profiles')
        slots.append(slot)
    return slots


def generate_profiles(root, work, scratch, selected):
    env = {**os.environ, 'GAIUS_LOCAL_METADATA_DIR': str(scratch), 'GAIUS_MAVEN_OFFLINE': 'true'}
    for version in selected:
        commands = [
            ['bash', root / 'port/tools/seamprobe/seamprobe.sh', version, '--write'],
            ['bash', root / 'port/tools/extrefs/extrefs.sh', 'usage', version, '--write'],
        ]
        if version == '26.2':
            commands[1] += ['--exclude-library', 'ca.weblite:java-objc-bridge:1.1']
        for command in commands:
            subprocess.run([*command, '--work-root', work], cwd=root, env=env, check=True)
    return [slot for version in selected for slot in profile_slots(version)[-2:]]


def generate_patchkit(root, work, scratch, out, selected, pins, node):
    # Generate each profile with the corresponding verified usage lock. Legacy CLI
    # comparison reads the checked-in baseline only in the private route.
    slots = []
    for version in selected:
        usage = out / profile_slots(version)[-1]
        require_pin(usage, pins[profile_slots(version)[-1]])
        run(root, node, root / 'port/tools/patchkit/patchkit.mjs', 'check', '--compare', '--quiet',
            '--work', work, '--profile', version, '--usage-lock', usage, '--out', scratch / 'port/mc/profiles')
        slots += profile_slots(version)[1:3]
    return slots


def generate_legacy_js(root, work, scratch, out, pins):
    module_path = root / 'patcher/recipes/legacy-js-263/generate_manifest.py'
    spec = importlib.util.spec_from_file_location('legacy_js_manifest', module_path)
    generator = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    spec.loader.exec_module(generator)
    current = out / generator.NORMAL_SLOT
    require_pin(current, pins[generator.NORMAL_SLOT])
    generator.generate(root, current, work / '26.3/client-original.jar', scratch)
    return [generator.LEGACY_SLOT]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=('verify', 'assets', 'profiles', 'kernel', 'patchkit', 'protocols', 'legacy-js'))
    parser.add_argument('--out', required=True, type=Path)
    parser.add_argument('--profile', action='append', default=[])
    parser.add_argument('--asset-index-root', type=Path, help='directory with the official asset index JSON files')
    parser.add_argument('--server-root', type=Path, help='local official server jars by profile')
    parser.add_argument('--work', type=Path, help='prepared official inputs and locally named clients by profile')
    parser.add_argument('--watch-manifest', type=Path, help='independently supplied reviewed mirror scope')
    parser.add_argument('--node', default='node')
    args = parser.parse_args()
    try:
        known = profiles(ROOT)
        if args.mode == 'legacy-js' and args.profile not in ([], ['26.3']):
            raise ValueError('legacy-js only supports 26.3')
        selection = ['26.3'] if args.mode == 'legacy-js' else args.profile or known
        selected = {version: known[version] for version in selection}
        pins = json.loads((ROOT / LOCK).read_bytes())
        if not pins or any(not re.fullmatch(r'[a-f0-9]{64}', value) for value in pins.values()):
            raise ValueError(f'invalid file pins: {LOCK}')
        out = args.out.resolve()
        if out.is_relative_to(ROOT) or ROOT.is_relative_to(out):
            raise ValueError('the local metadata directory must be separate from the source tree')
        if args.mode == 'verify':
            slots = (['patcher/asset-selection.json', MANIFEST]
                     + [slot for version in selected for slot in profile_slots(version)]
                     + [f'apps/bridge/protocols/{profile["protocolVersion"]}.json' for profile in selected.values()])
            for slot in slots:
                require_pin(out / slot, pins[slot])
                print(f'METADATA_OK {pins[slot]} {slot}')
            return
        work = None
        if args.mode == 'protocols':
            if args.server_root is None:
                raise ValueError('protocols needs --server-root')
        elif args.mode == 'assets':
            if args.asset_index_root is None:
                raise ValueError('assets needs --asset-index-root')
        else:
            if args.work is None:
                raise ValueError(f'{args.mode} needs --work')
            work = args.work.resolve(strict=True)
            check_inputs(work, selected)
        out.mkdir(parents=True, exist_ok=True, mode=0o700)
        with tempfile.TemporaryDirectory(prefix='.generating-', dir=out) as folder:
            scratch = Path(folder)
            if args.mode == 'kernel':
                slots = generate_kernel(ROOT, work, scratch, selected, pins, args.watch_manifest, args.node)
            elif args.mode == 'legacy-js':
                slots = generate_legacy_js(ROOT, work, scratch, out, pins)
            elif args.mode == 'assets':
                slots = ['patcher/asset-selection.json']
                for version, profile in selected.items():
                    run(ROOT, sys.executable, '-I', ROOT / 'patcher/tools/generate_asset_selection.py',
                        '--profile', ROOT / 'port/versions' / f'{version}.json',
                        '--index', args.asset_index_root / f'{profile["official"]["assetIndexId"]}.json',
                        '--output', scratch / slots[0])
            elif args.mode == 'profiles':
                slots = generate_profiles(ROOT, work, scratch, selected)
            elif args.mode == 'protocols':
                generator = ROOT / 'apps/bridge/scripts/gen-protocol-ids.mjs'
                slots = []
                for version, profile in selected.items():
                    run(ROOT, args.node, generator, '--profile', version, '--local',
                        '--server-root', args.server_root.resolve(strict=True), '--out', scratch / version)
                    name = f'{profile["protocolVersion"]}.json'
                    slot = f'apps/bridge/protocols/{name}'
                    destination = scratch / slot
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    (scratch / version / name).rename(destination)
                    slots.append(slot)
            else:
                slots = generate_patchkit(ROOT, work, scratch, out, selected, pins, args.node)
            payload(scratch, out, slots, pins)
    except (KeyError, OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f'local metadata: {exc}\n')


if __name__ == '__main__':
    main()
