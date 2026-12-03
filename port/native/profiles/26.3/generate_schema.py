"""Generate the 26.3 Rust codec table from a local launcher installation."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
# Official launcher version descriptor. This also pins the classpath and its order.
METADATA_SHA256 = "a1831b3e5ffa479c02d88a441794ff0a69813215e5d0e945edf03a99c7608c2e"


def verify(path, algorithm, expected):
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, algorithm).hexdigest()
    if digest != expected:
        raise ValueError(f"{algorithm} mismatch: {path} (got {digest})")
    return path


def classpath(game):
    version = game / "versions/26.3"
    descriptor = version / "26.3.json"
    raw = descriptor.read_bytes()
    if hashlib.sha256(raw).hexdigest() != METADATA_SHA256:
        raise ValueError(f"expected the original 26.3 launcher descriptor: {descriptor}")
    meta = json.loads(raw)
    profile = json.loads((HERE.parents[2] / "versions/26.3.json").read_text())
    jars = [verify(version / "26.3.jar", "sha1", profile["official"]["clientSha1"])]
    for lib in meta["libraries"]:
        if "rules" in lib:  # platform-specific natives/ObjC bridge, unused by server data loading
            continue
        artifact = lib["downloads"]["artifact"]
        jars.append(verify(game / "libraries" / artifact["path"], "sha1", artifact["sha1"]))
    return os.pathsep.join(map(str, jars))


def generate(game, output):
    output = output.absolute()
    parent = output.parent.resolve()
    if parent.is_relative_to(HERE.parents[3]):
        raise ValueError("select a private output directory outside the source tree")
    if os.path.lexists(output):
        raise FileExistsError(f"output already exists: {output}")
    cp = classpath(game.resolve())
    parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=parent) as tmp:
        candidate = Path(tmp) / "schema_data.rs"
        subprocess.run(["java", "-XX:ActiveProcessorCount=4", "-Xmx2g", "--class-path", cp,
                        str(HERE / "CodecSchema.java"), str(candidate)], cwd=tmp, check=True)
        candidate.chmod(0o600)
        os.link(candidate, output)  # publish complete bytes and never clobber an existing file


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("minecraft_dir", type=Path)
    parser.add_argument("output", type=Path, help="new private schema_data.rs outside the source tree")
    args = parser.parse_args()
    try:
        generate(args.minecraft_dir, args.output)
    except subprocess.CalledProcessError as exc:
        parser.exit(1, f"Java codec probe exited {exc.returncode}\n")
    except (ValueError, OSError) as exc:
        parser.exit(1, f"{exc}\n")
