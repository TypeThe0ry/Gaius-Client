#!/usr/bin/env python3
"""Verify the browser vanilla asset pack advertises exactly the shipped languages.

Minecraft's LanguageManager only loads the language named by options.txt when the
vanilla pack metadata (pack.mcmeta) lists it. The browser asset pack must therefore
carry a filtered pack.mcmeta; otherwise every restart silently falls back to en_us
even though options.txt contains lang:zh_cn.
"""

from __future__ import annotations

import argparse
import gzip
import json
import struct
from pathlib import Path

MAGIC = b"GAIUSVP1"
LOCALES = ("en_us", "zh_cn", "zh_tw", "zh_hk", "es_es", "es_mx",
           "ja_jp", "ko_kr", "fr_fr", "de_de", "ru_ru", "pt_br")


def read_index(pack: Path) -> tuple[dict[str, list[int]], bytes, int]:
    data = gzip.decompress(pack.read_bytes())
    if data[:8] != MAGIC:
        raise AssertionError(f"invalid asset pack header: {pack}")
    index_size = struct.unpack_from("<I", data, 8)[0]
    return json.loads(data[12:12 + index_size]), data, 12 + index_size


def check_pack(pack: Path) -> None:
    index, data, payload = read_index(pack)
    if "pack.mcmeta" not in index:
        raise AssertionError(f"{pack} has no root pack.mcmeta; LanguageManager would load en_us only")
    offset, length = index["pack.mcmeta"]
    metadata = json.loads(data[payload + offset:payload + offset + length])
    languages = metadata.get("language")
    if not isinstance(languages, dict):
        raise AssertionError(f"{pack} pack.mcmeta has no language map")
    expected = set(LOCALES)
    if set(languages) != expected:
        raise AssertionError(
            f"{pack} pack.mcmeta languages mismatch: "
            f"missing={sorted(expected - set(languages))}, extra={sorted(set(languages) - expected)}")
    for locale in LOCALES:
        entry = languages[locale]
        if not isinstance(entry, dict) or not entry.get("name") or "bidirectional" not in entry:
            raise AssertionError(f"{pack} pack.mcmeta language entry is incomplete: {locale}")
        for directory in ("assets/minecraft/lang", "assets/gaius/lang"):
            resource = f"{directory}/{locale}.json"
            if resource not in index:
                raise AssertionError(f"{pack} is missing {resource}")
            if not data[payload + index[resource][0]:payload + index[resource][0] + index[resource][1]]:
                raise AssertionError(f"{pack} has an empty {resource}")
    print(f"language pack metadata OK: {pack} ({len(languages)} languages, {len(index)} resources)")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("packs", nargs="+", type=Path)
    args = parser.parse_args()
    for pack in args.packs:
        check_pack(pack)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
