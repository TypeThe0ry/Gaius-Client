#!/usr/bin/env python3
"""Stage an opt-in Modrinth browser into a copy of an already built Gaius site (or a single index.html).

Same result as building with GAIUS_MODRINTH=1: the three runtime files are inlined before </body>.
Usage: stage.py SITE_DIR_OR_INDEX_HTML DEST   (DEST must not exist)
The page stays inert until opened with ?modrinth=1 (or ?modrinth=remember)."""
import hashlib
import json
import shutil
import sys
from pathlib import Path

RUNTIME = Path(__file__).resolve().parents[2] / 'web' / 'runtime' / 'modrinth'
MARKER = '  <script data-gaius-modrinth="v1">'


def inject(html: str) -> str:
    if MARKER in html:
        raise SystemExit('Already staged')
    script = '\n'.join((RUNTIME / n).read_text(encoding='utf-8') for n in ('core.js', 'ui.js', 'boot.js'))
    if '</script' in script.lower():
        raise SystemExit('Runtime contains a closing script tag')
    if html.count('</body>') != 1:
        raise SystemExit('Index has no unique </body>')
    return html.replace('</body>', MARKER + '\n' + script + '\n  </script>\n</body>', 1)


def main():
    source, dest = (Path(p).resolve() for p in sys.argv[1:3])
    if dest.exists() or source == dest or source in dest.parents:
        raise SystemExit('Use a fresh destination outside the input')
    if source.is_file():
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(inject(source.read_text(encoding='utf-8')), encoding='utf-8')
        print(dest)
        return
    descriptor = json.loads((source / 'gaius-site.json').read_text(encoding='utf-8'))
    shutil.copytree(source, dest)
    index = dest / 'index.html'
    html = inject(index.read_text(encoding='utf-8'))
    token = '"id":' + json.dumps(descriptor['id'])
    new_id = hashlib.sha256((descriptor['id'] + '\nmodrinth1\n' + html).encode()).hexdigest()[:16]
    if html.count(token) == 1:
        html = html.replace(token, '"id":' + json.dumps(new_id), 1)
    index.write_text(html, encoding='utf-8')
    descriptor['id'] = new_id
    (dest / 'gaius-site.json').write_text(json.dumps(descriptor, indent=2, sort_keys=True) + '\n', encoding='utf-8')
    print(dest)


if __name__ == '__main__':
    main()
