#!/usr/bin/env python3
"""Prepare a pinned 26.3 JavaScript overlay source tree using the public edit-script reader."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile

PACKAGE = Path(__file__).resolve().parent
INSTALL = Path('patcher/recipes/legacy-js-263')
MANIFEST_SHA256 = 'eced73c8dad55919c7d818ef3a9a298000aa8d14c2b929a39ae77b352b8ff698'


def digest(data):
    return hashlib.sha256(data).hexdigest()


def load_manifest():
    data = (PACKAGE / 'manifest.json').read_bytes()
    if digest(data) != MANIFEST_SHA256:
        raise ValueError('recipe manifest checksum mismatch')
    return json.loads(data)


def inventory(root, package_files):
    """Hash normal source files with their executable bit, permitting an installed recipe."""
    result = {}
    for folder, directories, files in os.walk(root, onerror=raise_error):
        parent = Path(folder)
        if parent == root:
            directories[:] = [d for d in directories if d != '.git']
            files = [f for f in files if f != '.git']
        for name in directories:
            if (parent / name).is_symlink():
                raise ValueError(f'unexpected directory link: {parent / name}')
        for name in files:
            path = parent / name
            rel = path.relative_to(root)
            mode = path.lstat().st_mode
            if not stat.S_ISREG(mode):
                raise ValueError(f'unexpected file type: {rel}')
            data = path.read_bytes()
            if rel in package_files:
                if data != (PACKAGE / rel.relative_to(INSTALL)).read_bytes():
                    raise ValueError(f'installed recipe differs: {rel}')
            else:
                result[rel.as_posix()] = (bool(mode & 0o111), digest(data))
    return result


def raise_error(error):
    raise error


def tree_digest(entries):
    h = hashlib.sha256()
    for path, (executable, checksum) in sorted(entries.items()):
        h.update(path.encode() + b'\0' + (b'x' if executable else b'-') + bytes.fromhex(checksum))
    return h.hexdigest()


def apply_to(stage, manifest):
    # Both the sealed export and a staged build use the same public edit format.
    helper = stage / 'patcher/tools/make_source_patches.py'
    spec = importlib.util.spec_from_file_location('public_source_edits', helper)
    parser = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    spec.loader.exec_module(parser)
    for row in manifest['files']:
        path = stage / row['path']
        before = path.read_bytes() if path.exists() else None
        observed = digest(before) if before is not None else None
        if observed == row['after']:
            continue
        edit_path = PACKAGE / row['edit'] if 'edit' in row else None
        if row['path'] == 'port/mc/profiles/26.3/patch-manifest.js.json' and not edit_path.is_file():
            configured = os.environ.get('GAIUS_LOCAL_METADATA_DIR')
            if not configured:
                raise ValueError('prepare local metadata with legacy-js and set GAIUS_LOCAL_METADATA_DIR')
            pins = json.loads((PACKAGE.parents[1] / 'local-metadata.lock').read_bytes())
            if before is not None and observed not in (row['before'], pins[row['path']]):
                raise ValueError(f'unexpected base: {row["path"]}')
            local = Path(configured) / INSTALL / 'patch-manifest.local.json'
            data = local.read_bytes()
            if digest(data) != row['after']:
                raise ValueError(f'local legacy manifest checksum mismatch: {local}')
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
            continue
        if observed != row['before']:
            raise ValueError(f'unexpected base: {row["path"]}')
        if row['after'] is None:
            path.unlink()
            continue
        script = edit_path.read_bytes()
        if digest(script) != row['editSha256']:
            raise ValueError(f'edit checksum mismatch: {row["edit"]}')
        data = parser.apply_script(script.decode(), (before or b'').decode()).encode()
        if digest(data) != row['after']:
            raise ValueError(f'result checksum mismatch: {row["path"]}')
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


def project(source, destination):
    manifest = load_manifest()
    package_files = {INSTALL / p for p in ['README.md', 'apply.py', 'manifest.json', 'build.py', 'classlib.json']}
    package_files.update(INSTALL / r['edit'] for r in manifest['files'] if 'edit' in r)
    expected = inventory(source, package_files)
    if tree_digest(expected) != manifest['sourceTree']:
        raise ValueError('input source tree checksum mismatch')
    scratch_parent = destination.parent if destination else Path(tempfile.gettempdir()).resolve()
    if scratch_parent.is_relative_to(source):
        raise ValueError('temporary and output trees must be outside the source')
    if destination and os.path.lexists(destination):
        raise ValueError('output already exists')
    with tempfile.TemporaryDirectory(prefix='.legacy-js-', dir=scratch_parent) as temp:
        stage = Path(temp) / 'src'
        stage.mkdir()
        # Copy the fingerprinted file set, preserving executable bits on a writable build copy.
        for rel, (executable, checksum) in expected.items():
            path = stage / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source / rel, path)
            path.chmod(0o755 if executable else 0o644)
            if digest(path.read_bytes()) != checksum:
                raise ValueError(f'source changed during copy: {rel}')
        if (source / INSTALL / 'apply.py').is_file():
            for rel in package_files:
                path = stage / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(PACKAGE / rel.relative_to(INSTALL), path)
        apply_to(stage, manifest)
        actual = inventory(stage, package_files)
        for row in manifest['files']:
            observed = actual.get(row['path'])
            if (observed[1] if observed else None) != row['after']:
                raise ValueError(f'on-disk result differs: {row["path"]}')
        if tree_digest(actual) != manifest['resultTree']:
            raise ValueError('output source tree checksum mismatch')
        if destination:
            stage.rename(destination)
    print(f'PASS {len(manifest["files"])} paths, {len(actual)} source files, SHA-256 {manifest["resultTree"]}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source', type=Path, required=True)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--check', action='store_true', help='apply and verify in a temporary copy')
    mode.add_argument('--out', type=Path, help='create a verified build copy at this new path')
    args = parser.parse_args()
    target = args.out.absolute() if args.out else None
    if target:
        target = target.parent.resolve(strict=True) / target.name
    project(args.source.resolve(strict=True), target)


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError) as error:
        sys.exit(str(error))
