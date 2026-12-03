#!/usr/bin/env bash
# Prepare the FEATURES overlay and Wasm-only 26.3 staging for a candidate train.
set -euo pipefail

here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
case "${1:-}:$#" in
  kernels:2)
    train=$2
    features_dir="$train/kernels-features-out"
    mkdir -- "$features_dir"
    bash "$here/../native/build-wasm-variants.sh" --features-kernel --out "$features_dir"
    python3 "$here/overlay-features-kernels.py" "$features_dir" "$train/dist/wasm-26.3-client/kernels"
    ;;
  stage:4)
    train=$2 staged=$3 scratch=$4
    mkdir -- "$staged" "$scratch"
    python3 "$here/stage-train.py" "$train" --profile 26.3 --js-role missing \
      --output "$staged" --scratch "$scratch"
    jq -e '.pending == [] and (.profiles | length == 1 and
      .[0].profile == "26.3" and .[0].jsRole == "missing" and
      .[0].jsFallbackIncluded == false and .[0].frozenJsSource == null)' "$staged/STAGED.txt"
    ;;
  *)
    printf 'Usage: %s kernels TRAIN | stage TRAIN NEW_STAGED NEW_SCRATCH\n' "$0" >&2
    exit 2
    ;;
esac
