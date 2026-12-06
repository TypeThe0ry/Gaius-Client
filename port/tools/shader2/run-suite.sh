#!/usr/bin/env bash
# Original Gaius test driver (opt-in shader packs). One-click suites on the integration site (headless harness, DISPLAY=:2).
#   run-suite.sh site            rebuild the test site from the current worktree (copies hooked runtime into the build's client dist,
#                                wp9 stage, runtime injection, Modrinth stage)
#   run-suite.sh webgpu6         Modrinth e2e (apply + reload + screenshot) for MakeUp, Miniature, BSL, Complementary, Solas, SDV, Photon, Mellow
#   run-suite.sh aux             MakeUp + Miniature with aux programs: lists O.P keys, errors, screenshots (compare sky/entities/hand by eye)
#   run-suite.sh webgl2          same two packs with ?gpu=webgl2 (checks GaiusShader2Gl.state: swapped/fallbacks/errors, post passes)
#   run-suite.sh all
# Env: SRC (repo root, default auto-detected), BUILD (required for site/all: client build dir), CAP (required: capture/staging dir), OUT (results dir, default $CAP/suite-MMDD-HHMM).
set -uo pipefail
SRC=${SRC:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)}
CAP=${CAP:?set CAP to the shader2 capture/staging directory}
OUT=${OUT:-$CAP/suite-$(date +%m%d-%H%M)}
PACKS_webgpu6="izsIPI7a:makeup UaS8ROxa:miniature Q1vvjJYV:bsl HVnmMxH1:complementary EpQFjzrQ:solas LMIZZNxZ:sdv lLqFfGNs:photon BUxf36AP:mellow"
mkdir -p "$OUT"

site() {
  : "${BUILD:?set BUILD to the client build directory}"
  local D=$BUILD/train/dist/wasm-26.3-client
  cp "$SRC/port/web/runtime/webgpu/gpu-glue.js" "$D/runtime/webgpu/gpu-glue.js"
  cp "$SRC/port/web/runtime/quality/quality-runtime.js" "$D/runtime/quality/quality-runtime.js"
  node "$SRC/port/tools/shader2/pack/glue-mrt.mjs" "$D" || return 1
  node --check "$D/runtime/webgpu/gpu-glue.js" && node --check "$D/runtime/quality/quality-runtime.js" || { echo "patched runtime has a syntax error"; return 1; }
  rm -rf "$CAP/staged" "$CAP/site10" "$CAP/site11" "$CAP/st1"
  (cd "$SRC" && GAIUS_SHADER2=1 bash port/scripts/wp9-candidate-artifacts.sh stage "$CAP/train" "$CAP/staged" "$CAP/st1" >/dev/null 2>&1) || true  # portable step may fail on borrowed SOURCE.json; the site is what we need
  [[ -d $CAP/staged/site-26.3 ]] || { echo "stage failed"; return 1; }
  cp -a "$CAP/staged/site-26.3" "$CAP/site10"
  GAIUS_SHADER2=1 node "$SRC/port/tools/shader2/pack/make-runtime-site.mjs" "$CAP/site10" --ui || return 1
  python3 "$SRC/port/tools/modrinth/stage.py" "$CAP/site10" "$CAP/site11" >/dev/null || return 1
  echo "site ready: $CAP/site11"
}

one() { # id tag query
  local id=$1 tag=$2 query=$3 d=$OUT/$2
  rm -rf "$d"; mkdir -p "$d"
  (cd "$SRC" && PROJECT=$id CHROME_EXTRA_ARGS_JSON='["--lang=en-US","--accept-lang=en-US"]' LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 DIST=$CAP/site11 OUT=$d QUERY="$query" \
    TEXTURE_AUDIT_SCRIPT=$SRC/port/tools/shader2/audit-modrinth-e2e.mjs PROFILE=26.3 DISPLAY=:2 timeout 700 node port/scripts/minecraft-263-singleplayer-cdp.mjs > "$d.log" 2>&1)
  for profile in "$d"/chrome-profile-*; do [[ ! -d $profile ]] || rm -rf -- "$profile"; done
  cp "$d/e2e-pack-on" "$d.png" 2>/dev/null
  python3 - "$d" "$tag" <<'PY'
import json,sys
d,tag=sys.argv[1:3]
try:
    r=json.load(open(d+'/e2e.json')); steps={s['name']:s['value'] for s in r['steps']}
    ap=json.loads(steps['apply']) if steps.get('apply','').startswith('{') else {}
    st=json.loads(steps['state after reload']) if steps.get('state after reload','').startswith('{') else {}
    msg=(ap.get('snap') or {}).get('message','')
    print(f"{tag:14s} apply_ok={ap.get('ok')} msg={msg[:160]!r}")
    if st: print(f"{'':14s} webgpu={st.get('webgpu')} programs={len(st.get('programs') or [])} post={ (st.get('post') or {}).get('frames')} gl={st.get('gl')} glAux={st.get('glAux')} gpuFail={(st.get('gpu') or {}).get('failures')} errors={(st.get('pack') or {}).get('errors')}")
except Exception as e: print(tag,'NO REPORT',e)
PY
}

webgpu6() { for e in $PACKS_webgpu6; do one "${e%%:*}" "wgpu-${e##*:}" 'runtime=wasm&modrinth=1'; done; }
aux()     { for e in izsIPI7a:makeup UaS8ROxa:miniature; do one "${e%%:*}" "aux-${e##*:}" 'runtime=wasm&modrinth=1'; done; }
webgl2()  { for e in izsIPI7a:makeup UaS8ROxa:miniature; do one "${e%%:*}" "gl-${e##*:}" 'runtime=wasm&gpu=webgl2&modrinth=1'; done; }

retry()   { for e in LMIZZNxZ:sdv lLqFfGNs:photon BUxf36AP:mellow; do one "${e%%:*}" "wgpu-${e##*:}" 'runtime=wasm&modrinth=1'; done; }
case "${1:-all}" in
  glone) one "$2" "gl-$3" 'runtime=wasm&gpu=webgl2&modrinth=1';; wone) one "$2" "w-$3" 'runtime=wasm&modrinth=1';;
  site) site;; webgpu6) webgpu6;; aux) aux;; webgl2) webgl2;; retry) retry;;
  all) site && webgpu6 && aux && webgl2;;
  *) echo "usage: $0 site|webgpu6|aux|webgl2|all"; exit 2;;
esac
echo "results: $OUT"
