#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
input=${1:-$root/port/work/26.3/client-named.jar}
cpfile=${2:-$(dirname "$input")/classpath.txt}
java_bin=${GAIUS_JAVA_HOME:-${JAVA_HOME:-/usr/lib/jvm/java-25-openjdk-amd64}}/bin
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
asm=${GAIUS_MAVEN_REPOSITORY:-$HOME/.m2/repository}/org/ow2/asm
asm_cp=$asm/asm/9.8/asm-9.8.jar:$asm/asm-tree/9.8/asm-tree-9.8.jar
jso=${GAIUS_MAVEN_REPOSITORY:-$HOME/.m2/repository}/org/teavm/teavm-jso/0.16.0/teavm-jso-0.16.0.jar
classpath=$input:$(cat "$cpfile")
mkdir -p "$work/tool" "$work/classes" "$work/src/dev/gaius/browser" "$work/patches"
cat > "$work/Patch.java" <<'JAVA'
import java.nio.file.Path;
import dev.gaius.tools.patches.serverworker.PlayerTicketFrontierPatches;
class Patch {
    public static void main(String[] args) throws Exception {
        PlayerTicketFrontierPatches.apply(args[0], Path.of(args[1]));
    }
}
JAVA
"$java_bin/javac" -cp "$asm_cp" -sourcepath "$root/port/tools/src/main/java" -d "$work/tool" "$work/Patch.java"
"$java_bin/java" -cp "$work/tool:$asm_cp:$classpath" Patch "$input" "$work/patches"
# Keep the actual permit state and counting code byte-for-byte; only provide JVM replacements
# for the two native JSBody methods. The same method names are linked by the production patch.
python3 - "$root" "$work/src/dev/gaius/browser/BrowserPlayerTicketFrontier.java" <<'PY'
from pathlib import Path
import sys
src = Path(sys.argv[1], 'port/src/main/java/dev/gaius/browser/BrowserPlayerTicketFrontier.java').read_text()
a = 'public static native int configuredSlots();'
b = 'private static native void publish(int inExecution, int extra);'
assert src.count(a) == src.count(b) == 1
src = src.replace(a, 'public static int configuredSlots() { return Integer.getInteger("frontier", 0); }')
src = src.replace(b, 'private static void publish(int inExecution, int extra) {}')
Path(sys.argv[2]).write_text(src)
PY
"$java_bin/javac" -cp "$classpath:$jso" -d "$work/classes" \
  "$work/src/dev/gaius/browser/BrowserPlayerTicketFrontier.java" "$root/port/scripts/fixtures/PlayerTicketFrontierFixture.java"
run() { "$java_bin/java" -Xverify:all "-Dfrontier=$1" -cp "$2:$work/classes:$classpath" PlayerTicketFrontierFixture "$3"; }
if [[ ${FRONTIER_ONLY_RUN:-} == baseline ]]; then run 12 "$work/empty" 4; exit; fi
if [[ ${FRONTIER_ONLY_RUN:-} == modified ]]; then run 12 "$work/patches" 12; exit; fi
printf 'BASELINE '; run 12 "$work/empty" 4
printf 'OFF '; run 0 "$work/patches" 4
printf 'MODIFIED '; run 12 "$work/patches" 12
printf 'MAX '; run 32 "$work/patches" 32
