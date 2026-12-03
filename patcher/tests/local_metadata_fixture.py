"""Create a pinned, synthetic metadata directory for Patcher CLI tests."""

import hashlib
import json
import os
from pathlib import Path


ASSET_RULES = Path(__file__).with_name("fixtures") / "fixture-asset-rules.json"


def local_metadata_env(source, directory, *, versions=()):
    """Return the child environment for a temporary source tree and its metadata.

    Build preflight and manifest verification check the pins but do not parse
    the build metadata. These stubs are only for testing those code paths.
    """
    files = {"patcher/asset-selection.json": ASSET_RULES.read_bytes()}
    if versions:
        files["port/native/kernel-mirror.toml"] = b"# test fixture\n"
    for version in versions:
        profile = json.loads((source / "port" / "versions" / f"{version}.json").read_bytes())
        files[f"apps/bridge/protocols/{profile['protocolVersion']}.json"] = b"{}\n"
        for name, content in (
            ("kernel-mirror.lock", b"# test fixture\n"),
            ("patch-manifest.js.json", b"{}\n"),
            ("patch-manifest.wasmgc.json", b"{}\n"),
            ("spi.fingerprint", b"test fixture\n"),
            ("usage.lock", b"{}\n"),
        ):
            files[f"port/mc/profiles/{version}/{name}"] = content

    pins = {}
    for logical_path, content in files.items():
        target = directory / logical_path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)
        pins[logical_path] = hashlib.sha256(content).hexdigest()
    lock = source / "patcher" / "local-metadata.lock"
    lock.parent.mkdir(parents=True, exist_ok=True)
    lock.write_text(json.dumps(pins), encoding="utf-8")
    return {**os.environ, "GAIUS_LOCAL_METADATA_DIR": str(directory)}
