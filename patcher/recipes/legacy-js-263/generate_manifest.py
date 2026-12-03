"""Replay the frozen project registry selection using a pinned local JS manifest."""
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess

PACKAGE = Path(__file__).resolve().parent
LEGACY_SLOT = 'patcher/recipes/legacy-js-263/patch-manifest.local.json'
NORMAL_SLOT = 'port/mc/profiles/26.3/patch-manifest.js.json'


def local_target(root, jar, compile_dir):
    maven = Path(os.environ.get('GAIUS_MAVEN_REPOSITORY', Path.home() / '.m2/repository')).resolve()
    tools = Path(os.environ['GAIUS_JAVA_HOME']) / 'bin' if 'GAIUS_JAVA_HOME' in os.environ else None
    suffix = '.exe' if os.name == 'nt' else ''
    java = str(tools / f'java{suffix}') if tools else 'java'
    javac = str(tools / f'javac{suffix}') if tools else 'javac'
    # Same locked dependency generation as PatchKit.
    version = '9.8'
    jars = [maven / 'org/ow2/asm' / name / version / f'{name}-{version}.jar' for name in ('asm', 'asm-tree')]
    for artifact in jars:
        if not artifact.is_file():
            raise ValueError(f'missing cached PatchKit dependency: {artifact}')
    classpath = os.pathsep.join(map(str, jars))
    compile_dir.mkdir()
    subprocess.run([javac, '-cp', classpath, '-d', compile_dir,
                    root / 'port/tools/src/main/java/dev/gaius/tools/PatchTargets.java',
                    PACKAGE / 'LegacyManifestTarget.java'], cwd=root, check=True)
    result = subprocess.check_output([java, '-cp', classpath + os.pathsep + str(compile_dir),
                                      'LegacyManifestTarget', jar], cwd=root, text=True)
    owner, name, descriptor, target_hash = result.strip().split('\t')
    return target(owner, name, descriptor, 'rewrite', target_hash, True)


def target(owner, name, descriptor, operation, fingerprint, present):
    return dict(className=owner, method=name, descriptor=descriptor, operation=operation,
                targetHash=fingerprint, vanillaPresent=present)


def replay(normal, missing_target):
    report = copy.deepcopy(normal)
    indexed = {row['id']: row for row in report['patches']}
    drop = {
        'patchConnectionStatusUi', 'patchConnectionTransportMetadata', 'patchServerAddressWebSocketScheme',
        'patchServerDataTransportProtocol', 'patchServerProtocolUi', 'patchWebSocketConnectionInitializer',
    }
    drop = {f'MinecraftClientPatcher.{name}' for name in drop}
    selections = {
        'MinecraftClientPatcher.patchConnectScreenBrowserRecovery': (1, [3]),
        'MinecraftClientPatcher.patchConnectionBrowserWebSocket': (None, [1, 2]),
        'MinecraftClientPatcher.patchJoinMultiplayerScreenRelays': (0, [2]),
        'TerrainPatches263.patchReusableDrawGroupCache': (1, [6, 7, 8]),
    }
    for identifier, (rewrite, methods) in selections.items():
        row = indexed[identifier]
        if rewrite is not None:
            row['rewrites'] = [row['rewrites'][rewrite]]
        row['methodTargets'] = [row['methodTargets'][index] for index in methods]

    section_targets = indexed['Minecraft262BrowserPatcher.patchSectionSliceCache']['methodTargets']
    mesh_shape = section_targets[3]
    owner = mesh_shape['className']
    name = 'gaius$extractEntry'
    descriptor = '()Ldev/gaius/browser/render/BrowserExtractDraws$Entry;'
    # PatchTargets hashes an absent method as three length-prefixed strings.
    encoded = ''.join(f'{len(item)}:{item}' for item in ('absent-method', owner, name + descriptor))
    injected = target(owner, name, descriptor, 'injected', hashlib.sha256(encoded.encode()).hexdigest(), False)
    level_shape = indexed['RenderPatches263.patchLevelQualityHooks']['methodTargets'][4]
    draw_targets = [mesh_shape, injected, missing_target, level_shape, section_targets[6],
                    indexed['Minecraft262BrowserPatcher.terrainBatchPatches']['methodTargets'][5]]
    draw = dict(id='RenderExtract.patchPrimitiveDrawRecords', patcher='Minecraft263BrowserPatcher',
                kind='REQUIRED', targets=['js', 'wasmgc'], profiles='>=26.3', outcome='APPLIED',
                rewrites=sorted({item['className'] + '.class' for item in draw_targets}),
                methodTargets=draw_targets)
    clock = dict(id='MinecraftClientPatcher.patchBrowserModelDependencySchedulerExactClock',
                 patcher='MinecraftClientPatcher', kind='REQUIRED', targets=['wasmgc'], profiles='*',
                 outcome='NOT_APPLICABLE', reason='target', methodTargets=[])
    inserts = {'MinecraftClientPatcher.patchBrowserKeyboardHandler': clock,
               'MinecraftServerWorkerPatcher.worldgenKernelPatches': draw}
    patches = []
    for row in report['patches']:
        if row['id'] not in drop:
            patches.append(row)
        if row['id'] in inserts:
            patches.append(inserts[row['id']])
    report['patches'] = patches
    summaries = {
        'MinecraftClientPatcher': 'PATCH_SUMMARY applied=195 dropped=20 bringupSkipped=0 targetSkipped=12',
        'Minecraft263BrowserPatcher': 'PATCH_SUMMARY applied=34 dropped=0 bringupSkipped=0',
    }
    for step in report['steps']:
        if step['patcher'] in summaries:
            step['summary'] = [summaries[step['patcher']]]
    for outcome in report['outcomes']:
        report['outcomes'][outcome] = sum(row['outcome'] == outcome for row in patches)
    for kind, counts in report['kinds'].items():
        for outcome in counts:
            counts[outcome] = sum(row['kind'] == kind and row['outcome'] == outcome for row in patches)
    return report


def generate(root, original, jar, scratch):
    output = scratch / LEGACY_SLOT
    output.parent.mkdir(parents=True)
    result = replay(json.loads(original.read_bytes()), local_target(root, jar, scratch / 'java-classes'))
    output.write_bytes((json.dumps(result, ensure_ascii=False, indent=2) + '\n').encode('utf-8'))
