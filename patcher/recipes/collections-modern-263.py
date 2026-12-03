#!/usr/bin/env python3
"""Provision the two public 26.3 collection source blobs, or stage them offline for javac."""
import argparse
import hashlib
from pathlib import Path
import sys
import tempfile

# The recipe is also invoked with Python's isolated mode (-I).
sys.path.insert(0, str(Path(__file__).resolve().parent))
from locked_source import read_source, source_pins


def stage_sources(cache, out=None):
    pending = {}
    for pin in source_pins('collections263'):
        path, size, digest = pin['path'], pin['bytes'], pin['sha256']
        name = Path(path).name
        cached = cache / digest
        if cached.is_file():
            with cached.open('rb') as stream:
                data = stream.read(size + 1)
        elif out is None:
            data = read_source(pin, 'Gaius-collections-recipe')
        else:
            raise ValueError(f'missing cached {name}; provision with --fetch')
        if len(data) != size or hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'source size or SHA-256 mismatch: {name}')
        if out is not None:
            pending[out / path] = data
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
