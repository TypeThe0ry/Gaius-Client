"""Locked, offline, Wasm-only 26.3 backend. Invoked by build-release-locked.sh."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys
import tempfile
from xml.etree import ElementTree


ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ROOT / 'port/scripts'
PROFILE = '26.3'
GUAVA = 'com/google/guava/guava/33.6.0-jre/guava-33.6.0-jre.jar'
NETTY = 'io/netty/netty-common/4.2.16.Final/netty-common-4.2.16.Final.jar'
SHADERS = ('gaius-shader-toolchain.js', 'gaius-shader-toolchain.json', 'gaius-shaderc.js',
           'gaius-shaderc.wasm', 'gaius-spvc.js', 'gaius-spvc.wasm')
UNIFONT_SHA1 = 'ccd5ac4767ce0a9c71d1dd62f2dc25449789b5dd'


def need(ok, message):
    if not ok:
        raise ValueError(message)


def file(path):
    need(path.is_file() and path.stat().st_size, f'missing or empty: {path}')
    return path


def configured(key, within=None):
    path = Path(os.environ.get(key, ''))
    need(path.is_absolute(), f'{key} requires an absolute staged path')
    path = path.resolve()
    if within is not None:
        need(path != within and path.is_relative_to(within), f'{key} outside {within}: {path}')
    return path


def digest(path, algorithm='sha256'):
    h = hashlib.new(algorithm)
    with path.open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()


def read(path):
    return json.loads(file(path).read_text(encoding='utf-8'))


def preflight(build, profile=PROFILE):
    overlay = configured('GAIUS_OVERLAY_DIRECTORY', build)
    resources = configured('GAIUS_WASMGC_RESOURCE_ROOT', build)
    resource_dist = configured('GAIUS_WASMGC_RESOURCE_DIST', build)
    tools = ROOT / 'port/work/tools'
    maven = configured('GAIUS_MAVEN_REPOSITORY', tools)
    shader = configured('GAIUS_SHADER_TOOLCHAIN_PREBUILT', tools)
    for folder in (overlay, resources, resource_dist):
        for path in folder.rglob('*'):
            need(not path.is_symlink(), f'staged input contains symlink: {path}')
    for stale in ('index.html', 'classes.js', 'singleplayer-server.js'):
        need(not (resource_dist / stale).exists(), f'expected a prepare-only resource dist, found {stale}')
    need(file(overlay / 'TEAVM_TARGET').read_text().strip() == 'wasmgc', 'need a completed wasmgc overlay')
    required_files = [overlay / f'client-named-{profile}-gaius.jar', resource_dist / 'vanilla-assets.pack.gz']
    if profile == '26.3':
        required_files.extend([overlay / 'libraries' / GUAVA, overlay / 'libraries' / NETTY])
    for path in required_files:
        file(path)
    for prefix in ('generated-resources', 'server-worker/generated-resources'):
        file(resources / prefix / 'dev/gaius/browser/minecraft-resources.txt')
    # The locked launcher's indexed Unicode fallback, never a prior dist's copy.
    font = file(resources / 'generated-resources/assets/minecraft/font/unifont.zip')
    need(digest(font, 'sha1') == UNIFONT_SHA1, f'wrong {profile} unifont.zip')
    for name in SHADERS:
        file(shader / name)
    return overlay, resources, resource_dist, maven, shader


def run(*args, env):
    subprocess.run(args, cwd=ROOT, env=env, check=True)


def compat(overlay, scratch, repo, jdk, env):
    classes = scratch / 'classes'
    classes.mkdir(parents=True)
    cp = os.pathsep.join(str(file(repo / f'org/ow2/asm/{a}/9.8/{a}-9.8.jar')) for a in ('asm', 'asm-tree'))
    source = Path(__file__).with_name('WorkerOverlayCompat.java')
    run(jdk / 'bin/javac', '-cp', cp, '-d', classes, source, env=env)
    for name, relative in [('guava', GUAVA), ('netty', NETTY)]:
        jar = file(overlay / 'libraries' / relative)
        patched = scratch / (name + '.jar')
        run(jdk / 'bin/java', '-cp', str(classes) + os.pathsep + cp, 'WorkerOverlayCompat',
            name, jar, patched, env=env)
        patched.replace(jar)


def check_build(report, role, module):
    client = role == 'client'
    record = read(report / 'wasm-build.json')
    opt = read(report / 'wasm-opt.json')
    opt.pop('seconds', None)
    need(record['role'] == role and record['target'] == 'wasmgc' and record['release'] is client
         and record['optimization'] == 'ADVANCED' and record['assertionsRemoved'] is True
         and record['telemetryStripped'] is True and record['wasmOpt'] == opt,
         f'incorrect {role} build metadata')
    need(opt['applied'] is True and opt['version'] == '133' and
         opt['input']['sha256'] != opt['output']['sha256'], f'{role}: Binaryen 133 did not optimize')
    pom = [(n.tag.split('}')[-1].lower(), (n.text or '').strip().lower())
           for n in ElementTree.parse(report / 'generated-pom.xml').iter()]
    need([v for k, v in pom if k == 'optimizationlevel'] == ['advanced'] and
         all(v == 'false' for k, v in pom if k in ('fastglobalanalysis', 'fastdependencyanalysis', 'incremental')),
         f'{role}: POM is not true ADVANCED')
    if not client:
        need(record['outline']['input'] == opt['output']['sha256'], f'{role}: outlined module is not the optimized one')
        need(record['symbols']['input'] == record['outline']['output'] and
             (report / 'symbols/singleplayer-server.wasm.symbols.wasm').is_file(),
             f'{role}: name section was not split from the outlined module')
    expected = ((report / 'symbols/classes.wasm.sha256').read_text().strip() if client
                else record['symbols']['output'])
    need(expected == digest(module), f'{role}: shipped module digest mismatch')


def build_role(shell, tag, env, base, repo, shader, jdk, profile=PROFILE):
    client = tag == 'client'
    role = 'client' if client else 'singleplayer-worker'
    overlay = Path(env['GAIUS_OVERLAY_DIRECTORY'])
    work = Path(env['GAIUS_BUILD_ROOT'])
    dist = Path(env['GAIUS_DIST_DIRECTORY'])
    report = work if client else work / 'server-worker'
    module = dist / ('classes.wasm' if client else 'singleplayer-server.wasm')
    env['GAIUS_TEAVM_ROLE'] = role
    # build-wasmgc mutates the client jar in BOTH roles. Never share inodes.
    shutil.copytree(base, overlay)
    if client:
        dist.mkdir(parents=True)
        for name in SHADERS:
            shutil.copyfile(shader / name, dist / name)
        relay_nodes = Path(env.get('GAIUS_RELAY_NODES_FILE', ROOT / 'relay-nodes.json'))
        need(relay_nodes.is_absolute(), 'GAIUS_RELAY_NODES_FILE must be absolute')
        file(relay_nodes)
        shutil.copyfile(relay_nodes, dist / 'relay-nodes.json')
        shutil.copyfile(ROOT / 'port/web/singleplayer/server-worker-bootstrap.js', dist / 'singleplayer-server-worker.js')
        run(shell, ROOT / 'patcher/build-release-locked.sh', profile, '--hotpath-only', env=env)
    elif profile == '26.3':
        compat(overlay, work / 'compat', repo, jdk, env)
    run(shell, SCRIPTS / 'build-wasmgc.sh', '--skip-overlays', '--role', role,
        *(['--release'] if client else []), profile, env=env)
    identity = [sys.executable, SCRIPTS / 'gaius_build_identity.py']
    args = ['--root', ROOT, '--role', 'wasm-' + role, '--artifact', module]
    if not client:
        before = digest(module)
        optimized = work / 'optimized.wasm'
        run(shell, SCRIPTS / 'wasm-opt-release.sh', module, '--out', optimized, '--report', report / 'wasm-opt.json', env=env)
        opt = read(report / 'wasm-opt.json')
        need(opt['applied'] is True and opt['input']['sha256'] == before and opt['output']['sha256'] == digest(optimized),
             'worker: optimizer did not bind both modules')
        optimized.replace(module)
        # Binaryen's -Os inlines the once-called chunks of build-wasmgc.sh's outlining back into
        # TeaVM's huge one-time initialisers, which V8 then compiles with TurboFan for nothing
        # (~4 GB of compiler memory when the server Worker starts). Outline the optimized module,
        # as the client's --release build does, and bind the result.
        run('node', ROOT / 'port/tools/wasm/wasm-outline-init.mjs', module, env=env)
        record = read(report / 'wasm-build.json')
        record['wasmOpt'] = {k: v for k, v in opt.items() if k != 'seconds'}
        record['outline'] = {'input': opt['output']['sha256'], 'output': digest(module)}
        # The name section (21.5 MiB of the 51 MiB module) is debug data Chrome would keep resident
        # with the module's wire bytes for the whole session: ship the module without it, as the
        # client does, and keep the names in the symbol file for wasm-symbolize.mjs.
        symbols = report / 'symbols'
        symbols.mkdir(exist_ok=True)
        run('node', ROOT / 'port/tools/wasm/wasm-symbols.mjs', 'split', module,
            '--out', symbols / 'singleplayer-server.wasm.symbols.wasm', env=env)
        record['symbols'] = {'input': record['outline']['output'], 'output': digest(module)}
        (symbols / 'singleplayer-server.wasm.sha256').write_text(record['symbols']['output'] + '\n', encoding='utf-8')
        (report / 'wasm-build.json').write_text(json.dumps(record, indent=2) + '\n', encoding='utf-8')
        run(*identity, 'write', *args, '--wasm-build', report / 'wasm-build.json', env=env)
    check_build(report, role, module)
    run('node', ROOT / 'port/tools/wasm/wasm-check.mjs', module, env=env)
    run(*identity, 'verify', *args, env=env)
    return module


def build_token_worker(shell, train, resources, env):
    # The original 26.3 HTML hashes the JS Worker together with its bootstrap,
    # even though the site and portable package ship only the Wasm roles.
    recipes = ROOT / 'patcher/recipes'
    overlay = train / 'legacy-js-overlay'
    worker = train / 'legacy-worker'
    run(sys.executable, recipes / 'legacy-js-263/build.py', '--tool-root', ROOT,
        '--out', overlay, env=env)
    run(sys.executable, recipes / 'legacy-worker-263/worker.py', '--tool-root', ROOT,
        '--js-resources', resources, '--overlay', overlay, '--out', worker, '--compile', env=env)
    return file(worker / 'dist/singleplayer-server.js')


def release(shell, profile=PROFILE):
    need(profile in ('26.3', '26.2', '1.21.11'), f'unsupported WasmGC profile: {profile}')
    build = configured('GAIUS_BUILD_ROOT')
    dist = configured('GAIUS_DIST_DIRECTORY')
    base, resources, resource_dist, repo, shader = preflight(build, profile)
    jdk = configured('GAIUS_JAVA_HOME')
    pages = build / 'pages-site'
    need(not pages.exists(), f'remove or archive previous staged site first: {pages}')
    portable = dist / 'Gaius.html'
    need(not portable.exists(), f'remove or archive previous portable first: {portable}')
    # Validate the selected registry before starting either role.
    sys.path.insert(0, str(SCRIPTS))
    from relay_artifact_gate import canonical_nodes
    canonical_nodes(ROOT)
    train = Path(tempfile.mkdtemp(prefix=f'wasmgc-{profile}-', dir=build))
    print(f'{profile} WasmGC train: {train}', flush=True)
    # Keep release-train's role options and directory layout, not its git/slot/JS workflow.
    build_env = runpy.run_path(str(SCRIPTS / 'release-train.py'))['build_env']
    keep = {'GAIUS_RELAY_NODES_FILE', 'GAIUS_LOCAL_METADATA_DIR', 'GAIUS_USAGE_LOCK',
            'GAIUS_JAVA_HOME', 'GAIUS_CLANG', 'GAIUS_WASM_LD', 'GAIUS_WASM_OPT', 'GAIUS_LLVM_LIBRARY_DIR',
            'GAIUS_LLVM_VERSION', 'GAIUS_WASM_OPT_VERSION', 'GAIUS_WASM_HOST_TOOLS_REPORT'}
    for key in list(os.environ):
        if key.startswith('GAIUS_') and key not in keep:
            del os.environ[key]
    atlas_strict = '1' if profile in ('26.3', '26.2') else '0'
    features_kernel = '1' if profile == '26.3' else '0'
    env = None
    ready = []
    ids = []
    for tag in ('client', 'server'):
        env = build_env(train, profile, tag, 'wasmgc')
        env.update(GAIUS_WASMGC_RESOURCE_ROOT=resources.as_posix(), GAIUS_WASMGC_RESOURCE_DIST=resource_dist.as_posix(),
                   GAIUS_MAVEN_REPOSITORY=repo.as_posix(),
                   GAIUS_SHADER_TOOLCHAIN_PREBUILT=shader.as_posix(), GAIUS_WASM_OPT_STRICT='1',
                   GAIUS_MAVEN_OFFLINE='true', GAIUS_BUILD_OFFLINE='true', GAIUS_ASSETS_OFFLINE='true',
                   MAVEN_ARGS='--offline', MAVEN_SKIP_RC='1', CARGO_NET_OFFLINE='true',
                   GAIUS_SKIP_KERNELS='0', GAIUS_KERNELS_PREPARED='0', GAIUS_KERNELS_STRICT='1',
                   GAIUS_FEATURES_KERNEL=features_kernel,
                   GAIUS_ATLAS_PREBAKE_STRICT=atlas_strict, GAIUS_UNIHEX_TABLE_STRICT='1', GAIUS_SHADER_TOOLCHAIN_STRICT='1',
                   GAIUS_TEAVM_MAX_HEAP='24g', GAIUS_TEAVM_JVM_OPTIONS='-XX:+UseStringDeduplication -XX:StringDeduplicationAgeThreshold=1',
                   JAVA_HOME=jdk.as_posix(), PATH=str(jdk / 'bin') + os.pathsep + env['PATH'])
        module = build_role(shell, tag, env, base, repo, shader, jdk, profile)
        ids.append(read(Path(str(module) + '.build.json')))
        ready.append(f'{profile} {tag} {module.relative_to(train).as_posix()} {digest(module)}')
    if features_kernel == '1':
        features_env = dict(env)
        features_env['CARGO_TARGET_DIR'] = (train / 'cargo-target-features').as_posix()
        run(shell, SCRIPTS / 'wp9-candidate-artifacts.sh', 'kernels', train, env=features_env)
    need(ids[0]['profile']['id'] == profile and re.fullmatch('[0-9a-f]{64}', ids[0]['source']['sha256'])
         and all(ids[0][key] == ids[1][key] for key in ('profile', 'source')), 'mixed WasmGC role provenance')
    (train / 'READY.txt').write_text('\n'.join(ready) + '\n', encoding='utf-8')
    staged = train / 'staged'
    stage_args = [sys.executable, SCRIPTS / 'stage-train.py', train, '--profile', profile, '--js-role', 'missing']
    if profile in ('26.3', '26.2'):
        stage_args.append('--require-atlas-prebake')
    stage_args.extend(['--output', staged, '--scratch', train / 'stage-scratch'])
    run(*stage_args, env=env)
    receipt = read(staged / 'STAGED.txt')
    row, = receipt['profiles']
    html = file(staged / f'portable-{profile}/Gaius-{profile}.html')
    site = staged / f'site-{profile}'
    file(site / 'index.html')
    need(receipt['pending'] == [] and row['profile'] == profile and row['jsRole'] == 'missing'
         and row['jsFallbackIncluded'] is False and row['mixedProvenance'] is False
         and Path(row['portable']) == html and Path(row['site']) == site, 'unexpected stage receipt')
    run(sys.executable, SCRIPTS / 'kernel-mirror-gate.py', profile, html, env=env)
    # Bind the actual embedded bytes, not just STAGED.txt or the module filenames.
    audit = runpy.run_path(str(SCRIPTS / 'restage-runtime-audit.py'))['portable'](html)
    payloads = audit['payloads']
    need(not {'classes.js', 'singleplayer-server.js'}.intersection(payloads), 'unexpected embedded legacy JS')
    for identity in ids:
        artifact = identity['artifact']
        embedded = payloads[artifact['name']]
        need((embedded['inflatedSha256'], embedded['inflatedBytes']) == (artifact['sha256'], artifact['bytes']),
             f"embedded module differs from verified sidecar: {artifact['name']}")
    dist.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=dist, delete=False) as tmp:
        partial = Path(tmp.name)
    try:
        shutil.copyfile(html, partial)
        need(digest(partial) == audit['sha256'], 'portable copy differs from audited HTML')
        site.rename(pages)
        try:
            partial.replace(portable)
        except OSError:
            pages.rename(site)
            raise
    finally:
        partial.unlink(missing_ok=True)


if __name__ == '__main__':
    profile = sys.argv[2] if len(sys.argv) > 2 else PROFILE
    try:
        release(sys.argv[1], profile)
    except (OSError, KeyError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
        sys.exit(f'{profile} WasmGC release failed: {exc}')
