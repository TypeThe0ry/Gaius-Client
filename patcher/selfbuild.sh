#!/usr/bin/env bash
# Build the full local release from the player's official launcher installation.
set -euo pipefail

usage() {
    cat >&2 <<USAGE
Usage: $0 {26.3|26.2|1.21.11} --minecraft-dir DIR --out DIR [--accept-terms] [--offline] [--relay-nodes FILE | --no-relay-nodes]
       $0 {26.3|26.2|1.21.11} --provision --out DIR [--relay-nodes FILE | --no-relay-nodes]
USAGE
}
if [[ ${1-} == --help ]]; then usage; exit 0; fi
if [[ $# -lt 1 ]]; then usage; exit 2; fi
version=$1
shift
case $version in 26.3|26.2|1.21.11) ;; *) usage; exit 2 ;; esac

root=$(cd -- "$(dirname -- "$0")/.." && pwd)
source "$root/port/scripts/version-profile.sh"
launcher= output= provision_only=false offline=false terms=() relay=()
while (($#)); do
    case $1 in
        --relay-nodes) ((${#relay[@]} == 0 && $# >= 2)) || { usage; exit 2; }
            relay=(--relay-nodes "$(realpath -e -- "$2")"); shift 2 ;;
        --no-relay-nodes) ((${#relay[@]} == 0)) || { usage; exit 2; }
            relay=(--no-relay-nodes); shift ;;
        --provision) provision_only=true; shift ;;
        --offline) offline=true; shift ;;
        --accept-terms) terms=(--accept-terms); shift ;;
        --minecraft-dir) launcher=$(realpath -e -- "${2:?missing launcher directory}"); shift 2 ;;
        --out) output=$(realpath -m -- "${2:?missing output directory}"); shift 2 ;;
        *) usage; exit 2 ;;
    esac
done
if [[ -z $output || ( $provision_only == true && ( -n $launcher || $offline == true ) ) \
        || ( $provision_only == false && -z $launcher ) ]]; then
    usage; exit 2
fi
if [[ $output == "$root" || $root == "$output/"* || $output == "$root/"* \
        || ( -n $launcher && ( $output == "$launcher" || $launcher == "$output/"* || $output == "$launcher/"* ) ) ]]; then
    printf 'The output must be outside the source and launcher trees.\n' >&2
    exit 2
fi
if [[ $offline == false ]]; then
    if [[ ${GAIUS_BUILD_OFFLINE:-false} == true ]]; then
        echo 'GAIUS_BUILD_OFFLINE=true requires an already provisioned output and --offline.' >&2
        exit 2
    fi
    if [[ $provision_only == false && ${GAIUS_RUST_ONLINE:-false} != true ]]; then
        echo 'Rust provisioning requires --provision or GAIUS_RUST_ONLINE=true. Use --offline with an already provisioned output.' >&2
        exit 2
    fi
fi
if [[ $offline == true ]]; then
    [[ -d $output/work ]] || { printf 'Provision tools in %s first.\n' "$output" >&2; exit 2; }
else
    mkdir -p -- "$(dirname -- "$output")"
    (umask 077 && mkdir -- "$output")
fi
lock=$root/patcher/toolchain.lock
if ! jq -e '.wasm.shader.distribution.status == "published"' "$lock" >/dev/null; then
    printf '%s requires the verified public shader Release asset; its distribution lock is not published.\n' "$version" >&2
    exit 1
fi
if [[ $offline == true ]]; then relay+=(--offline); fi
python3 -I -B "$root/patcher/tools/relay_input.py" --out "$output" "${relay[@]}"
export GAIUS_RELAY_NODES_FILE="$output/relay-nodes.json"
# Use the same V8 for the provision checks, Java children and offline Wasm validation.
[[ $(uname -sm) == 'Linux x86_64' ]] || { echo 'selfbuild requires Linux x86-64' >&2; exit 1; }
node_version=$(jq -er '.node.version' "$lock")
node_pin=$(jq -ec '.node.distributions["linux-x64"]' "$lock")
node_sha=$(jq -er '.binarySha256' <<<"$node_pin")
node_bin="$output/work/tools/node/bin"
if [[ $offline == false ]]; then
    (
        tmp=$(mktemp -d -- "$output/node.XXXXXXXX")
        trap 'rm -rf -- "$tmp"' EXIT
        cd -- "$tmp"
        archive=$(jq -er '.file' <<<"$node_pin")
        bytes=$(jq -er '.bytes' <<<"$node_pin")
        url=$(jq -er '.url' <<<"$node_pin")
        archive_sha=$(jq -er '.sha256' <<<"$node_pin")
        curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
            --max-filesize "$bytes" --output "$archive" -- "$url"
        [[ $(stat -c %s -- "$archive") == "$bytes" ]] || { echo 'Node archive size mismatch' >&2; exit 1; }
        printf '%s  %s\n' "$archive_sha" "$archive" | sha256sum --check --strict
        tar -xJOf "$archive" "${archive%.tar.xz}/bin/node" > node
        printf '%s  node\n' "$node_sha" | sha256sum --check --strict
        chmod 755 node
        mkdir -p -- "$node_bin"
        mv -- node "$node_bin/node"
    )
