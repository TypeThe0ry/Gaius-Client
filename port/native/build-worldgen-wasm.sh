#!/usr/bin/env bash
# Builds the worldgen kernel twice: an optimized module with SIMD128 and a baseline module
# without it (for engines that cannot validate SIMD). The page picks one with
# GaiusWorldgenJob.pickModule (feature detection).
#
#   port/native/build-worldgen-wasm.sh          build both into target/wasm-worldgen/
#   port/native/build-worldgen-wasm.sh --check  build, then check the exports with node
#   port/native/build-worldgen-wasm.sh --features-only
#     build the opt-in FEATURES pair into target/wasm-worldgen-features/ and check its ABI;
#     default artifacts and release manifests are untouched
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
TARGET=wasm32-unknown-unknown
TARGET_ROOT="${CARGO_TARGET_DIR:-$HERE/target}"
OUT="$TARGET_ROOT/wasm-worldgen"
CRATE=gaius_worldgen_wasm
EXPORTS=(memory alloc dealloc release gaius_abi_version run_load_generator run_biomes run_terrain run_surface run_ore)

check=0
features_only=0
for arg in "$@"; do
    case "$arg" in
        --check) check=1 ;;
        --features-only) features_only=1; check=1 ;;
        *) printf 'usage: %s [--check] [--features-only]\n' "$0" >&2; exit 2 ;;
    esac
done

target_prefix=wg
cargo_features=()
if (( features_only )); then
    OUT="$TARGET_ROOT/wasm-worldgen-features"
    target_prefix=wg-features
    cargo_features=(--features features-kernel)
    EXPORTS+=(run_load_features run_placement run_features)
fi

die() {
    printf 'build-worldgen-wasm: %s\n' "$1" >&2
    exit 1
}

command -v cargo > /dev/null || die "cargo not found"
if (( check )); then
    command -v node > /dev/null || die "node not found (needed for ABI check)"
fi
rustup target list --installed 2>/dev/null | grep -qx "$TARGET" || die "missing rust target $TARGET (rustup target add $TARGET)"

cd "$HERE"
mkdir -p "$OUT"
# Each variant keeps its own target directory so the feature flags never share artifacts.
build() {
    local variant="$1" flags="$2"
    CARGO_TARGET_DIR="$TARGET_ROOT/$target_prefix-$variant" \
        CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="$flags" \
        "$HERE/../scripts/run-python.sh" "$HERE/cargo-wasm.py" build --release --offline --locked --target "$TARGET" -p gaius-worldgen-wasm "${cargo_features[@]}"
    cp "$TARGET_ROOT/$target_prefix-$variant/$TARGET/release/$CRATE.wasm" "$OUT/$CRATE.$variant.wasm"
    printf '%-36s %8d bytes\n' "$CRATE.$variant.wasm" "$(wc -c < "$OUT/$CRATE.$variant.wasm")"
}
build simd "-C target-feature=+simd128"
build baseline "-C target-feature=-simd128"

if (( check )); then
    for variant in simd baseline; do
        node -e '
            const fs = require("fs");
            const [file, ...wanted] = process.argv.slice(1);
            const module = new WebAssembly.Module(fs.readFileSync(file));
            const names = WebAssembly.Module.exports(module).map((e) => e.name).sort();
            const expected = wanted.sort();
            if (JSON.stringify(names) !== JSON.stringify(expected)) {
                console.error(file + ": export set differs; expected " + expected.join(", ") + "; got " + names.join(", "));
                process.exit(1);
            }
            if (WebAssembly.Module.imports(module).length) { console.error(file + ": unexpected imports"); process.exit(1); }
            console.log(file + ": exports ok");
        ' "$OUT/$CRATE.$variant.wasm" "${EXPORTS[@]}"
    done
fi
