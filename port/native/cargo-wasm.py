"""Run Cargo for the PNG and shader translator Wasm builds with stable registry paths."""
import json
import os
from pathlib import Path
import subprocess
import sys


def source_path_label(receipt):
    if receipt is None:
        return "/out/build/cargo"
    with open(receipt, encoding="utf-8") as stream:
        data = json.load(stream)
    label = data.get("compilerSourcePathLabel") if isinstance(data, dict) else None
    # rustc splits the remap at the last '='. Control characters can also
    # delimit encoded flags. Keep the RHS a single literal, never a path lookup.
    if not isinstance(label, str) or not label or "=" in label or not label.isprintable():
        raise ValueError("invalid compilerSourcePathLabel")
    return label


def main(args):
    env = os.environ.copy()
    cargo_home = Path(env.get("CARGO_HOME") or Path.home() / ".cargo").resolve()
    env["CARGO_HOME"] = str(cargo_home)
    try:
        label = source_path_label(env.get("GAIUS_RUST_BUILD_PROVENANCE"))
    except (OSError, ValueError) as exc:
        print(f"cargo-wasm: invalid GAIUS_RUST_BUILD_PROVENANCE: {exc}", file=sys.stderr)
        return 2
    remap = f"--remap-path-prefix={cargo_home}={label}"
    # Global rustflags take precedence over target configuration. Preserve their
    # argument boundaries even when the registry lives in a directory with spaces.
    if "CARGO_ENCODED_RUSTFLAGS" in env or "RUSTFLAGS" in env:
        if "CARGO_ENCODED_RUSTFLAGS" in env:
            flags = env["CARGO_ENCODED_RUSTFLAGS"]
        else:
            flags = "\x1f".join(env["RUSTFLAGS"].split())
        env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(filter(None, [flags, remap]))
        config = []
    else:
        # A target array also keeps the translator's existing +simd128 flags.
        config = ["--config", "target.wasm32-unknown-unknown.rustflags=" + json.dumps([remap], ensure_ascii=False)]
    return subprocess.run(["cargo", *config, *args], env=env).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
