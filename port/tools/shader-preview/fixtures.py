#!/usr/bin/env python3
"""Generate original shader packs for pixel and recovery tests."""
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

VERTEX = '''#version 450
void main() {
    const vec2 triangle[3] = vec2[3](vec2(-1.0,-1.0), vec2(3.0,-1.0), vec2(-1.0,3.0));
    gl_Position = vec4(triangle[gl_VertexIndex], 0.0, 1.0);
}
'''
COPY = '''layout(set=0,binding=0) uniform sampler2D colortex0;
void main() { color = texelFetch(colortex0, ivec2(gl_FragCoord.xy), 0); }
'''
HEADER = '#version 450\nlayout(location=0) out vec4 color;\n'


def write_pack(target, programs):
    with ZipFile(target, 'w') as out:
        for stage, fragment in programs:
            for suffix, source in [('vsh', VERTEX), ('fsh', HEADER + fragment)]:
                out.writestr(ZipInfo(f'shaders/{stage}.{suffix}'), source, compress_type=ZIP_DEFLATED)


root = Path(sys.argv[1])
root.mkdir(parents=True, exist_ok=True)
write_pack(root / 'fixed.zip', [('final', 'void main() { color = vec4(209.0/255.0, 10.0/255.0, 181.0/255.0, 1.0); }')])
write_pack(root / 'gradient.zip', [('composite', 'void main() { color = vec4(clamp(gl_FragCoord.x/800.0, 0.0, 1.0), 0.25, 0.5, 1.0); }'), ('final', COPY)])
write_pack(root / 'copy.zip', [('composite', COPY)])
write_pack(root / 'compile-error.zip', [('final', 'void main() { color = vec4(missing_symbol); }')])
(root / 'invalid.zip').write_bytes(b'Shader preview fixture: invalid ZIP\n')
