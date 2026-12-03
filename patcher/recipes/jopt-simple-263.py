#!/usr/bin/env python3
"""Prepare the 26.3 Columns browser overlay from the launcher's jopt-simple JAR."""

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

OWNER = Path('joptsimple/internal/Columns')
# net.sf.jopt-simple:jopt-simple:5.0.4 in the 26.3 launcher manifest.
JAR_HASH = 'df26cc58f235f477db07f753ba5a3ab243ebe5789d9f89ecf68dd62ea9a66c28'


def generate(jar, vineflower, output):
    if hashlib.sha256(jar.read_bytes()).hexdigest() != JAR_HASH:
        raise ValueError('wrong SHA-256 for jopt-simple 5.0.4')
    lock = json.loads((RECIPES.parent / 'toolchain.lock').read_text(encoding='utf-8'))
    if hashlib.sha256(vineflower.read_bytes()).hexdigest() != lock['vineflower']['sha256']:
        raise ValueError('wrong SHA-256 for locked Vineflower')
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.columns-', dir=output.parent) as tmp:
        work = Path(tmp)
        with ZipFile(jar) as upstream:
            upstream.extract(OWNER.with_suffix('.class').as_posix(), work / 'classes')
        decompiled = work / 'decompiled'
        decompiled.mkdir()
        subprocess.run(['java', '-Dfile.encoding=UTF-8', '-jar', vineflower, '-ind=    ', '-log=WARN',
                        work / 'classes', decompiled], check=True)
        base = (decompiled / OWNER.with_suffix('.java')).read_text(encoding='utf-8')
        patch = (RECIPES / 'jopt-simple-263-Columns.gpatch').read_text(encoding='utf-8')
        staged = work / 'Columns.java'
        staged.write_bytes(apply_script(patch, base).encode('utf-8'))
        staged.replace(output)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--jar', type=Path, required=True)
    parser.add_argument('--vineflower', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    try:
        generate(args.jar, args.vineflower, args.output)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        sys.exit(f'jopt-simple 26.3 recipe: {exc}')
