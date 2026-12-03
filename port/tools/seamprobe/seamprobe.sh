#!/usr/bin/env bash
# Two-level SPI closure fingerprint of a profile's render seam.
# Offline: compiles port/gpu/webgpu-core and port/mc/seams/<renderSeam of the profile> against
# port/work/<profile>/client-named.jar and runs SeamProbe.java (ASM from the local Maven
# repository) on the result.
#
#   bash port/tools/seamprobe/seamprobe.sh <profile>            print the summary
#   bash port/tools/seamprobe/seamprobe.sh <profile> --write    (re)write port/mc/profiles/<profile>/spi.fingerprint
#   bash port/tools/seamprobe/seamprobe.sh <profile> --check    compare with the committed fingerprint
#   bash port/tools/seamprobe/seamprobe.sh <profile> --print    print the whole fingerprint
#
# --work-root DIR uses DIR/<profile> instead of port/work/<profile> for cached inputs.
# GAIUS_LOCAL_METADATA_DIR redirects --write/--check to the same logical path in that root.
#
# --check exits 0 when unchanged, 1 when the signature changed (the adapter has to change), 2 when
# only method bodies changed (review), 3 when seam.json is out of date or an input is missing.
set -euo pipefail

root="$(cd "$(dirname "$0")/../../.." && pwd)"
source "$root/port/tools/seamprobe/seam-env.sh"

profile="${1:-}"
if [[ -z "$profile" ]]; then
  echo "usage: seamprobe.sh <profile> [--write|--check|--print] [--work-root DIR]" >&2
  exit 3
fi
shift
mode=""
work_root="$root/port/work"
while [[ "$#" -gt 0 ]]; do
  case "$1" in
    --write|--check|--print)
      [[ -z "$mode" ]] || { echo "Choose one seamprobe mode" >&2; exit 3; }
      mode="$1"; shift ;;
    --work-root)
      [[ -n "${2:-}" && "$2" != --* ]] || { echo "--work-root requires DIR" >&2; exit 3; }
      work_root="$2"; shift 2 ;;
    *) echo "Unknown seamprobe option $1" >&2; exit 3 ;;
  esac
done
seam_env_init "$root" "$profile" "$work_root" || exit 3
if [[ "$SEAM_GENERATION" == "none" ]]; then
  echo "Minecraft $profile selects no render seam (renderSeam is none); nothing to fingerprint."
  exit 0
fi
if [[ ! -f "$SEAM_DIR/seam.json" ]]; then
  echo "Render seam $SEAM_GENERATION has no seam.json ($SEAM_DIR)" >&2
  exit 3
fi
if [[ ! -f "$SEAM_JAR" ]]; then
  echo "Missing $SEAM_JAR: run fetch-version.sh and remap-client.sh for $profile first" >&2
  exit 3
fi
file_pattern="$(jq -r '.fingerprint.file' "$SEAM_DIR/seam.json" | tr -d '\r')"
fingerprint="${GAIUS_LOCAL_METADATA_DIR:-$root}/${file_pattern//\{profile\}/$profile}"

scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
seam_compile "$scratch" || { echo "The seam does not compile against $SEAM_JAR" >&2; exit 3; }

arguments=(--jar "$(seam_path "$SEAM_JAR")" --seam "$(seam_path "$SEAM_DIR")"
  --seam-classes "$(seam_path "$scratch/seam")" --profile "$profile")
case "$mode" in
  --write) arguments+=(--write "$(seam_path "$fingerprint")") ;;
  --check) arguments+=(--check "$(seam_path "$fingerprint")") ;;
  --print) arguments+=(--print) ;;
  "") ;;
esac
"$SEAM_JAVA" -classpath "$SEAM_ASM" "$(seam_path "$root/port/tools/seamprobe/SeamProbe.java")" "${arguments[@]}"