else
    (cd -- "$node_bin" && printf '%s  node\n' "$node_sha" | sha256sum --check --strict)
fi
[[ $("$node_bin/node" --version) == "v$node_version" ]] || { echo "Expected Node v$node_version" >&2; exit 1; }
export PATH="$node_bin:$PATH"

rust=$(jq -er '.wasm.kernel.rustc | select(test("^[0-9]+\\.[0-9]+\\.[0-9]+$"))' "$lock")
export RUSTUP_HOME="$output/rustup" CARGO_HOME="$output/cargo" RUSTUP_TOOLCHAIN="$rust"
# Any later Rustup proxy invocation must also fail locally if the toolchain is absent.
export RUSTUP_DIST_SERVER=file:///dev/null RUSTUP_UPDATE_ROOT=file:///dev/null
args=(--profiles "$root/port/versions" --work-root "$output/work")
patcher=("${GAIUS_BOOTSTRAP_JAVA:-java}" "$root/patcher/GaiusPatcher.java")

export GAIUS_JSPI_SOURCE_CACHE="$output/work/tools/jspi-sources"
export GAIUS_COLLECTIONS_263_CACHE="$output/work/tools/collections-sources"
if [[ $version == 26.3 ]]; then
    export GAIUS_SHADER_PROFILE=jsdefault-26.3
fi
if [[ $offline == false ]]; then
    if [[ $version == 26.3 ]]; then
        bash "$root/patcher/recipes/provision-shader-263.sh" "$output/work/tools"
    fi
    python3 -I -B "$root/patcher/recipes/apply-teavm-classlib.py" jspi --fetch --cache "$GAIUS_JSPI_SOURCE_CACHE"
    python3 -I -B "$root/patcher/recipes/collections-modern-263.py" --fetch --cache "$GAIUS_COLLECTIONS_263_CACHE"
fi
if [[ $offline == false ]]; then
    cargo_lock_sha=$(jq -er '.wasm.kernel.cargoLockSha256 | select(test("^[0-9a-f]{64}$"))' "$lock")
    if [[ $(gaius_sha256_file "$root/port/native/Cargo.lock") != "$cargo_lock_sha" ]]; then
        echo 'Cargo.lock SHA-256 mismatch against toolchain.lock.' >&2
        exit 1
    fi
    bash "$root/patcher/recipes/provision-rust.sh" "$output"
    CARGO_NET_OFFLINE=false cargo fetch --locked --manifest-path "$root/port/native/Cargo.toml" --target wasm32-unknown-unknown
    "${patcher[@]}" tools install "${args[@]}" --json-progress
    if [[ $version == 1.21.11 ]]; then
        # Mojang does not install client mappings in the launcher. Use the official object pin.
        hash=$(jq -er '.official.clientMappingsSha1 | select(test("^[0-9a-f]{40}$"))' "$root/port/versions/$version.json")
        gaius_mojang_curl "https://piston-data.mojang.com/v1/objects/$hash/client.txt" \
            --output "$output/mappings.download"
        printf '%s  %s\n' "$hash" "$output/mappings.download" | sha1sum --check --status
        mv -- "$output/mappings.download" "$output/mappings.txt"
    fi
fi
if [[ $provision_only == true ]]; then exit 0; fi

if [[ $version == 1.21.11 ]]; then args+=(--mappings "$output/mappings.txt"); fi
export GAIUS_TEAVM_MAX_HEAP="${GAIUS_TEAVM_MAX_HEAP:-24g}"
exec "${patcher[@]}" build "$version" "${args[@]}" "${terms[@]}" --minecraft-dir "$launcher" --offline \
    --strict-kernel --relay-nodes "$output/relay-nodes.json" --out "$output/result"
