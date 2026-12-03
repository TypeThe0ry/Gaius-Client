#!/usr/bin/env bash
# Builds the worker wasm kernels twice and writes the runtime manifest:
#   <name>.simd.wasm      optimized build, -C target-feature=+simd128
#   <name>.baseline.wasm  the same crate without SIMD, for engines whose WebAssembly.validate
#                         rejects the SIMD probe (port/web/kernels/kernel-runtime.js) or whose
#                         SIMD module fails to compile
#   kernels.json          {schema, kernels: {<name>: {crate, kinds, variants: {simd, baseline}}}}
#
#   port/native/build-wasm-variants.sh [--out DIR] [--features-kernel]
# The 26.3 jsdefault recipe uses ordinary kernels. FEATURES is a separate opt-in.
#
# A kernel is a cdylib crate named crates/gaius-<name>-wasm (gaius-noise-wasm -> "noise") that
# exports memory, alloc and at least one run_<kind>; the kinds are read from the module exports.
# Each build gets its own cargo target directory so the two never invalidate each other.
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
TARGET=wasm32-unknown-unknown
TARGET_ROOT="${CARGO_TARGET_DIR:-$HERE/target}"
OUT=""
features_kernel=0
# The WP9 candidate stages ordinary kernels first; its overlay builds FEATURES explicitly.

while (( $# > 0 )); do
    case "$1" in
        --out) OUT="${2:?--out needs a directory}"; shift 2 ;;
        --features-kernel) features_kernel=1; shift ;;
        *) printf 'usage: %s [--out DIR] [--features-kernel]\n' "$0" >&2; exit 2 ;;
    esac
done

die() {
    printf 'build-wasm-variants: %s\n' "$1" >&2
    exit 1
}

command -v cargo > /dev/null || die "cargo not found"
command -v node > /dev/null || die "node not found (needed to read the module exports)"
rustup target list --installed 2>/dev/null | grep -qx "$TARGET" || die "missing rust target $TARGET (rustup target add $TARGET)"

crates=()
for manifest in "$HERE"/crates/gaius-*-wasm/Cargo.toml; do
    [[ -f "$manifest" ]] || continue
    crate="$(basename -- "$(dirname -- "$manifest")")"
    [[ "$crate" != gaius-png-wasm ]] || continue
    crates+=("$crate")
done
(( ${#crates[@]} > 0 )) || die "no kernel crates (crates/gaius-<name>-wasm)"
packages=()
for crate in "${crates[@]}"; do
    packages+=(-p "$crate")
done

prefix=wasm
features=()
cd "$HERE"
if (( features_kernel )); then
    [[ ${GAIUS_MINECRAFT_VERSION:-26.3} == 26.3 ]] || die 'FEATURES kernel requires 26.3'
    OUT=${OUT:-"$TARGET_ROOT/kernels-features"}
    [[ $(realpath -m -- "$OUT") != "$(realpath -m -- "$TARGET_ROOT/kernels")" ]] || die 'use separate FEATURES output'
    OUT=$(realpath -m -- "$OUT")
    TARGET_ROOT=$(realpath -m -- "$TARGET_ROOT")
    stage=$(mktemp -d)
    trap 'rm -rf -- "$stage"' EXIT
    python3 "$HERE/profiles/26.3/prepare.py" "$stage/port/native"
    cd "$stage/port/native"
    prefix=wasm-features
    features=(--features gaius-worldgen-wasm/features-kernel)
else
    OUT=${OUT:-"$TARGET_ROOT/kernels"}
fi
build() {
    local variant="$1" flags="$2"
    CARGO_TARGET_DIR="$TARGET_ROOT/$prefix-$variant" \
    CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="$flags" \
        "$HERE/../scripts/run-python.sh" "$HERE/cargo-wasm.py" build --release --offline --locked --target "$TARGET" "${packages[@]}" "${features[@]}"
}
build simd "-C target-feature=+simd128"
build baseline "-C target-feature=-simd128"

if (( features_kernel )); then
    # Validate the actual exports before replacing any destination files or manifest.
    node --input-type=module - "$OUT" "$TARGET_ROOT/$prefix" "$TARGET" <<'JS'
import {existsSync, readFileSync, readdirSync} from 'node:fs';
const [out, prefix, target] = process.argv.slice(2);
const required = ['load_features', 'placement', 'features'];
if (existsSync(out) && readdirSync(out).some(p => p.endsWith('.wasm') || p === 'kernels.json')) {
    const kinds = JSON.parse(readFileSync(`${out}/kernels.json`, 'utf8')).kernels?.worldgen?.kinds;
    if (!required.every(k => kinds?.includes(k))) throw new Error('refusing to overwrite non-FEATURES output');
}
for (const variant of ['simd', 'baseline']) {
    const wasm = await WebAssembly.compile(readFileSync(`${prefix}-${variant}/${target}/release/gaius_worldgen_wasm.wasm`));
    const fns = WebAssembly.Module.exports(wasm).filter(e => e.kind === 'function').map(e => e.name);
    for (const k of required) if (!fns.includes(`run_${k}`)) throw new Error(`${variant}: missing run_${k}`);
}
JS
fi

mkdir -p "$OUT"
entries=()
for crate in "${crates[@]}"; do
    name="${crate#gaius-}"
    name="${name%-wasm}"
    name="${name//-/_}"
    artifact="${crate//-/_}.wasm"
    for variant in simd baseline; do
        source="$TARGET_ROOT/$prefix-$variant/$TARGET/release/$artifact"
        [[ -f "$source" ]] || die "missing $source"
        cp -- "$source" "$OUT/$name.$variant.wasm"
    done
    entries+=("$name=$crate")
done

node "$HERE/js/kernel-manifest.mjs" "$OUT" "${entries[@]}"
