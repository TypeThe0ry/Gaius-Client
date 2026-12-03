#!/usr/bin/env python3
"""Generate the locked asset selection using the live browser selectors and a pinned local index."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]
LOCK = ROOT / "patcher/local-metadata.lock"
SLOT = "patcher/asset-selection.json"
DESCRIPTION = ("Asset objects the browser build packs. Mirrors the selection in "
               "port/scripts/fetch-version.sh; keep the two in step until that script reads this file.")


def serialize_selection(plan):
    # The Java consumer's frozen policy uses inline prefix records and one key per line.
    exact = ",\n".join(f"    {json.dumps(path)}" for path in plan["exact"])
    prefixes = ",\n".join("    " + json.dumps(rule) for rule in plan["prefixes"])
    return ("{\n" + f'  "description": {json.dumps(DESCRIPTION)},\n'
            + f'  "exact": [\n{exact}\n  ],\n  "prefixes": [\n{prefixes}\n  ]\n}}\n').encode("utf-8")


def generate_selection(index_path, profile_path, lock_path):
    profile = json.loads(profile_path.read_bytes())
    official = profile["official"]
    accepted = {official["assetIndexSha1"], *official.get("assetIndexSha1Alternates", [])}
    index_bytes = index_path.read_bytes()
    index_sha = hashlib.sha1(index_bytes).hexdigest()
    if index_sha not in accepted:
        raise ValueError(f"asset index SHA-1 mismatch for profile {profile['id']}: {index_path}")

    run = subprocess.run(["bash", str(ROOT / "port/scripts/fetch-version.sh"), "--asset-selection-plan", "-"],
                         input=index_bytes, stdout=subprocess.PIPE, check=True)
    policy = json.loads(run.stdout)
    policy_bytes = serialize_selection(policy)
    policy_sha = hashlib.sha256(policy_bytes).hexdigest()
    expected = json.loads(lock_path.read_bytes())[SLOT]
    if policy_sha != expected:
        raise ValueError(f"generated asset selection SHA-256 mismatch: expected {expected}, got {policy_sha}")
    objects = json.loads(index_bytes)["objects"]
    selected = set(policy["exact"])
    for path in selected:
        if path not in objects:
            raise ValueError(f"asset index lacks a required exact selection: {path}")
    prefixes = [(rule["prefix"], rule.get("suffix", "")) for rule in policy["prefixes"]]
    selected.update(path for path in objects
                    if any(path.startswith(prefix) and path.endswith(suffix) for prefix, suffix in prefixes))
    for path in selected:
        if not re.fullmatch(r"[a-f0-9]{40}", objects[path]["hash"]):
            raise ValueError(f"asset index has an invalid object hash: {path}")
    return policy_bytes, profile["id"], len(selected), policy_sha


def generate(index_path, profile_path, output, lock_path=LOCK):
    policy, profile, count, sha256 = generate_selection(index_path, profile_path, lock_path)
    output.parent.mkdir(parents=True, exist_ok=True)
    # Install atomically without clobbering an existing policy or racing another worker.
    fd, name = tempfile.mkstemp(dir=output.parent, prefix=".asset-selection-")
    temporary = Path(name)
    try:
        with os.fdopen(fd, "wb") as file:
            file.write(policy)
        try:
            os.link(temporary, output)
        except FileExistsError:
            if output.is_symlink() or output.read_bytes() != policy:
                raise ValueError(f"existing asset selection differs: {output}") from None
    finally:
        temporary.unlink()
    return profile, count, sha256


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", required=True, type=Path, help="pinned version profile JSON")
    parser.add_argument("--index", required=True, type=Path, help="local official asset index JSON")
    parser.add_argument("--output", required=True, type=Path, help="output path under the local metadata directory")
    args = parser.parse_args()
    try:
        profile, count, sha256 = generate(args.index, args.profile, args.output)
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        parser.exit(2, f"asset selection: {error}\n")
    print(f"ASSET_SELECTION_OK profile={profile} selected={count} sha256={sha256}")


if __name__ == "__main__":
    main()
