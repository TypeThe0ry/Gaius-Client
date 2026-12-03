#!/usr/bin/env python3
"""Provision the two public 26.3 collection source blobs, or stage them offline for javac."""
import argparse
import hashlib
from pathlib import Path
import sys
import tempfile
from urllib.request import Request, urlopen


BLOBS = 'https://api.github.com/repos/TypeThe0ry/Gaius-Client/git/blobs/'
PACKAGE = Path('org/teavm/classlib/java/util')
# The support class tests THashMap.TreeEntry, present only in the Gaius map override.
# Pin both original source files, including notices and javac line numbering.
SOURCES = {
    'TCollectionsModernSupport.java': ('4fc7745862ee06272eaab698e66d35c6a1955be0', 11044,
                                       '3becb7a232ef590214cbde8d5f072b6489526b603d0e1b17e405d09e1094d378'),
    'THashMap.java': ('69f0009b47f1bea8f788d97c1a0c4ae386807451', 65334,
                      'ca9936bdcb2a1f602cfb8e1886045852abd033f63c6c1faf3e21357b8b8bf45a'),
}


def stage_sources(cache, out=None):
    pending = {}
    for name, (blob, size, digest) in SOURCES.items():
        cached = cache / digest
        if cached.is_file():
            with cached.open('rb') as stream:
                data = stream.read(size + 1)
        elif out is None:
            request = Request(BLOBS + blob, headers={'Accept': 'application/vnd.github.raw+json',
                                                     'User-Agent': 'Gaius-collections-recipe'})
            with urlopen(request, timeout=30) as stream:
                data = stream.read(size + 1)
        else:
            raise ValueError(f'missing cached {name}; provision with --fetch')
        if len(data) != size or hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'source size or SHA-256 mismatch: {name}')
        if out is not None:
            pending[out / PACKAGE / name] = data
        elif not cached.is_file():
            pending[cached] = data

    # Verify the whole pair before publishing either member. Interrupted writes can be retried.
    for path, data in pending.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
            staged = Path(tmp) / 'source'
            staged.write_bytes(data)
            staged.replace(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cache', required=True, type=Path, help='content-addressed source cache')
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--fetch', action='store_true', help='provision and verify the public inputs')
    mode.add_argument('--out', type=Path, help='offline output source root (both files are required)')
    args = parser.parse_args()
    stage_sources(args.cache, args.out)


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(f'26.3 collections recipe: {error}')
