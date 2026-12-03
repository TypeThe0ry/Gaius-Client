#!/usr/bin/env python3
"""Build the 26.3 legacy JS overlay from a prepared Gaius Patcher tool root."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

PACKAGE = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(PACKAGE))
from apply import apply_to, digest, load_manifest, raise_error

# Source inputs read by build-overlays.sh, profilegen and their public recipes.
DIRECTORIES = ('port/gpu', 'port/mc', 'port/overrides', 'port/scripts', 'port/src',
               'port/tools', 'port/versions', 'patcher/recipes', 'patcher/patches/26.3')
FILES = ('port/config.json', 'port/mvnw', 'port/native/kernel-mirror.toml',
         'port/web/runtime/quality/quality-profile.js', 'port/web/singleplayer/server-worker-bootstrap.js',
         'patcher/toolchain.lock', 'patcher/source-patches.json', 'patcher/tools/make_source_patches.py')
CLASSLIB = Path('port/overrides/classlib/src/main/java')
INFLATER = 'org/teavm/classlib/java/util/zip/TInflaterInputStream.java'


def copy_inputs(tool, root):
    ignore = shutil.ignore_patterns('__pycache__', '.git', '*.pyc', '*.class', '*.jar', 'legacy-js-263')
    for name in DIRECTORIES:
        source = tool / name
        if not source.is_dir():
            raise ValueError(f'missing staged source directory: {name}')
        for folder, dirs, files in os.walk(source, onerror=raise_error):
            dest = root / Path(folder).relative_to(tool)
            dest.mkdir(parents=True, exist_ok=True)
            skipped = ignore(folder, dirs + files)
            dirs[:] = [d for d in dirs if d not in skipped]
            for leaf in files:
                if leaf not in skipped:
                    src = Path(folder) / leaf
                    shutil.copyfile(src, dest / leaf)
                    (dest / leaf).chmod(0o755 if src.stat().st_mode & 0o111 else 0o644)
    for name in FILES:
        target = root / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(tool / name, target)
    # The public driver reads these inputs. Its build and overlay roots are private to this run.
    work = root / 'port/work'
    work.mkdir()
    for name in ('26.3', 'tools'):
        (work / name).symlink_to((tool / 'port/work' / name).resolve(strict=True), target_is_directory=True)


def result_pin(script):
    with script.open(encoding='utf-8') as lines:
        if lines.readline().strip() != 'gaius-source-patch 2':
            raise ValueError(f'unknown edit format: {script.name}')
        lines.readline()
        key, value = lines.readline().split()
        if key != 'result' or len(bytes.fromhex(value)) != 32:
            raise ValueError(f'invalid result hash: {script.name}')
        return value


def verify_game_sources(root):
    manifest = json.loads((root / 'patcher/source-patches.json').read_bytes())
    count = 0
    for row in manifest['patches']:
        if '26.3' not in row['versions']:
            continue
        pinned = result_pin(root / 'patcher/patches/26.3' / (row['id'] + '.gpatch'))
        if digest((root / row['target']).read_bytes()) != pinned:
            raise ValueError(f'staged game source differs: {row["target"]}')
        count += 1
    print(f'Verified {count} staged game sources', flush=True)


def prepare_classlib(root, temp, env):
    pins = json.loads((PACKAGE / 'classlib.json').read_bytes())
    recipes = root / 'patcher/recipes'
    regular_inflater = result_pin(recipes / 'teavm-inflater-input-stream.gpatch')
    needed = []
    for name, pin in pins.items():
        target = root / CLASSLIB / name
        observed = digest(target.read_bytes()) if target.exists() else None
        if observed == pin:
            continue
        if observed is not None and (name != INFLATER or observed != regular_inflater):
            raise ValueError(f'unexpected staged classlib source: {name}')
        needed.append(name)
    if needed:
        generated = temp / 'classlib'
        subprocess.run([sys.executable, '-IB', str(recipes / 'apply-teavm-classlib.py'),
                        '--version', '0.15.0', '--file-streams', '--hash-set', '--wasmgc-263',
                        '--maven-repository', env['GAIUS_MAVEN_REPOSITORY'], '--vineflower', env['GAIUS_VINEFLOWER_JAR'],
                        '--out', str(generated)], cwd=root, env=env, check=True)
        for name in needed:
            data = (generated / name).read_bytes()
            if digest(data) != pins[name]:
                raise ValueError(f'generated classlib source differs: {name}')
            target = root / CLASSLIB / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
    print(f'Classlib sources: {len(pins) - len(needed)} reused, {len(needed)} generated', flush=True)


def build(tool, out):
    if os.path.lexists(out):
        raise ValueError('output already exists')
    if out.is_relative_to((tool / 'port/work').resolve()) or any(out.is_relative_to(tool / p) for p in DIRECTORIES):
        raise ValueError('select an output outside the source inputs and port/work')
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.legacy-js-', dir=out.parent) as scratch:
        temp = Path(scratch)
        root, overlay = temp / 'src', temp / 'overlay'
        copy_inputs(tool, root)
        verify_game_sources(root)
        manifest = load_manifest()
        apply_to(root, manifest)
        print(f'Verified {len(manifest["files"])} project paths', flush=True)
        tools = tool / 'port/work/tools'
        env = dict(os.environ, GAIUS_TEAVM_TARGET='js', GAIUS_VERSION_PROFILE_PATH='versions/26.3.json',
                   GAIUS_BRINGUP='0', GAIUS_BUILD_ROOT=str(temp), GAIUS_OVERLAY_DIRECTORY=str(overlay),
                   GAIUS_OVERLAY_LOCK_HELD='false', GAIUS_MAVEN_OFFLINE='true')
        for key, default in [('GAIUS_JAVA_HOME', tools / 'jdk-runtime'),
                             ('GAIUS_MAVEN_REPOSITORY', tools / 'maven-repository'),
                             ('GAIUS_VINEFLOWER_JAR', tools / json.loads((root / 'patcher/toolchain.lock').read_bytes())['vineflower']['file'])]:
            env[key] = str((tool / env.get(key, default)).resolve())
        env.update(JAVA_HOME=env['GAIUS_JAVA_HOME'], PATH=str(Path(env['GAIUS_JAVA_HOME']) / 'bin') + os.pathsep + env['PATH'])
        prepare_classlib(root, temp, env)
        subprocess.run(['bash', 'port/scripts/build-overlays.sh'], cwd=root, env=env, check=True)
        if (overlay / 'TEAVM_TARGET').read_text().strip() != 'js':
            raise ValueError('expected a JS overlay')
        for name in ('overlay-members.json', 'overlay-frames.json'):
            report = json.loads((overlay / name).read_bytes())
            if report.get('valid') is not True or report.get('failures') != []:
                raise ValueError(f'overlay check failed: {name}')
        overlay.rename(out)
    print(out, flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--tool-root', required=True, type=Path, help='prepared source and local launcher/tool inputs')
    parser.add_argument('--out', required=True, type=Path, help='new output overlay directory')
    args = parser.parse_args()
    try:
        build(args.tool_root.resolve(strict=True), args.out.parent.resolve() / args.out.name)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
