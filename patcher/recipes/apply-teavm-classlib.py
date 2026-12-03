#!/usr/bin/env python3
"""Reconstruct TeaVM overlays offline; prefetch the 26.3 JSPI sources with jspi --fetch."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from time import sleep
from urllib.error import HTTPError
from urllib.request import Request, urlopen
from zipfile import ZipFile

RECIPES = Path(__file__).resolve().parent
sys.path.insert(0, str(RECIPES.parent / "tools"))
from make_source_patches import apply_script

PACKAGE = "org/teavm/classlib/java"
OVERLAYS = {
    f"{PACKAGE}/nio/TByteOrder": "teavm-byte-order.gpatch",
    f"{PACKAGE}/util/zip/TInflaterInputStream": "teavm-inflater-input-stream.gpatch",
}

WASMGC_263_OVERRIDES = (
    "util/stream/doubleimpl/TDistinctDoubleStreamImpl",
    "util/stream/doubleimpl/TSimpleDoubleStreamSpliterator",
    "util/stream/impl/TDistinctStreamImpl",
    "util/stream/impl/TSimpleStreamSpliterator",
    "util/stream/impl/TSortedStreamImpl",
    "util/stream/impl/TStreamOverSpliterator",
    "util/stream/impl/TStreamOverSpliteratorSupplier",
    "util/stream/intimpl/TDistinctIntStreamImpl",
    "util/stream/intimpl/TSimpleIntStreamSpliterator",
    "util/stream/longimpl/TDistinctLongStreamImpl",
    "util/stream/longimpl/TSimpleLongStreamSpliterator",
    "util/zip/TDeflater",
    "util/zip/TDeflaterOutputStream",
    "util/zip/TInflaterInputStream",
)

# Public Gaius-Client source blobs, not classes. Keep the original source bytes
# (including Apache attribution and javac line numbers) out of the public tree.
JSPI_BLOBS = "https://api.github.com/repos/TypeThe0ry/Gaius-Client/git/blobs/"
JSPI = {
    f"{PACKAGE}/lang/TJspiThreadSupport.java": (
        "747408df8722cb1cbe561d21ebf16275d7635e1b", 40809,
        "7aac4d7f4589e9b66d7a1f68f8282f1b3c7b38696bed984cbdf5f86b43b0b3db"),
    f"{PACKAGE}/util/concurrent/locks/TLockSupport.java": (
        "577d78acb2b3875365eb2f3b1e710752957f912b", 2294,
        "6461650cb9d7302ac3f193a9ebbba1ce7a4398e1e57553e9ce3b3a70530666d7"),
}


def jspi_sources(cache, out=None):
    """Prefetch into cache, or stage both verified files from cache without networking."""
    pending = {}
    for name, (blob, size, digest) in JSPI.items():
        cached = cache / digest
        if cached.exists():
            with cached.open("rb") as stream:
                data = stream.read(size + 1)
        elif out is None:
            request = Request(JSPI_BLOBS + blob + "?format=raw", headers={
                "Accept": "application/vnd.github.raw+json", "X-GitHub-Api-Version": "2022-11-28",
                "User-Agent": "Gaius-classlib-source-recipe",
            })
            for attempt in range(3):
                try:
                    with urlopen(request, timeout=30) as response:
                        data = response.read(size + 1)
                    break
                except HTTPError as error:
                    error.close()
                    if error.code not in (502, 503, 504) or attempt == 2:
                        raise
                    print(f"JSPI source {name}: HTTP {error.code}, retrying", file=sys.stderr)
                    sleep(2 ** attempt)
        else:
            raise ValueError(f"missing {name} in {cache}; run apply-teavm-classlib.py jspi --fetch --cache DIR")
        if len(data) != size or hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"JSPI source SHA-256 or size mismatch: {name}")
        if out is not None or not cached.exists():
            pending[out / name if out is not None else cached] = data

    for path, data in pending.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
            staged = Path(tmp) / "source"
            staged.write_bytes(data)
            staged.replace(path)


def jspi_main(argv):
    parser = argparse.ArgumentParser(description=jspi_sources.__doc__)
    parser.add_argument("--cache", required=True, type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--fetch", action="store_true", help="provision public source pins before an offline build")
    mode.add_argument("--out", type=Path, help="offline output directory for javac")
    args = parser.parse_args(argv)
    jspi_sources(args.cache, args.out)


def verify(path, sha256):
    with path.open("rb") as content:
        if hashlib.file_digest(content, "sha256").hexdigest() != sha256:
            raise ValueError(f"SHA-256 mismatch: {path}")
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--maven-repository", type=Path, required=True)
    parser.add_argument("--vineflower", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--file-streams", action="store_true", help="rebuild the 26.3 file stream overrides")
    parser.add_argument("--hash-set", action="store_true", help="rebuild the 26.3 THashSet for the Gaius THashMap")
    parser.add_argument("--wasmgc-263", action="store_true", help="apply the 26.3 WasmGC class-library source patches")
    parser.add_argument("--source-list", type=Path, help="write the relative Java paths produced by this run")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    lock = json.loads((RECIPES.parent / "toolchain.lock").read_text(encoding="utf-8"))
    tea = lock["teavm"]
    if args.version != tea["version"]:
        raise ValueError(f"TeaVM overlay recipe requires {tea['version']}, got {args.version}")
    relative = f"org/teavm/teavm-classlib/{args.version}/teavm-classlib-{args.version}.jar"
    classlib_pin = next(item for item in tea["artifacts"] if item["path"] == relative)
    source = verify(args.maven_repository / relative, classlib_pin["sha256"])
    vineflower = verify(args.vineflower, lock["vineflower"]["sha256"])

    with tempfile.TemporaryDirectory(prefix="teavm-classlib-recipe-") as work, ZipFile(source) as archive:
        work = Path(work)
        inputs = []
        for classname in OVERLAYS:
            entry = classname + ".class"
            local_class = work / Path(entry).name
            local_class.write_bytes(archive.read(entry))
            inputs.append(local_class)
        decompiled = work / "decompiled"
        decompiled.mkdir()
        subprocess.run(["java", "-Dfile.encoding=UTF-8", "-jar", vineflower,
                        "-ind=    ", "-log=WARN", *inputs, decompiled], check=True)
        results = {}
        for classname, patch in OVERLAYS.items():
            base = (decompiled / (Path(classname).name + ".java")).read_text(encoding="utf-8")
            script = (RECIPES / patch).read_text(encoding="utf-8")
            results[classname] = apply_script(script, base).encode("utf-8")
        source_patches = {}
        if args.file_streams:
            source_patches.update({
                f"{PACKAGE}/io/TFileInputStream": "teavm-file-input-stream.gpatch",
                f"{PACKAGE}/io/TFileOutputStream": "teavm-file-output-stream.gpatch",
                f"{PACKAGE}/io/TInputStreamReader": "teavm-input-stream-reader.gpatch",
            })
        if args.hash_set:
            source_patches[f"{PACKAGE}/util/THashSet"] = "teavm-hash-set.gpatch"
        if args.wasmgc_263:
            for suffix in WASMGC_263_OVERRIDES:
                classname = f"{PACKAGE}/{suffix}"
                source_patches[classname] = f"teavm-wasmgc-26.3/{classname}.gpatch"
            source_patches[f"{PACKAGE}/text/TDecimalFormatParser"] = "teavm-decimal-format-parser.gpatch"
        if source_patches:
            sources_relative = relative.removesuffix(".jar") + "-sources.jar"
            pin = next(pin for pin in lock["mavenRepository"]["artifacts"] if pin["path"] == sources_relative)
            with ZipFile(verify(args.maven_repository / sources_relative, pin["sha256"])) as source_archive:
                for classname, patch in source_patches.items():
                    base = source_archive.read(classname + ".java").decode("utf-8")
                    script = (RECIPES / patch).read_text(encoding="utf-8")
                    results[classname] = apply_script(script, base).encode("utf-8")
        for classname, data in results.items():
            target = args.out / (classname + ".java")
            target.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=target.parent) as tmp:
                staged = Path(tmp) / "source"
                staged.write_bytes(data)
                staged.replace(target)
        if args.source_list is not None:
            args.source_list.write_text("".join(f"{name}.java\n" for name in sorted(results)), encoding="utf-8")


if __name__ == "__main__":
    try:
        if sys.argv[1:2] == ["jspi"]:
            jspi_main(sys.argv[2:])
        else:
            main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"TeaVM classlib recipe: {error}")
