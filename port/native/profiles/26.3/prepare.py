"""Materialize only changed project Rust files in a fresh Cargo workspace."""

import os
from pathlib import Path
import shutil
import subprocess
import sys


def prepare(dest: Path) -> None:
    patch = Path(__file__).resolve().with_name("runtime.patch")
    native = patch.parents[2]
    dest.mkdir(parents=True, exist_ok=False)
    (dest.parent / "versions").symlink_to(native.parent / "versions", target_is_directory=True)
    for name in ("Cargo.toml", "Cargo.lock"):
        (dest / name).symlink_to(native / name)

    # Share unchanged crates and modules; no fixtures, tests or tools are copied.
    # A scratch directory may itself be inside a Git worktree. Never operate on its index.
    git = ["git", "apply", "--no-index"]
    env = dict(os.environ, GIT_CEILING_DIRECTORIES=str(dest.resolve().parent))
    stats = subprocess.check_output([*git, "--numstat", str(patch)], cwd=dest, env=env, text=True)
    changed = {Path(row.split("\t")[2]) for row in stats.splitlines()}
    if not changed or any(p.parts[:1] != ("crates",) or ".." in p.parts or
                          len(p.parts) < 4 or p.parts[2] != "src" or p.suffix != ".rs" for p in changed):
        raise ValueError("profile must modify existing crate Rust sources")

    def materialize(path: Path) -> None:
        if path in changed:
            shutil.copyfile(native / path, dest / path)
        elif any(path in p.parents for p in changed):
            (dest / path).mkdir()
            for child in (native / path).iterdir():
                materialize(path / child.name)
        else:
            (dest / path).symlink_to(native / path, target_is_directory=(native / path).is_dir())

    materialize(Path("crates"))
    subprocess.run([*git, str(patch)], cwd=dest, env=env, check=True)


if __name__ == "__main__":
    prepare(Path(sys.argv[1]))
