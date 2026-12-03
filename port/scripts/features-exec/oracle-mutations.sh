#!/usr/bin/env bash
# The oracle must see a wrong kernel: runs the skip-list oracle with the `mutate` build of the Rust kernel and one named
# mutation hook (GAIUS_FEATURES_MUTANT reaches the child process through the JVM) per run, and prints per mutant the job
# level result (jobs identical / mismatching) and, with E2E=1, whether the final world still equals the reference.
# usage: oracle-mutations.sh <profile> <out dir> <mutant-binary> <seed:x0,z0,w,d> -- <mutant>...
set -euo pipefail
[[ $# -ge 6 ]] || { echo "usage: oracle-mutations.sh <profile> <out dir> <mutant-binary> <seed:x0,z0,w,d> -- <mutant>..." >&2; exit 2; }
PROFILE="$1"; OUT="$2"; BIN="$3"; REGION="$4"; shift 5
[[ "$1" == "--" ]] || { echo "missing -- before mutant names" >&2; exit 2; }
shift
[[ -x "$BIN" ]] || { echo "missing executable $BIN" >&2; exit 1; }
: "${GAIUS_FEATURES_GFIR:?GAIUS_FEATURES_GFIR must be set explicitly for mutation oracle}"
[[ -f "$GAIUS_FEATURES_GFIR" ]] || { echo "missing GFIR image $GAIUS_FEATURES_GFIR" >&2; exit 1; }
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
mkdir -p "$OUT"
for m in "$@"; do
  dir="$OUT/$m"
  rm -rf "$dir"
  GAIUS_FEATURES_EXEC_BIN="$BIN" GAIUS_FEATURES_GFIR="$GAIUS_FEATURES_GFIR" ORACLE_ALLOW_MISMATCH=1 GAIUS_FEATURES_MUTANT="$m" SKIP_HS="${SKIP_HS:-1}" RUN_E2E="${E2E:-0}" PAR=1 \
    bash "$HERE/run-oracle.sh" "$PROFILE" "$dir" "$REGION" > "$dir.out" 2>&1
  summary="$(grep -E '^[-0-9]+:' "$dir.out" | head -1 | cut -c1-260 || true)"
  echo "$m: $summary"
done
