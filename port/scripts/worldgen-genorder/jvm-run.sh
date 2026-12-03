#!/usr/bin/env bash
# usage: jvm-run.sh <profile> <seed> <ops.txt> <dump.txt> [--patched <classes dir>]
# HotSpot side of the same-order worldgen experiment: the vanilla jar of <profile> (port/work/<profile>), the
# seed-parity harness in genorder mode and GenOrder263 (the request loop and dump shared with the Wasm server).
# --patched puts the given directory of patched worldgen classes (and their Gaius helper classes) in front of
# the vanilla jar, like worldgen-seed-parity.mjs --patched does.
# Env: GENORDER_OUT (scratch root, default <repo>/port/target/worldgen-genorder), JAVA_HOME.
# FEATURES_MODE=ref|split|fake runs the FEATURES suffix handoff diagnostic (WP10 prototype; scripts in port/scripts/features-handoff):
# a JVM agent calls dev.gaius.browser.kernel.worldgen.FeaturesHotSpot263 from ChunkGenerator.applyBiomeDecoration; extra -D flags in
# FEATURES_JVM_ARGS (gaius.features.report/.jobs/.trace/.mutate/.fault/.unsupported/.warmup).
set -euo pipefail
PROFILE="$1"; SEED="$2"; OPS="$3"; DUMP="$4"; shift 4
PATCHED=""
if [[ "${1:-}" == --patched ]]; then PATCHED="$2"; fi
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
WORK="$REPO/port/work/$PROFILE"
OUT="${GENORDER_OUT:-$REPO/port/target/worldgen-genorder}"
CLASSES="$OUT/classes-$PROFILE${FEATURES_MODE:+-features}"
JAVA_TMP="${TMPDIR:?TMPDIR must point to the stream scratch directory}"
[[ -d "$JAVA_TMP" ]] || { echo "missing Java tmp directory $JAVA_TMP" >&2; exit 1; }
mkdir -p "$OUT" "$CLASSES"
# the class path of the profile with its library directory rebased onto this checkout's work link
CP="$(python3 - "$WORK" <<'PY'
import sys
work = sys.argv[1]
parts = open(work + "/classpath.txt").read().strip().split(":")
out = []
for e in parts:
    i = e.find("/libraries/")
    out.append(work + e[i:] if i >= 0 else e)
print(":".join(out))
PY
)"
HARNESS="$REPO/port/scripts/worldgen-seed-parity"
WG="$REPO/port/mc/shared/renderpearl-1/src/java/dev/gaius/browser/kernel/worldgen"
SRC=("$HARNESS/WorldgenSeedParity.java" "$HARNESS/LightFixtureWriter.java" "$HARNESS/compat/$PROFILE/ParityCompat.java"
  "$WG/GenOrder263.java")
