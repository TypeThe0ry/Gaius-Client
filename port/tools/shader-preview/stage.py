#!/usr/bin/env python3
"""Create a separate Shader Preview site from a privately built 26.3 site."""
import hashlib
import json
import shutil
import sys
from pathlib import Path


def main():
    source, dest = map(lambda path: Path(path).resolve(), sys.argv[1:])
    if source == dest or source in dest.parents or dest.exists():
        raise SystemExit('Use a fresh destination outside the input site')
    original_index = source / 'index.html'
    html = original_index.read_text(encoding='utf-8')
    descriptor = json.loads((source / 'gaius-site.json').read_text(encoding='utf-8'))
    if descriptor.get('profile') != '26.3' and descriptor.get('version') != '26.3':
        raise SystemExit('A 26.3 Gaius site is required')
    marker = '<head>'
    if html.count(marker) != 1:
        raise SystemExit('Index has no unique head tag')
    modules = []
    for name in ['zip.js', 'preview.js']:
        data = Path(__file__).with_name(name).read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        modules.append((f'shader-preview-{name[:-3]}.{digest[:16]}.js', data))
    scripts = ''.join(f'\n  <script defer src="{name}"></script>' for name, _ in modules)
    runtime_key = 'runtime/quality/quality-runtime.js'
    original_runtime = descriptor['assets'][runtime_key]
    runtime = (source / original_runtime).read_text(encoding='utf-8')
    old_call = '''    let shaderRan = false;
    if (shaderPack && typeof shaderPack.run === "function") {
      shaderRan = shaderPack.run({color: color, depth: depth,
        width: width, height: height, rectWidth: rectWidth, rectHeight: rectHeight,
        projection: projection, zeroToOne: true});
    }'''
    no_post = '    if (!post || !post.anyStage(s.post)) {'
    end_post = 'zeroToOne: true}, s.post);'
    if any(runtime.count(needle) != 1 for needle in [old_call, no_post, end_post]):
        raise SystemExit('World-end hook shape has changed')
    # Share a frame descriptor when both built-in and imported post-processing run.
    # There is no closure or frame descriptor allocation on the early OFF return.
    start = runtime.index('  function endLevelWebGpu(')
    end = runtime.index('  function endLevel(', start)
    original = runtime[start:end]
    insertion = original.index(old_call)
    continuation = original.index(end_post, insertion) + len(end_post)
    old = original[insertion:continuation]
    branch, built_in = old.removeprefix(old_call + '\n').split('    const ran = post.run(', 1)
    assert built_in.endswith('s.post);')
    new = """    const postOn = !!post && post.anyStage(s.post);
    const frame = postOn || shaderOn ? {color: color, depth: depth, width: width,
      height: height, rectWidth: rectWidth, rectHeight: rectHeight, projection: projection, zeroToOne: true} : null;
    const ran = postOn && post.run(frame, s.post);
    const shaderRan = shaderOn && shaderPack.run(frame);
""" + branch.replace(no_post, '    if (!postOn) {')
    opt_in = (original[:insertion] + new.rstrip('\n') + original[continuation:]).replace(
        'function endLevelWebGpu(', 'function endLevelShaderPreview(', 1)
    runtime = runtime[:end] + opt_in + runtime[end:]
    footer = '  Q.runtime = Object.freeze({'
    if runtime.count(footer) != 1:
        raise SystemExit('Quality runtime export shape has changed')
    runtime = runtime.replace(footer, """  Q.makeShaderPreviewRuntime = function () {
    return Object.freeze({...Q.runtime, endLevel(colorId, depthId, outlineId, width, height, rectWidth, rectHeight,
        m00, m11, m20, m21, m22, m23, m32, m33) {
      if (webGpuActive()) {
        endLevelShaderPreview(colorId, depthId, width, height, rectWidth, rectHeight,
            [m00, m11, m20, m21, m22, m23, m32, m33]);
      } else {
        endLevel(colorId, depthId, outlineId, width, height, rectWidth, rectHeight,
            m00, m11, m20, m21, m22, m23, m32, m33);
      }
    }});
  };

""" + footer, 1)
    runtime_bytes = runtime.encode('utf-8')
    runtime_name = f'runtime/quality/quality-runtime.{hashlib.sha256(runtime_bytes).hexdigest()[:16]}.js'
    modules.append((runtime_name, runtime_bytes))
    html = html.replace(original_runtime, runtime_name)
    descriptor['assets'][runtime_key] = runtime_name
    prior_id = descriptor['id']
    enhanced_id = hashlib.sha256('\n'.join([prior_id, *(name for name, _ in modules)]).encode()).hexdigest()[:16]
    prior_token = '"id":' + json.dumps(prior_id)
    if html.count(prior_token) != 1:
        raise SystemExit('Index has no unique original site ID')
    html = html.replace(prior_token, '"id":' + json.dumps(enhanced_id), 1)
    descriptor['id'] = enhanced_id
    shutil.copytree(source, dest)
    for name, data in modules:
        (dest / name).write_bytes(data)
    (dest / 'index.html').write_text(html.replace(marker, marker + scripts, 1), encoding='utf-8')
    (dest / 'gaius-site.json').write_text(json.dumps(descriptor, indent=2, sort_keys=True) + '\n', encoding='utf-8')
    for path in source.rglob('*'):
        if path.is_file() and path not in (original_index, source / 'gaius-site.json'):
            relative = path.relative_to(source)
            with path.open('rb') as before, (dest / relative).open('rb') as after:
                if hashlib.file_digest(before, 'sha256').digest() != hashlib.file_digest(after, 'sha256').digest():
                    raise SystemExit(f'Staged file changed: {relative}')
    print(dest)


if __name__ == '__main__':
    main()
