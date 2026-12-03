#!/usr/bin/env python3
"""Regenerate the fixed 26.3 browser Gson sources in a dedicated local overlay root."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from zipfile import ZipFile

RECIPES = Path(__file__).resolve().parent
sys.path.insert(0, str(RECIPES.parent / 'tools'))
from make_source_patches import apply_script

# com.google.code.gson:gson:2.14.0 (26.3 / 26.2) and 2.13.2 (1.21.11) from the launcher manifests.
GSON_PINS = {
    '2cbd119bf1961c28788310963dc80ba65f58cdeec1dd139c8bdb1240faa2c36f': {
        'UnsafeAllocator': 'gson-263-UnsafeAllocator.gpatch',
        'SqlTypesSupport': 'gson-263-SqlTypesSupport.gpatch',
    },
    'dd0ce1b55a3ed2080cb70f9c655850cda86c206862310009dcb5e5c95265a5e0': {
        'UnsafeAllocator': 'gson-263-UnsafeAllocator.gpatch',
        'SqlTypesSupport': 'gson-12111-SqlTypesSupport.gpatch',
    },
}
GSON_SHA256 = '2cbd119bf1961c28788310963dc80ba65f58cdeec1dd139c8bdb1240faa2c36f'
OWNERS = ('com/google/gson/internal/UnsafeAllocator', 'com/google/gson/internal/sql/SqlTypesSupport')


def generate(gson, vineflower, out):
    patches = GSON_PINS.get(hashlib.sha256(gson.read_bytes()).hexdigest())
    if patches is None:
        raise ValueError('wrong SHA-256 for 26.3 Gson 2.14.0 or 1.21.11 Gson 2.13.2')
    lock = json.loads((RECIPES.parent / 'toolchain.lock').read_text(encoding='utf-8'))
    if hashlib.sha256(vineflower.read_bytes()).hexdigest() != lock['vineflower']['sha256']:
        raise ValueError('wrong SHA-256 for locked Vineflower')
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.gson-263-', dir=out.parent) as temp:
        work = Path(temp)
        classes, decompiled, sources = (work / d for d in ('classes', 'decompiled', 'sources'))
        with ZipFile(gson) as jar:
            for entry in jar.namelist():
                if entry.endswith('.class') and any(entry == owner + '.class' or entry.startswith(owner + '$')
                                                    for owner in OWNERS):
                    jar.extract(entry, classes)
        decompiled.mkdir()
        subprocess.run(['java', '-Dfile.encoding=UTF-8', '-jar', vineflower, '-ind=    ', '-log=WARN',
                        classes, decompiled], check=True)
        for owner in OWNERS:
            rel = Path(owner + '.java')
            patch = RECIPES / patches[rel.stem]
            result = apply_script(patch.read_text(encoding='utf-8'), (decompiled / rel).read_text(encoding='utf-8'))
            (sources / rel).parent.mkdir(parents=True, exist_ok=True)
            (sources / rel).write_bytes(result.encode('utf-8'))
        # Publish the pair together. A repeated build may reuse this exact source root.
        if out.exists():
            existing = {p.relative_to(out) for p in out.rglob('*') if p.is_file()}
            expected = {Path(owner + '.java') for owner in OWNERS}
            if existing == expected and all((out / rel).read_bytes() == (sources / rel).read_bytes() for rel in expected):
                return
            raise ValueError(f'output already exists with different contents: {out}')
        sources.rename(out)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--gson', type=Path, required=True)
    parser.add_argument('--vineflower', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True, help='dedicated generated Java source root')
    args = parser.parse_args()
    try:
        generate(args.gson, args.vineflower, args.out)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        sys.exit(f'Gson 26.3 recipe: {exc}')
