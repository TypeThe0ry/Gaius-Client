#!/usr/bin/env bash
# Prepare WasmGC resource roots from an already staged, verified launcher profile.
set -euo pipefail

if [[ $# != 1 || ! $1 =~ ^(26\.3|26\.2|1\.21\.11)$ ]]; then
    printf 'Usage: %s {26.3|26.2|1.21.11}\n' "$0" >&2
    exit 2
fi
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
scripts="$root/port/scripts"
profile=$1
: "${GAIUS_BUILD_ROOT:?profile-scoped resource output required}" \
  "${GAIUS_DIST_DIRECTORY:?profile-scoped resource dist required}" \
  "${GAIUS_OVERLAY_DIRECTORY:?prepared profile overlay required}"
export GAIUS_VERSION_PROFILE_PATH="versions/$profile.json"
export GAIUS_PREPARE_ONLY=true GAIUS_SKIP_OVERLAY_BUILD=true GAIUS_SKIP_COMPRESSION=true
export GAIUS_ASSETS_OFFLINE=true GAIUS_MAVEN_OFFLINE=true GAIUS_BUILD_OFFLINE=true
export GAIUS_TEAVM_TARGET=js

"$scripts/build-teavm.sh"
"$scripts/build-teavm-server-worker.sh"

list=dev/gaius/browser/minecraft-resources.txt
for path in "$GAIUS_BUILD_ROOT/generated-resources/$list" \
    "$GAIUS_BUILD_ROOT/server-worker/generated-resources/$list" \
    "$GAIUS_DIST_DIRECTORY/vanilla-assets.pack.gz"; do
    [[ -s $path ]] || { printf 'Missing prepared WasmGC input: %s\n' "$path" >&2; exit 1; }
done
printf 'GAIUS_WASMGC_RESOURCE_ROOT=%s\nGAIUS_WASMGC_RESOURCE_DIST=%s\n' \
    "$GAIUS_BUILD_ROOT" "$GAIUS_DIST_DIRECTORY"
