"""Read locked GitHub blobs without following redirects."""

import json
from pathlib import Path
import re
from urllib.request import HTTPRedirectHandler, Request, build_opener


class RejectRedirects(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def source_pins(group):
    lock = Path(__file__).resolve().parents[1] / 'toolchain.lock'
    return json.loads(lock.read_text(encoding='utf-8'))['teavm']['sourceBlobs'][group]


def read_source(pin, user_agent):
    url = pin['url']
    if not re.fullmatch(r'https://api\.github\.com/repos/TypeThe0ry/Gaius-Client/git/blobs/'
                        r'[0-9a-f]{40}(?:\?format=raw)?', url):
        raise ValueError(f"invalid locked GitHub blob URL: {pin['path']}")
    request = Request(url, headers={
        'Accept': 'application/vnd.github.raw+json',
        'X-GitHub-Api-Version': '2022-11-28',
        'User-Agent': user_agent,
    })
    with build_opener(RejectRedirects()).open(request, timeout=30) as response:
        return response.read(pin['bytes'] + 1)