if [[ -n "${FEATURES_MODE:-}" ]]; then
  FEATURE_SOURCES=()
  for source in "$WG"/Features*263.java; do
    case "${source##*/}" in
      FeaturesStatus263.java|FeaturesCountingRandom263.java) continue ;;
    esac
    FEATURE_SOURCES+=("$source")
  done
  SRC+=("$REPO/port/mc/shared/canonical/src/java/dev/gaius/browser/kernel/mesh/MeshKernelAccess.java"
    "${FEATURE_SOURCES[@]}" "$WG/FeatureValueCodec263.java" "$WG/WorldgenFeatureExport263.java"
    "$WG/FeatureImplicitTags263.java" "$WG/FeatureBehaviourTable263.java" "$REPO"/port/native/golden/features/wp1/*.java
    "$REPO/port/src/main/java/dev/gaius/browser/kernel/FeatureFrontier.java")
fi
exec 9>"$CLASSES/.build.lock"
flock 9
STALE=0
for f in "${SRC[@]}"; do [[ "$f" -nt "$CLASSES/.built" ]] && STALE=1; done
if [[ ! -f "$CLASSES/.built" || ! -f "$CLASSES/dev/gaius/parity/WorldgenSeedParity.class" \
    || ( -n "${FEATURES_MODE:-}" && ! -f "$CLASSES/dev/gaius/parity/FeaturesBakeHarness.class" ) \
    || "$HARNESS/WorldgenSeedParity.java" -nt "$CLASSES/.built" || "$STALE" == 1 ]]; then
  javac -J-Xmx3g -J-Djava.io.tmpdir="$JAVA_TMP" -J-Duser.language=en --release 25 -proc:none -nowarn -cp "$WORK/client-original.jar:$CP" -d "$CLASSES" "${SRC[@]}"
  touch "$CLASSES/.built"
fi
flock -u 9
UNIVERSE="$OUT/universe-$$"
rm -rf "$UNIVERSE"; mkdir -p "$UNIVERSE"
RUNCP="$CLASSES:$WORK/client-original.jar:$CP"
if [[ -n "$PATCHED" ]]; then RUNCP="$PATCHED:$RUNCP"; fi
AGENT=()
if [[ -n "${FEATURES_MODE:-}" ]]; then
  ASM="${ASM_DIR:-${HOME:?Set HOME to locate Maven dependencies}/.m2/repository/org/ow2/asm}"
  ASMCP="$ASM/asm/9.8/asm-9.8.jar:$ASM/asm-tree/9.8/asm-tree-9.8.jar"
  AGENTDIR="$OUT/agent"; mkdir -p "$AGENTDIR/classes"
  exec 8>"$AGENTDIR/.build.lock"
  flock 8
  if [[ ! -f "$AGENTDIR/agent.jar" || "$HERE/../features-handoff/agent/FeaturesAgent.java" -nt "$AGENTDIR/agent.jar" \
      || "$REPO/port/tools/src/main/java/dev/gaius/tools/patches/worldgen/FeaturesStatusPatches.java" -nt "$AGENTDIR/agent.jar" \
      || "$REPO/port/tools/src/main/java/dev/gaius/tools/patches/worldgen/FeaturesRangePatches.java" -nt "$AGENTDIR/agent.jar" ]]; then
    javac -J-Djava.io.tmpdir="$JAVA_TMP" --release 25 -proc:none -nowarn -cp "$ASMCP" -d "$AGENTDIR/classes" \
      "$HERE/../features-handoff/agent/FeaturesAgent.java" \
      "$REPO/port/tools/src/main/java/dev/gaius/tools/patches/worldgen/FeaturesStatusPatches.java" \
      "$REPO/port/tools/src/main/java/dev/gaius/tools/patches/worldgen/FeaturesRangePatches.java"
    printf 'Premain-Class: FeaturesAgent\nCan-Retransform-Classes: false\n' > "$AGENTDIR/manifest.txt"
    jar cfm "$AGENTDIR/agent.jar" "$AGENTDIR/manifest.txt" -C "$AGENTDIR/classes" .
  fi
  flock -u 8
  AGENT=("-javaagent:$AGENTDIR/agent.jar" "-Dgaius.features.handoff=$FEATURES_MODE")
  RUNCP="$RUNCP:$ASMCP"
fi
# shellcheck disable=SC2086
WORLDGEN_MODE="${WORLDGEN_MODE:-genorder}"
RAW_DUMP_ARGS=()
[[ -z "${GENORDER_RAW_DUMP_DIR:-}" ]] || RAW_DUMP_ARGS+=("-Dgaius.genorder.rawDumpDir=$GENORDER_RAW_DUMP_DIR")
JAVA_EXTRA_ARGS=()
if [[ -n "${GENORDER_JAVA_OPTS:-}" ]]; then
  read -r -a JAVA_EXTRA_ARGS <<< "$GENORDER_JAVA_OPTS"
fi
java "${JAVA_EXTRA_ARGS[@]}" -Xmx3g -Djava.io.tmpdir="$JAVA_TMP" -Dmax.bg.threads=1 -Dgaius.genorder.ops="$OPS" -Dgaius.genorder.dump="$DUMP" "${RAW_DUMP_ARGS[@]}" "${AGENT[@]}" ${FEATURES_JVM_ARGS:-} -cp "$RUNCP" \
  dev.gaius.parity.WorldgenSeedParity --seed "$SEED" --mode "$WORLDGEN_MODE" --universe "$UNIVERSE" \
  --out "$UNIVERSE/result.json" --label genorder 2>&1 | grep -E 'GENORDER|WORLDGEN_SEED_PARITY|FEATURES_|Exception|Error|at dev\.gaius' || true
rm -rf "$UNIVERSE"
