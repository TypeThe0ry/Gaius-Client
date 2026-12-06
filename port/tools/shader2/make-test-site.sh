#!/usr/bin/env bash
# Original Gaius test helper: staged GAIUS_SHADER2 site -> test site (WGSL dump hook, rebuilt mesher kernels, MRT glue patch, pack runtime + panel).
# usage: make-test-site.sh STAGED_SITE_DIR OUT_SITE_DIR KERNELS_DIR
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
if [[ $# -ne 3 ]]; then
  echo "usage: $0 STAGED_SITE_DIR OUT_SITE_DIR KERNELS_DIR" >&2
  exit 2
fi
src=$1 out=$2 kernels=$3
[[ ! -e $out ]] || { echo "exists: $out" >&2; exit 1; }
cp -a "$src" "$out"
glue=$(ls "$out"/runtime/webgpu/gpu-glue.*.js)
python3 - "$glue" <<'PY'
import sys
p=sys.argv[1]; s=open(p).read(); k="  function rememberResource(handle, record) {"
s=s.replace(k,"""  G.dumpShaders = function () {
    var out = [];
    Object.keys(resourceRecords).forEach(function (h) { var r = resourceRecords[h]; if (r && r.kind === "shader") out.push({label: r.label, code: r.code}); });
    return out;
  };
"""+k,1); open(p,'w').write(s)
PY
for v in baseline simd; do f=$(ls "$out"/kernels/mesher.$v.*.wasm); cp "$kernels/mesher.$v.wasm" "$f"; done
node "$here/pack/glue-mrt.mjs" "$out"
node "$here/pack/make-runtime-site.mjs" "$out" --ui
