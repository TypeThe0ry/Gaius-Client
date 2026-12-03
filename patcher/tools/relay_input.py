"""Resolve one byte-exact relay registry before entering the offline build."""

import argparse
import hashlib
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WARNING = '本次构建与官方包不同（未包含官方 relay-nodes）'


def fetch(url):
    result = subprocess.run(['curl', '--disable', '--fail', '--silent', '--show-error',
                             '--proto', '=https', '--max-time', '45', '--max-filesize', '1048576',
                             '--', url], stdout=subprocess.PIPE)
    if result.returncode in {5, 6, 7, 22, 28, 35, 52, 56, 60} and not result.stdout:
        return None  # No registry received. Never downgrade a received bad body.
    result.check_returncode()
    return result.stdout


def store(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as output:
        pending = Path(output.name)
        try:
            output.write(data)
            output.close()
            pending.replace(path)
        finally:
            pending.unlink(missing_ok=True)


def prepare(root, out, override=None, skip=False, offline=False):
    lock = json.loads((root / 'patcher/toolchain.lock').read_bytes())['relayNodes']
    if not re.fullmatch('[0-9a-f]{64}', lock['sha256']) or not lock['url'].startswith('https://'):
        raise ValueError('invalid relayNodes lock')
    path, receipt = out / 'relay-nodes.json', out / 'relay-input.json'
    raw = None
    if override is not None:
        source, raw = 'override', override.read_bytes()
    elif skip:
        source = 'none'
    elif offline:
        data = json.loads(receipt.read_bytes())
        source, raw = data['source'], path.read_bytes()
        if (source not in {'override', 'download', 'none'}
                or hashlib.sha256(raw).hexdigest() != data['sha256']
                or (source == 'download' and data['sha256'] != lock['sha256'])):
            raise ValueError('offline relay input does not match provision receipt and lock')
    else:
        raw = fetch(lock['url'])
        source = 'none' if raw is None else 'download'
    if source == 'none':
        # The export promotes public-root/ to the repository root. In the
        # private checkout the root registry is not an empty fallback.
        fallback = root / 'patcher/public-root/relay-nodes.json'
        empty = (fallback if fallback.is_file() else root / 'relay-nodes.json').read_bytes()
        if json.loads(empty)['nodes'] != [] or (raw is not None and raw != empty):
            raise ValueError('expected the unmodified public empty relay registry')
        raw = empty
    digest = hashlib.sha256(raw).hexdigest()
    if source == 'download' and digest != lock['sha256']:
        raise ValueError(f'downloaded relay-nodes SHA-256 mismatch: expected {lock["sha256"]}, got {digest}')
    document = json.loads(raw)
    if (not isinstance(document, dict) or document.get('kind') != 'gaius-relay-registry'
            or document.get('protocolVersion') != 1 or not isinstance(document.get('nodes'), list)):
        raise ValueError('invalid relay registry')
    if digest != lock['sha256']:
        print(WARNING, file=sys.stderr)
    store(path, raw)
    record = {'source': source, 'sha256': digest}
    store(receipt, (json.dumps(record) + '\n').encode())
    print(f'relay-nodes: source={source} sha256={digest} bytes={len(raw)}')
    return record


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=Path, required=True)
    group = parser.add_mutually_exclusive_group()
    group.add_argument('--relay-nodes', type=Path)
    group.add_argument('--no-relay-nodes', action='store_true')
    parser.add_argument('--offline', action='store_true')
    args = parser.parse_args()
    try:
        prepare(ROOT, args.out, args.relay_nodes, args.no_relay_nodes, args.offline)
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        parser.exit(1, f'relay input failed: {error}\n')
