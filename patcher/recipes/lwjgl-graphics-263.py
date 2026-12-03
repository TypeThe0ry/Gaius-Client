"""Generate the browser GL and PNG overlays against the player's pinned LWJGL 3.4.3 JARs."""
import argparse
import hashlib
from pathlib import Path
import re
import subprocess
import tempfile

RECIPES = Path(__file__).resolve().parent
PINS = {
    'opengl': frozenset({
        'a92cf30f25b6fb6066f3508511f83c5c4fe2a0cff14fc2e7373bc1f6c726374f',  # 3.4.3 (26.3)
        'a76b8fd9ff7428ae5e0f01b8f91a4e44debba87285048e965757742093418702',  # 3.4.1 (26.2)
        '5062da750e5f7ec89e27e8b67b7d40fa8c4b16890159e35f828116ce6c8eca1e',  # 3.3.3 (1.21.11)
    }),
    'stb': frozenset({
        '544753f5e49c53580949b9f1fc341f0e434991303c93d5a428fbaafaacc2cd69',  # 3.4.3 (26.3)
        '3d77b0a242b8a52788934356560191db910ed242ab23c521d55f030b4e867970',  # 3.4.1 (26.2)
        '0cff7aa46ea9d70fcc20857015293ea80fbf21adcac34600c84da9b81a44ca93',  # 3.3.3 (1.21.11)
    }),
}
PACKAGES = {'GL': 'opengl', 'GLCapabilities': 'opengl', 'STBImage': 'stb'}


def short_types(declaration):
    return re.sub(r'\b(?:java\.lang|java\.nio|org\.lwjgl\.(?:opengl|stb|system))\.', '', declaration)


def local_constructor(dump, name):
    # Recreate the two small constructors from javap instructions, including the
    # exception type. Both overlays restrict their constructor to private.
    block = re.search(r'^  (?:private|protected) (?:[\w.]+\.)' + name + r'\(\);\n    Code:\n((?: +\d+:.*\n)+)', dump, re.M)
    if not block:
        raise ValueError(f'missing constructor for {name}')
    instructions = re.findall(r'^ +\d+: (\w+)', block[1], re.M)
    if instructions == ['aload_0', 'invokespecial', 'return']:
        body = ''
    elif instructions == ['aload_0', 'invokespecial', 'new', 'dup', 'invokespecial', 'athrow']:
        allocation = re.search(r'// class ([\w/]+)', block[1])
        if not allocation:
            raise ValueError(f'missing exception class in {name} constructor')
        body = '\n        throw new ' + short_types(allocation[1].replace('/', '.')) + '();'
    else:
        raise ValueError(f'unexpected constructor for {name}')
    return f'private {name}() {{{body}\n    }}'


def render(name, jar):
    package = PACKAGES[name]
    if hashlib.sha256(jar.read_bytes()).hexdigest() not in PINS[package]:
        raise ValueError(f'wrong SHA-256 for lwjgl-{package}')
    dump = subprocess.check_output(['javap', '-p', '-constants', *([] if name == 'GLCapabilities' else ['-c']),
                                    '-classpath', str(jar), f'org.lwjgl.{package}.{name}'], text=True)
    # Only declarations at javap's member indentation, excluding instructions
    # and comments. The template selects the browser ABI and names parameters.
    members = [short_types(row[2:-1]).replace(' native ', ' ')
               for row in dump.splitlines() if re.fullmatch(r'  \S.*;', row)]

    def expand(match):
        kind, selector = match[1], match[2]
        if kind == 'constructor':
            return local_constructor(dump, name)
        if kind == 'field':
            pattern = r'public (?:static )?final \w+ ' + re.escape(selector) + r'(?: = \d+)?'
        else:
            method, args = selector[:-1].split('(')
            types = ', '.join(param.split()[0] for param in args.split(', ') if param)
            pattern = r'(?:public )?static \w+ ' + re.escape(f'{method}({types})')
        hits = [member for member in members if re.fullmatch(pattern, member)]
        if len(hits) != 1:
            raise ValueError(f'{name}: expected one local {kind} for {selector!r}, found {len(hits)}')
        return hits[0] if kind == 'field' else hits[0].split('(')[0] + '(' + args + ')'

    template = (RECIPES / f'lwjgl-263-{name}.java.in').read_text(encoding='utf-8')
    return re.sub(r'@(field|method|constructor)(?: ([^@\n]+))?@', expand, template)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('name', choices=PACKAGES)
    parser.add_argument('jar', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    try:
        if args.output.name != args.name + '.java':
            raise ValueError(f'expected an output named {args.name}.java')
        source = render(args.name, args.jar)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=args.output.parent) as tmp:
            pending = Path(tmp) / args.output.name
            pending.write_bytes(source.encode('utf-8'))
            pending.replace(args.output)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f'LWJGL 26.3: {exc}\n')
