#!/usr/bin/env python3
"""Build a probe site whose terrain pipelines are overridden through GaiusShaderOverride (GAIUS_SHADER2=1 builds).
Usage: make-probe.py WGSL_DUMP.json SITE_DIR [tint|tags]   (dump from audit-dump.mjs; SITE_DIR is a copy of a staged site)
Tints terrain: drops green/blue to 20% in solid/cutout terrain (+multidraw) to prove per-draw override."""
import json, re, sys
dump, site = json.load(open(sys.argv[1])), sys.argv[2]
mode = sys.argv[3] if len(sys.argv) > 3 else 'tint'
progs = {}
for name in ('solid_terrain', 'solid_terrain_multidraw', 'cutout_terrain', 'cutout_terrain_multidraw'):
    label = 'minecraft:pipeline/' + name
    vertex, fragment = [x['code'] for x in dump if x['label'] == label][:2]
    if mode == 'tint':
        fragment, n = re.subn(r'let (_e\d+) = fragColor;\n    return \1;',
                              r'let \1 = fragColor;\n    return vec4<f32>(\1.r, \1.g * 0.2, \1.b * 0.2, \1.a);', fragment)
        assert n == 1, name
    else:
        # tags: vanilla light comes from the low byte; face and block-id index ride in the high bits.
        a = 'UV2_1 = UV2_;'
        assert vertex.count(a) == 1, name
        vertex = vertex.replace(a, 'UV2_1 = vec2<i32>(UV2_.x & 255i, UV2_.y & 255i);\n    tagFace = (UV2_.x >> 8u) & 7i;\n    tagIdx = ((UV2_.x >> 11u) & 31i) | (((UV2_.y >> 8u) & 255i) << 5u);')
        vertex, n = re.subn(r'    main_1\(\);\n(    let _e\d+ = unnamed(?:_\d+)?\.gl_Position\.y;)',
                            r'    main_1();\n    vertexColor = vertexColor * tagDebug();\n\1', vertex)
        assert n == 1, name
        helper = '''var<private> tagFace: i32;
var<private> tagIdx: i32;
fn tagDebug() -> vec4<f32> {
    var c = vec3<f32>(1.0);
    if (tagFace == 2i) { c = vec3<f32>(1.0, 1.0, 1.0); }
    else if (tagFace == 1i) { c = vec3<f32>(0.45); }
    else if (tagFace == 3i || tagFace == 4i) { c = vec3<f32>(0.75, 0.75, 1.0); }
    else if (tagFace == 5i || tagFace == 6i) { c = vec3<f32>(1.0, 0.8, 0.6); }
    else { c = vec3<f32>(1.0, 0.0, 1.0); }
    if (tagIdx == 1i) { c = c * vec3<f32>(1.0, 0.2, 0.2); }
    if (tagIdx == 2i) { c = c * vec3<f32>(0.2, 0.2, 1.0); }
    return vec4<f32>(c, 1.0);
}
'''
        assert vertex.count('var<private> Position_1') == 1, name
        vertex = vertex.replace('var<private> Position_1', helper + 'var<private> Position_1', 1)
    progs[label] = {'vertexCode': vertex, 'vertexEntry': 'main', 'fragmentCode': fragment, 'fragmentEntry': 'main'}
script = ('<script>globalThis.GaiusShaderOverride={active(){return true},P:%s,'
          'tagRevision(){return %s},blockTable(){return "minecraft:grass_block=1;minecraft:stone=2"},'
          'program(n){return this.P[n]||null}};</script>') % (json.dumps(progs), '1' if mode == 'tags' else '-1')
path = site + '/index.html'
html = open(path).read()
assert html.count('<head>') == 1
open(path, 'w').write(html.replace('<head>', '<head>' + script, 1))
