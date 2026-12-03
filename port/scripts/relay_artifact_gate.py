"""Shared validation for the built-in relay declarations shipped in artifacts."""

from __future__ import annotations

import json
import os
from pathlib import Path


def _read_registry(path: Path) -> dict:
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as error:
        raise RuntimeError(f"could not read relay registry: {path}") from error
    if (document.get("kind") != "gaius-relay-registry"
            or document.get("protocolVersion") != 1
            or not isinstance(document.get("nodes"), list)):
        raise RuntimeError(f"relay registry is incompatible: {path}")
    return document


def registry_source(root: Path) -> Path:
    configured = os.environ.get("GAIUS_RELAY_NODES_FILE")
    if configured is None:
        return root / "relay-nodes.json"
    path = Path(configured)
    if not path.is_absolute():
        raise RuntimeError("GAIUS_RELAY_NODES_FILE must be absolute")
    return path


def canonical_nodes(root: Path) -> list[dict]:
    """Read the selected registry; an empty valid table intentionally means no built-ins."""
    return _read_registry(registry_source(root))["nodes"]


def load_nodes(path: Path, root: Path, limit: int = 64) -> list[dict]:
    """Validate a copied registry and retain the canonical built-ins."""
    nodes = _read_registry(path)["nodes"]
    bundled = nodes[:limit]
    # The source-only public tree ships an empty registry. Release acceptance
    # still requires built-in relays via assert_artifact().
    required = canonical_nodes(root)
    if nodes != required:
        raise RuntimeError(f"relay registry differs from repository source: {path}")
    for expected in required:
        if expected not in bundled:
            identity = expected.get("id") or expected.get("url") or "unknown"
            raise RuntimeError(f"relay registry is missing built-in relay {identity}: {path}")
    return required


def assert_artifact(path: Path, root: Path) -> None:
    """Fail a release gate when an HTML artifact has no embedded built-in relay."""
    text = path.read_text(encoding="utf-8")
    if "__gaiusBridgeUrls" not in text:
        raise RuntimeError(f"artifact has no built-in relay declaration: {path}")
    for node in canonical_nodes(root):
        for key in ("id", "name", "url", "priority"):
            value = node.get(key)
            if value is None or json.dumps(value, ensure_ascii=True) not in text:
                raise RuntimeError(f"artifact is missing built-in relay {node.get('id', 'unknown')}: {path}")
