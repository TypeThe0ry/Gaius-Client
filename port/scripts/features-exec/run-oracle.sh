#!/usr/bin/env bash
# Same-order oracle of the Rust write-stage kernel on HotSpot, with a skip list (WP4 slice).
#
# For every <seed>:<x0>,<z0>,<w>,<d> (a w x d region of FULL chunks generated row-major) the script runs
#   hs   FEATURES_MODE=ref   vanilla-code decoration of all steps, the placed features the Rust kernel does not implement
#                            skipped (-Dgaius.features.skipFile)
#   cmp  FEATURES_MODE=fake  kernel=both: the vanilla-code fake kernel answers, the Rust process is compared job by job
#                            (canonical diff text); the per-feature traces of both sides are diffed with tracediff.py
#   e2e  FEATURES_MODE=fake  kernel=exec: the Rust diffs are installed into the real chunks; the 14 compared items and the
#                            POI call log of the final world are compared with hs (cmp.py)
# Env: GAIUS_FEATURES_EXEC_BIN and GAIUS_FEATURES_GFIR are required explicit inputs (their SHA-256 is printed),
# PAR (parallel pairs, default 2), RUN_CMP / RUN_E2E (1/0), TRACE_E2E=1 (retain the installed Rust jobs' trace),
# FULL_CHUNKS (single-event trace chunks "x,z;x,z"),
# TIMEOUT (seconds per JVM run), SKIP_HS=1 (no reference world: only the job-level comparison of the cmp run), MODE (partial|strict, default partial), EXTRA_JVM_ARGS, DUMP=1 (keep the snapshots the kernel
# saw and the vanilla-code reference diffs of the cmp run under <out>/frames/<tag>/{snap,refdiff}).
# usage: run-oracle.sh <profile> <out dir> <seed:x0,z0,w,d>...
set -euo pipefail
[[ $# -ge 3 ]] || { echo "usage: run-oracle.sh <profile> <out dir> <seed:x0,z0,w,d>..." >&2; exit 2; }
PROFILE="$1"; OUT="$2"; shift 2
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
ROOT="$(git -C "$HERE" rev-parse --show-toplevel)"
GEN="$ROOT/port/scripts/worldgen-genorder"
: "${CARGO_TARGET_DIR:?CARGO_TARGET_DIR must point to the stream scratch target directory}"
: "${GAIUS_FEATURES_EXEC_BIN:?GAIUS_FEATURES_EXEC_BIN must be set explicitly to the oracle binary}"
: "${GAIUS_FEATURES_GFIR:?GAIUS_FEATURES_GFIR must be set explicitly to the oracle GFIR image}"
: "${TMP:?TMP must point to the stream scratch directory}"
: "${TEMP:?TEMP must point to the stream scratch directory}"
: "${TMPDIR:?TMPDIR must point to the stream scratch directory}"
[[ -x "$GAIUS_FEATURES_EXEC_BIN" ]] || { echo "missing executable $GAIUS_FEATURES_EXEC_BIN" >&2; exit 1; }
[[ -f "$GAIUS_FEATURES_GFIR" ]] || { echo "missing GFIR image $GAIUS_FEATURES_GFIR" >&2; exit 1; }
sha256sum "$GAIUS_FEATURES_EXEC_BIN" "$GAIUS_FEATURES_GFIR"
PAR="${PAR:-2}"; RUN_CMP="${RUN_CMP:-1}"; RUN_E2E="${RUN_E2E:-1}"; TIMEOUT="${TIMEOUT:-3000}"
BIOME_DUMP_DIR="${BIOME_DUMP_DIR:-}"
BIOME_DUMP_SAMPLES="${BIOME_DUMP_SAMPLES:-16}"
export BIOME_DUMP_DIR BIOME_DUMP_SAMPLES
export GAIUS_FEATURES_EXEC_MODE="${MODE:-partial}"
export GAIUS_FEATURES_PROFILE="$PROFILE"
export RAW_BYTES_REQUIRED=1
export GENORDER_JAVA_OPTS="${GENORDER_JAVA_OPTS:--XX:+UnlockExperimentalVMOptions -XX:hashCode=3}"
mkdir -p "$OUT/hs" "$OUT/cmp" "$OUT/e2e" "$OUT/log" "$OUT/ops" "$OUT/tmp"
[[ -z "$BIOME_DUMP_DIR" ]] || mkdir -p "$BIOME_DUMP_DIR"
SKIP="$OUT/skip.txt"
if [[ "$GAIUS_FEATURES_EXEC_MODE" == partial ]]; then
  "$GAIUS_FEATURES_SKIP_BIN" --gfir "$GAIUS_FEATURES_GFIR" --print-skip > "$SKIP"
else
  : > "$SKIP"
fi
export GENORDER_OUT="${GENORDER_OUT:-$OUT/tmp}"
export GENORDER_RAW_ROOT="${GENORDER_RAW_ROOT:-/dev/shm/gaius-feat/feat-wp9/oracle-raw}"
KERNEL="$HERE/exec-kernel.sh"
jvm() { # tag mode jvm-args seed ops dump [raw dump dir]
  systemd-run --scope --slice=gaius.slice -p MemoryMax=24G -q timeout "$TIMEOUT" \
    env TMP="$TMP" TEMP="$TEMP" TMPDIR="$TMPDIR" FEATURES_MODE="$2" FEATURES_JVM_ARGS="$3" GENORDER_RAW_DUMP_DIR="${7:-}" \
      bash "$GEN/jvm-run.sh" "$PROFILE" "$4" "$5" "$6" > "$OUT/log/$1.log" 2>&1 || true
}
run_one() {
  local pair="$1" seed region x0 z0 w d tag ops
  seed="${pair%%:*}"; region="${pair#*:}"
  IFS=',' read -r x0 z0 w d <<< "$region"
  tag="$seed-$x0-$z0-${w}x${d}"; ops="$OUT/ops/$tag.txt"; : > "$ops"
  # FEATURES for the region and a ring of one chunk around it, FULL (dump) for the region itself
  for ((dz = -1; dz <= d; dz++)); do for ((dx = -1; dx <= w; dx++)); do echo "F $((x0 + dx)) $((z0 + dz))" >> "$ops"; done; done
  for ((dz = 0; dz < d; dz++)); do for ((dx = 0; dx < w; dx++)); do echo "U $((x0 + dx)) $((z0 + dz))" >> "$ops"; done; done
  local common="-Dgaius.features.skipFile=$SKIP -Dgaius.features.supported=*"
  [[ "$GAIUS_FEATURES_EXEC_MODE" != partial ]] && common="-Dgaius.features.supported=*"
  if [[ "${SKIP_HS:-0}" != 1 && ! -s "$OUT/hs/$tag.txt" ]]; then
    jvm "hs-$tag" ref "$common -Dgaius.features.poilog=$OUT/hs/$tag.poilog" "$seed" "$ops" "$OUT/hs/$tag.txt" "$GENORDER_RAW_ROOT/hs-$tag"
  fi
  local dump=""
  [[ "${DUMP:-0}" == 1 ]] && dump="-Dgaius.features.dumpsnap=$OUT/frames/$tag/snap,1 -Dgaius.features.dumpdiff=$OUT/frames/$tag/refdiff"
  if [[ "$RUN_CMP" == 1 ]]; then
    GAIUS_FEATURES_EXEC_TRACE="$OUT/cmp/$tag.rust.trace" GAIUS_FEATURES_EXEC_FULL="${FULL_CHUNKS:-}" \
    jvm "cmp-$tag" fake "$common -Dgaius.features.kernel=both:$KERNEL -Dgaius.features.compare=$OUT/cmp/$tag.compare -Dgaius.features.trace=$OUT/cmp/$tag.jvm.trace ${FULL_CHUNKS:+-Dgaius.features.trace.full=$FULL_CHUNKS} -Dgaius.features.poilog=$OUT/cmp/$tag.poilog -Dgaius.features.report=$OUT/cmp/$tag.report $dump ${EXTRA_JVM_ARGS:-}" "$seed" "$ops" "$OUT/cmp/$tag.txt" "$GENORDER_RAW_ROOT/cmp-$tag"
    [[ "${SKIP_HS:-0}" == 1 ]] || python3 "$GEN/cmp.py" "$OUT/hs/$tag.txt" "$OUT/cmp/$tag.txt" --json "$OUT/cmp/$tag.cmp.json" --raw-a-dir "$GENORDER_RAW_ROOT/hs-$tag" --raw-b-dir "$GENORDER_RAW_ROOT/cmp-$tag" > "$OUT/cmp/$tag.cmp.txt" 2>&1 || true
    python3 "$HERE/trace_filter.py" "$OUT/cmp/$tag.jvm.trace" "$OUT/cmp/$tag.jvm.f.trace"
    python3 "$GEN/tracediff.py" "$OUT/cmp/$tag.jvm.f.trace" "$OUT/cmp/$tag.rust.trace" > "$OUT/cmp/$tag.tracediff.txt" 2>&1 || true
  fi
  if [[ "$RUN_E2E" == 1 ]]; then
    local e2e_trace=""
    [[ "${TRACE_E2E:-0}" == 1 ]] && e2e_trace="$OUT/e2e/$tag.rust.trace"
    GAIUS_FEATURES_EXEC_TRACE="$e2e_trace" GAIUS_FEATURES_EXEC_FULL="${FULL_CHUNKS:-}" \
    jvm "e2e-$tag" fake "$common -Dgaius.features.kernel=exec:$KERNEL -Dgaius.features.poilog=$OUT/e2e/$tag.poilog -Dgaius.features.report=$OUT/e2e/$tag.report -Dgaius.features.jobs=$OUT/e2e/$tag.jobs.csv ${EXTRA_JVM_ARGS:-}" "$seed" "$ops" "$OUT/e2e/$tag.txt" "$GENORDER_RAW_ROOT/e2e-$tag"
    python3 "$GEN/cmp.py" "$OUT/hs/$tag.txt" "$OUT/e2e/$tag.txt" --json "$OUT/e2e/$tag.cmp.json" --raw-a-dir "$GENORDER_RAW_ROOT/hs-$tag" --raw-b-dir "$GENORDER_RAW_ROOT/e2e-$tag" > "$OUT/e2e/$tag.cmp.txt" 2>&1 || true
    for kind in cmp e2e; do
      [[ -f "$OUT/hs/$tag.poilog" && -f "$OUT/$kind/$tag.poilog" ]] && { cmp -s "$OUT/hs/$tag.poilog" "$OUT/$kind/$tag.poilog" && echo "poilog identical" || echo "poilog DIFFERS"; } > "$OUT/$kind/$tag.poicmp"
    done
  fi
  if [[ "$RUN_CMP" == 1 || "$RUN_E2E" == 1 ]]; then
    python3 - "$tag" "$OUT" "$RUN_CMP" "$RUN_E2E" "$w" "$d" <<'PY'
import json, os, sys
tag, out, run_cmp, run_e2e, width, depth = sys.argv[1:]
expected = int(width) * int(depth)
for enabled, kind in ((run_cmp == "1", "cmp"), (run_e2e == "1", "e2e")):
    if not enabled:
        continue
    path = os.path.join(out, kind, tag + ".cmp.json")
    try:
        with open(path, encoding="utf-8") as stream:
            result = json.load(stream)
        if result.get("rawByteChecks") != expected or result.get("rawByteMismatches") != 0:
            raise ValueError("raw byte comparison incomplete or mismatched")
    except (OSError, ValueError, json.JSONDecodeError):
        sys.exit(1)
PY
    if [[ $? == 0 ]]; then
      rm -rf "$GENORDER_RAW_ROOT/hs-$tag" "$GENORDER_RAW_ROOT/cmp-$tag" "$GENORDER_RAW_ROOT/e2e-$tag"
    fi
  fi
  if [[ -n "$BIOME_DUMP_DIR" ]]; then
    [[ "$BIOME_DUMP_SAMPLES" =~ ^[1-9][0-9]*$ ]] || { echo "invalid BIOME_DUMP_SAMPLES=$BIOME_DUMP_SAMPLES" >&2; return 1; }
    local biome_file="$BIOME_DUMP_DIR/$tag.txt"
    local biome_names="$BIOME_DUMP_DIR/$tag.names"
    jvm "biome-$tag" probe \
      "-Dgaius.features.placementProbe=true -Dgaius.features.trace=/dev/null -Dgaius.features.dumpbiomes=$biome_file,$BIOME_DUMP_SAMPLES" \
      "$seed" "$ops" /dev/null
    [[ -s "$biome_file" && -s "$biome_names" ]] || {
      echo "$pair: missing vanilla biome dump or registry names ($biome_file)" >&2
      return 1
    }
  fi
  echo "done $tag"
}
export -f run_one jvm
export PROFILE OUT HERE GEN ROOT SKIP KERNEL TIMEOUT RUN_CMP RUN_E2E EXTRA_JVM_ARGS FULL_CHUNKS DUMP SKIP_HS RAW_BYTES_REQUIRED GENORDER_RAW_ROOT
printf '%s\n' "$@" | xargs -P "$PAR" -I{} bash -c 'run_one {}'
python3 "$HERE/oracle_summary.py" "$OUT" "$@"
