#!/usr/bin/env python3
"""Overlay the eight FEATURES Wasm files on a staged client kernel directory."""

import argparse
import hashlib
import json
import shutil
from pathlib import Path

KERNELS = ("light", "mesher", "noise", "worldgen")
VARIANTS = ("baseline", "simd")
FEATURES_KINDS = {"features", "load_features", "placement"}


def read_manifest(directory: Path) -> dict:
    path = directory / "kernels.json"
    if path.is_symlink():
        raise ValueError(f"not a regular manifest: {path}")
    manifest = json.loads(path.read_text(encoding="utf-8"))
    if manifest.get("schema") != 1 or set(manifest["kernels"]) != set(KERNELS):
        raise ValueError(f"unexpected kernel manifest layout: {path}")
    return manifest


def overlay(features: Path, client: Path) -> None:
    if features.samefile(client):
        raise ValueError("FEATURES and client kernel directories must be different")
    source = read_manifest(features)
    target = read_manifest(client)
    if not isinstance(target.get("scripts"), list):
        raise ValueError("client kernel manifest must contain scripts")
    if not FEATURES_KINDS.issubset(source["kernels"]["worldgen"]["kinds"]):
        raise ValueError("source worldgen is missing FEATURES kinds")

    files = []
    for kernel in KERNELS:
        variants = source["kernels"][kernel]["variants"]
        if set(variants) != set(VARIANTS):
            raise ValueError(f"unexpected variants for {kernel}")
        for variant in VARIANTS:
            name = f"{kernel}.{variant}.wasm"
            metadata = variants[variant]
            src, dst = features / name, client / name
            if metadata["file"] != name:
                raise ValueError(f"unexpected manifest filename for {name}")
            for path in (src, dst):
                if path.is_symlink() or not path.is_file():
                    raise ValueError(f"not a regular kernel file: {path}")
            with src.open("rb") as artifact:
                digest = hashlib.file_digest(artifact, "sha256").hexdigest()
            if src.stat().st_size != metadata["bytes"] or digest != metadata["sha256"]:
                raise ValueError(f"size or SHA-256 mismatch: {src}")
            files.append((src, dst))

    # Validate the complete set before writing any destination file. Retain all
    # metadata outside kernels, including the client runtime script descriptors.
    target["kernels"] = source["kernels"]
    for src, dst in files:
        shutil.copyfile(src, dst)
    (client / "kernels.json").write_text(json.dumps(target, indent=2) + "\n", encoding="utf-8")
    print(f"Overlay complete: {len(files)} FEATURES Wasm files in {client}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("features", type=Path)
    parser.add_argument("client", type=Path)
    args = parser.parse_args()
    try:
        overlay(args.features, args.client)
    except (KeyError, ValueError, TypeError, AttributeError, OSError) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")


if __name__ == "__main__":
    main()
