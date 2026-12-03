"""Render 26.3 browser method overrides against the two locked launcher libraries."""
import argparse
import hashlib
from pathlib import Path
import re
import subprocess
import tempfile

OPENAL = ('org.lwjgl.openal', frozenset({
    '4a0049c8554d6890718fee76507572f2f9f8f3f6144d25d7d2ea76bccc2d9605',  # 3.4.3 (26.3)
    '824a68b6f22220feb45cdaf06ebd5496b96e38c50e2588fc3ea0e819f910cf28',  # 3.4.1 (26.2)
    'ae0e82767cacf08921f578fba9d84753ddeb00ceada0510a2b4a882be28fbf95',  # 3.3.3 (1.21.11)
}))
LIBRARIES = dict.fromkeys(('AL', 'ALC', 'ALUtil'), OPENAL)
LIBRARIES['Util'] = ('org.slf4j.helpers', frozenset({
    '7b751d952061954d5abfed7181c1f645d336091b679891591d63329c622eb832',  # slf4j-api 2.0.17
}))
SHORTEN = re.compile(r'\b(?:java\.lang|java\.util\.function|java\.util|org\.lwjgl\.openal|org\.lwjgl\.system|org\.lwjgl)\.')


def render(name, jar):
    package, digests = LIBRARIES[name]
    if hashlib.sha256(jar.read_bytes()).hexdigest() not in digests:
        raise ValueError(f'{name}: wrong launcher JAR SHA-256')
    listing = subprocess.check_output(['javap', '-p', '-classpath', str(jar), package + '.' + name], text=True)
    methods = {}
    for line in listing.splitlines():
        match = re.fullmatch(r'  (.+ )([\w$]+)\(([^()]*)\);', SHORTEN.sub('', line))
        if match:
            prefix, method, args = match.groups()
            methods[method, args] = prefix

    def declaration(marker):
        method, args = marker.groups()
        types = ', '.join(p.rsplit(' ', 1)[0] for p in args.split(', ') if p)
        prefix = methods.get((method, types))
        if prefix is None:
            raise ValueError(f'{name}: missing official method {method}({types})')
        # The browser SLF4J report methods use ordinary public static linkage.
        if name == 'Util' and method == 'report':
            prefix = prefix.replace('static final ', 'static ')
        return f'{prefix}{method}({args})'

    template = Path(__file__).with_name(f'browser-263-{name}.java.in').read_text(encoding='utf-8')
    return re.sub(r'@(\w+)\(([^@\n]*)\)@', declaration, template)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('name', choices=LIBRARIES)
    parser.add_argument('jar', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    try:
        if args.output.name != args.name + '.java':
            raise ValueError('output filename must match the selected class')
        data = render(args.name, args.jar)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=args.output.parent) as tmp:
            staged = Path(tmp) / args.output.name
            staged.write_bytes(data.encode('utf-8'))
            staged.replace(args.output)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f'browser helpers: {exc}\n')
