"""Generate the 26.3 BrowserMemoryBackend from Gaius's bridge and local LWJGL."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from zipfile import ZipFile

RECIPES = Path(__file__).resolve().parent
TEMPLATE = RECIPES / 'lwjgl-memory-263.java.in'
LOCK = RECIPES.parent / 'toolchain.lock'
LWJGL_SHA256 = '46eeca5471833c3cf5da3c1da015b41e3bb3eb16dd3da03f366886da10096751'
ENCODER_SHA256 = '30055218fa7cc9f419ea2e7eea22ea67497a16d40018ab2f19eb3ab7c5bf2bf0'
# Method declaration order in the 26.3 bridge (distinct from bufferClass IDs).
KINDS = ('Byte', 'Char', 'Short', 'Int', 'Long', 'Float', 'Double')
SCALARS = ('Boolean', *KINDS, 'CLong', 'Address')


def method(result, name, parameters, body):
    return f'    @Override\n    public {result} {name}({parameters}) {{\n        {body}\n    }}'


def scalars(kinds, *, writing=False):
    for kind in kinds:
        primitive = 'long' if kind in ('Address', 'CLong') else kind.lower()
        access = {'Char': 'Short', 'Address': 'Long'}.get(kind, kind)
        for suffix in (('',) if kind in ('Boolean', 'Byte') else ('', 'Unaligned')):
            if writing:
                cast = {'Char': '(short) v', 'Boolean': 'v ? (byte) 1 : (byte) 0'}.get(kind, 'v')
                setter = 'Byte' if kind == 'Boolean' else access
                yield method('void', 'put' + kind + suffix, f'long a, {primitive} v',
                             f'BrowserMemory.put{setter}(a, {cast});')
            else:
                cast = '(char) ' if kind == 'Char' else ''
                yield method(primitive, 'get' + kind + suffix, 'long a',
                             f'return {cast}BrowserMemory.get{access}(a);')


def addresses():
    for kind in ('', *KINDS):
        yield method('long', 'getAddress0', kind + 'Buffer b', 'return BrowserMemory.address0(b);')
    for kind in ('', *KINDS):
        yield method('long', 'getAddress', kind + 'Buffer b', 'return BrowserMemory.address(b);')
        yield method('long', 'getAddress', kind + 'Buffer b, int i', 'return BrowserMemory.addressAt(b, i);')


def views():
    for kind in KINDS:
        buffer = kind + 'Buffer'
        yield method(buffer, 'wrapBuffer' + kind, 'long a, int n',
                     f'return ({buffer}) BrowserMemory.wrap({kind.upper()}_BUFFER, a, n);')
    for name in ('duplicate', 'slice'):
        for kind in KINDS:
            buffer = kind + 'Buffer'
            yield method(buffer, name, buffer + ' b', f'return BrowserMemory.{name}(b);')
            if name == 'slice':
                yield method(buffer, name, buffer + ' b, int i, int n', 'return BrowserMemory.slice(b, i, n);')


def copies(*, writing):
    for kind, shift in zip(KINDS, (0, 1, 1, 2, 3, 2, 3)):
        array = kind.lower() + '[] data'
        params = f'{array}, long a' if writing else f'long a, {array}'
        body = ['checkArrayRange(data.length, index, length);']
        if kind == 'Byte':
            op = 'writeBytes' if writing else 'readBytes'
            body.append(f'{op}(a, data, index, length);')
        else:
            address = f'a + ((long) i << {shift})'
            element = 'data[index + i]'
            # Keep the narrow-char conversions on their release source lines (javac debug info).
            access = 'Short' if kind == 'Char' else kind
            if writing:
                value = '\n                    (short) ' + element if kind == 'Char' else element
                statement = f'BrowserMemory.put{access}({address}, {value});'
            else:
                cast = '\n                    (char) ' if kind == 'Char' else ''
                statement = f'{element} = {cast}BrowserMemory.get{access}({address});'
            body.extend([f'checkMemoryRange(a, length, {shift});', 'for (int i = 0; i < length; i++) {',
                         '    ' + statement, '}'])
        yield method('void', 'memcpy', params + ', int index, int length', '\n        '.join(body))


def encoder(source):
    """Adapt the locked general loop. All encoding decisions and byte values come from the JAR."""
    match = re.search(r'^    static int encodeUTF8Safe\([^\n]+\) \{\n(.*?)^    \}$', source, re.M | re.S)
    if not match or hashlib.sha256(match[0].encode()).hexdigest() != ENCODER_SHA256:
        raise ValueError('unexpected locked MemoryUtil.encodeUTF8Safe source')

    # Skip the pointer encoder's initial ASCII-only pass. The general loop handles ASCII
    # itself, reading each char just once during encoding (also for mutable CharSequences).
    body = match[1]
    loop = body[body.index('        while '):body.index('        return p;')]
    # Flatten the ASCII arm with a continue and keep a single int code-point local for shifts.
    ascii_arm, rest = loop.split('            } else {\n', 1)
    non_ascii, tail = rest.split('            }\n        }\n', 1)
    loop = (ascii_arm + '                continue;\n            }\n' +
            '\n'.join(line[4:] for line in non_ascii.splitlines() if line.strip()) + '\n        }\n' + tail)
    loop = re.sub(r'p = write8Safe\(target, p, maxLength, (.*?)\);',
                  lambda m: 'encoded[p++] = (byte) (' + m[1].replace('c >>', 'cp >>') + ');', loop)
    return '\n'.join([
        '        byte[] encoded = new byte[MemoryUtil.memLengthUTF8(text, nullTerminated)];',
        '        int p = 0;', '        int i = 0;', '        int length = text.length();',
        *(line for line in loop.splitlines() if line.strip()),
        '        if (p != encoded.length) {', '            throw new IllegalStateException(',
        '                    "UTF-8 length mismatch: wrote " + p + " of " + encoded.length);',
        '        }', '        return encoded;',
    ])


def local_encoder(jar, tool, work):
    name = 'org/lwjgl/system/MemoryUtil'
    classes, out = work / 'classes', work / 'decompiled'
    with ZipFile(jar) as archive:
        for entry in archive.namelist():
            if entry == name + '.class' or (entry.startswith(name + '$') and entry.endswith('.class')):
                archive.extract(entry, classes)
    out.mkdir()
    subprocess.run(['java', '-Dfile.encoding=UTF-8', '-jar', tool, '-ind=    ', '-log=WARN', classes, out],
                   check=True)
    return encoder((out / (name + '.java')).read_text(encoding='utf-8'))


def generate(jar, output):
    if output.exists() and output.samefile(jar):
        raise ValueError('output aliases the LWJGL input')
    if hashlib.sha256(jar.read_bytes()).hexdigest() != LWJGL_SHA256:
        raise ValueError('wrong 26.3 LWJGL SHA-256')
    lock = json.loads(LOCK.read_bytes())['vineflower']
    tool = Path(os.environ.get('GAIUS_VINEFLOWER_JAR') or RECIPES.parents[1] / 'port/work/tools' / lock['file'])
    if hashlib.sha256(tool.read_bytes()).hexdigest() != lock['sha256']:
        raise ValueError('wrong SHA-256 for locked Vineflower')
    if output.exists() and any(output.samefile(path) for path in (tool, TEMPLATE, LOCK, __file__)):
        raise ValueError('output aliases a recipe input')

    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.lwjgl-263-', dir=output.parent) as temp:
        work = Path(temp)
        sections = {
            'SCALAR_READS_TO_LONG': scalars(SCALARS[:6]),
            'SCALAR_READS_AFTER_LONG': scalars(SCALARS[6:]),
            'SCALAR_WRITES': scalars(SCALARS, writing=True),
            'ADDRESSES': addresses(), 'VIEWS': views(),
            'ARRAY_WRITES': copies(writing=True), 'ARRAY_READS': copies(writing=False),
            'LOCAL_ENCODER': [local_encoder(jar, tool, work)],
        }
        source = TEMPLATE.read_text(encoding='utf-8')
        source = re.sub(r'^@([A-Z_]+)@$', lambda m: '\n\n'.join(sections.pop(m[1])), source, flags=re.M)
        if sections:
            raise ValueError('missing template sections: ' + ', '.join(sections))
        pending = work / 'backend.java'
        pending.write_bytes(source.encode('utf-8'))
        pending.replace(output)


if __name__ == '__main__':
    if len(sys.argv) != 3:
        sys.exit('usage: lwjgl-memory-263.py LWJGL_JAR OUTPUT_JAVA')
    try:
        generate(Path(sys.argv[1]), Path(sys.argv[2]))
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        sys.exit(f'LWJGL 26.3 recipe: {exc}')
