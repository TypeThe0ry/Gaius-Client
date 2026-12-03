#!/usr/bin/env bash
# Provision the 26.3 shader profile from the public Linux SDK and source pins.
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
lock=$root/patcher/toolchain.lock
tools=$(realpath -e -- "${1:?expected selfbuild work/tools directory}")
node=$tools/node/bin/node
[[ -x $node ]] || { echo 'Provision the locked Node binary first.' >&2; exit 1; }

scratch=$(mktemp -d -- "$tools/.shader-263.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
cd -- "$scratch"
fetch_locked() {
    local pin=$1 target=$2 bytes sha url
    bytes=$(jq -er '.bytes' <<<"$pin")
    sha=$(jq -er '.sha256' <<<"$pin")
    url=$(jq -er '.url' <<<"$pin")
    curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --connect-timeout 15 --speed-limit 1024 --speed-time 45 --retry 2 --max-filesize "$bytes" --output "$target" -- "$url"
    [[ $(stat -c %s -- "$target") == "$bytes" ]] || { echo "$target size mismatch" >&2; exit 1; }
    printf '%s  %s\n' "$sha" "$target" | sha256sum --check --strict
}
sdk_pin=$(jq -ec '.wasm.shader.sdk.downloads | map(select(.platform == "linux-x64")) | select(length == 1) | .[0]' "$lock")
loader_pin=$(jq -ec '.wasm.shader | select(.distribution.status == "published") | .prebuiltArchive + {url: .distribution.archiveUrl}' "$lock")
printf '%s  %s\n' "$(jq -er '.wasm.shader.pinsSha256' "$lock")" "$root/port/wasm/shader-toolchain/pins.env" | sha256sum --check --strict
fetch_locked "$sdk_pin" sdk.tar.xz
fetch_locked "$loader_pin" loader.zip

# Layout expected by build-wasm-shader-toolchain.sh --emsdk. Node was verified by selfbuild.
mkdir -p sdk/upstream tmp
tar -xJf sdk.tar.xz --strip-components=1 --no-same-owner -C sdk/upstream
[[ -x sdk/upstream/emscripten/emcc && -x sdk/upstream/bin/clang ]] || { echo 'Unexpected Linux SDK layout' >&2; exit 1; }
# emsdk installation writes the release version over the raw build's -git label
# (emsdk.py Tool.install). The build recipe also checks the compiler commit.
release=$(jq -er '.wasm.shader.sdk.emscripten' "$lock")
version_file=sdk/upstream/emscripten/emscripten-version.txt
[[ $(<"$version_file") == "$release-git" ]] || { echo 'Unexpected raw SDK version' >&2; exit 1; }
printf '"%s"\n' "$release" > "$version_file"
cat > sdk/.emscripten <<'CFG'
NODE_JS = '$CFGDIR/../../node/bin/node'
LLVM_ROOT = '$CFGDIR/upstream/bin'
BINARYEN_ROOT = '$CFGDIR/upstream'
EMSCRIPTEN_ROOT = '$CFGDIR/upstream/emscripten'
CFG
jobs=$(nproc)
if ((jobs > 16)); then jobs=16; fi
# New source/build trees and compiler cache for every run, independent of the caller's SDK.
env -i PATH="$tools/node/bin:$PATH" LC_ALL=C TMPDIR="$scratch/tmp" EM_CACHE="$scratch/cache" \
    GAIUS_BUILD_OFFLINE="${GAIUS_BUILD_OFFLINE:-false}" GAIUS_SHADER_SOURCE_ONLINE="${GAIUS_SHADER_SOURCE_ONLINE:-false}" \
    https_proxy="${https_proxy:-${HTTPS_PROXY:-}}" no_proxy="${no_proxy:-${NO_PROXY:-}}" \
    bash "$root/port/scripts/build-wasm-shader-toolchain.sh" --jsdefault-26.3 "$scratch/loader.zip" \
    --emsdk "$scratch/sdk" --work "$scratch/work" --out "$tools/shader-jsdefault-26.3" --jobs "$jobs"
