#!/usr/bin/env bash
# gaius-fabric: build-time Fabric mod weaver (milestone 1). Needs a JDK and the locked ASM 9.10.1 jars.
# usage: gaius-fabric.sh preflight|weave|restore --client-jar J --mods DIR [--profile 26.3] [--out DIR] [--out-jar J]
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
asm="${GAIUS_ASM_DIR:-${GAIUS_TOOLCHAIN_DIR:-$HOME/.m2/repository}/org/ow2/asm}"
v=9.10.1
cp_asm="$asm/asm/$v/asm-$v.jar:$asm/asm-tree/$v/asm-tree-$v.jar:$asm/asm-commons/$v/asm-commons-$v.jar:$asm/asm-analysis/$v/asm-analysis-$v.jar"
tool="${GAIUS_FABRIC_CLASSES:-$(mktemp -d)}"
if [ ! -e "$tool/dev/gaius/fabric/Cli.class" ]; then
  javac -d "$tool" -cp "$cp_asm" $(find "$here/shim" "$here/src" -name '*.java')
fi
exec java -cp "$tool:$cp_asm" dev.gaius.fabric.Cli "$@"
