#!/usr/bin/env bash
# Materialize a verified local Rustup mirror. Rustup itself never resolves remote artifacts.
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
lock=$root/patcher/toolchain.lock
output=${1:?expected selfbuild output directory}
rust=$(jq -er '.wasm.kernel.rustc | select(test("^[0-9]+\\.[0-9]+\\.[0-9]+$"))' "$lock")
scratch=$(mktemp -d -- "$output/.rust-dist.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
mirror=$scratch/mirror
mkdir -p -- "$mirror/dist"

fetch_pin() {
    local role=$1 expected=$2 pin url bytes sha path
    pin=$(jq -ec --arg role "$role" '.wasm.kernel.rustupLinuxX64[$role]' "$lock")
    url=$(jq -er '.url' <<<"$pin")
    bytes=$(jq -er '.bytes | select(type == "number" and . > 0 and floor == .)' <<<"$pin")
    sha=$(jq -er '.sha256 | select(test("^[0-9a-f]{64}$"))' <<<"$pin")
    case $url in
        "https://static.rust-lang.org/dist/$expected") ;;
        https://static.rust-lang.org/dist/????-??-??/"$expected")
            [[ $role != manifest && $url =~ /dist/[0-9]{4}-[0-9]{2}-[0-9]{2}/ ]] || return 1 ;;
        *) echo "Invalid Rust download URL for $role" >&2; return 1 ;;
    esac
    path=$mirror/${url#https://static.rust-lang.org/}
    mkdir -p -- "$(dirname -- "$path")"
    curl --disable --fail --silent --show-error --location --max-redirs 0 --proto '=https' \
        --connect-timeout 15 --speed-limit 1024 --speed-time 45 --retry 2 --max-filesize "$bytes" \
        --output "$path" -- "$url"
    [[ $(stat -c %s -- "$path") == "$bytes" ]] || { echo "Rust artifact size mismatch: $role" >&2; return 1; }
    printf '%s  %s\n' "$sha" "$path" | sha256sum --check --strict
}

manifest=channel-rust-$rust.toml
fetch_pin manifest "$manifest"
fetch_pin rustc "rustc-$rust-x86_64-unknown-linux-gnu.tar.xz"
fetch_pin cargo "cargo-$rust-x86_64-unknown-linux-gnu.tar.xz"
fetch_pin hostStd "rust-std-$rust-x86_64-unknown-linux-gnu.tar.xz"
fetch_pin wasmStd "rust-std-$rust-wasm32-unknown-unknown.tar.xz"

mirror_uri=$(python3 -I -B - "$mirror" "$manifest" <<'PY'
from pathlib import Path
import re
import sys

mirror = Path(sys.argv[1]).resolve()
manifest = mirror / 'dist' / sys.argv[2]
base = mirror.as_uri()
text = manifest.read_text(encoding='utf-8')

# Make every package URL local, including those outside the minimal profile.
# A component absent from the verified mirror must fail instead of hitting the network.
def local_url(match):
    prefix, url = match.groups()
    origin = 'https://static.rust-lang.org/dist/'
    if not url.startswith(origin):
        raise SystemExit('Unexpected package origin in the locked Rust manifest')
    return f'{prefix}"{base}/dist/{url[len(origin):]}"'

manifest.write_text(re.sub(r'^(\w*url\s*=\s*)"([^"\r\n]+)"$', local_url, text, flags=re.M), encoding='utf-8')
print(base)
PY
)
(cd -- "$mirror/dist" && sha256sum "$manifest" > "$manifest.sha256")
RUSTUP_DIST_SERVER="$mirror_uri" RUSTUP_UPDATE_ROOT="$mirror_uri" \
    rustup toolchain install "$rust" --profile minimal --target wasm32-unknown-unknown --no-self-update
