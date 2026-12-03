# TeaVM class library recipes

`apply-teavm-classlib.py` reads the local TeaVM class library and Vineflower JARs
pinned by `patcher/toolchain.lock`. TeaVM and Vineflower use Apache-2.0. The
build script stages generated Java under its overlay work directory and compiles
it with the other overlays. Each edit script verifies its decompiled base and
result. The generator uses only local inputs.

- `teavm-inflater-input-stream.gpatch` keeps a separate skip buffer and retries
  empty refills. It also retains the port's argument and stream-state handling.
- `teavm-byte-order.gpatch` fixes native byte order to little-endian in the browser.

The locked Patcher stages Vineflower under `port/work/tools`. Direct overlay
builds can set `GAIUS_VINEFLOWER_JAR` to another local copy of the locked JAR.

## Local bridge generation

The same overlay build compiles the Java generators with the locked ASM 9.10.1
and runs `BrowserBridges` against the locally prepared `client-named.jar` on
26.3, 26.2 and 1.21.11. The generator sources contain the Gaius bridge ABI and
adapt the needed methods from that JAR at build time. No private checkout is
needed to supply the generators. The build verifies the eight output class
hashes as a set before writing the classfiles into the local overlay work
directory.

The WasmGC packaging step uses `UnihexTableBuilder` with the prepared client
and verified local font ZIPs to generate the glyph table when that step is
enabled. Keep the game inputs and generated build files on your own machine.

## Locked 26.3 WasmGC release

Java calls `bash patcher/build-release-locked.sh 26.3` in its isolated source
tree. Other profiles keep their existing release driver. The 26.3 driver
does not fetch, start a JS compiler, or import a previous distribution.

1. From this invocation's verified launcher files in `port/work/26.3`, prepare
   a JS-target overlay for **resource preparation only**. Run
   `bash port/scripts/prepare-wasmgc-resources.sh 26.3` with that overlay in
   `GAIUS_OVERLAY_DIRECTORY`, an empty resource build root in `GAIUS_BUILD_ROOT`
   and an empty resource dist in `GAIUS_DIST_DIRECTORY`. Both outputs must be
   under the final build root. Retain the two printed paths as
   `GAIUS_WASMGC_RESOURCE_ROOT` and `GAIUS_WASMGC_RESOURCE_DIST`. Required:
   `generated-resources/dev/gaius/browser/minecraft-resources.txt` in both the
   client and `server-worker/` roots, the client's generated
   `assets/minecraft/font/unifont.zip` (indexed SHA-1
   `ccd5ac4767ce0a9c71d1dd62f2dc25449789b5dd`), and `vanilla-assets.pack.gz`
   in resource dist. Do not use a dist with a launcher or compiled JS in it.
2. Build a separate overlay with `GAIUS_TEAVM_TARGET=wasmgc`. For the final
   invocation set `GAIUS_BUILD_ROOT` to the build workspace, `GAIUS_DIST_DIRECTORY`
   to the final dist, and `GAIUS_OVERLAY_DIRECTORY` to this completed overlay
   inside the build workspace (`TEAVM_TARGET` must be `wasmgc`). Use absolute
   paths and real files. Both roles receive the same prepare-only resource
   paths; each receives its own writable copy of the WasmGC overlay. Only the
   worker copy gets the additional Guava and Netty bytecode edits.
3. Provide `GAIUS_JAVA_HOME` (build JDK), `GAIUS_MAVEN_REPOSITORY` and
   `GAIUS_SHADER_TOOLCHAIN_PREBUILT` from staged `port/work/tools`, including
   ASM and ASM Tree 9.8 and the full locked six-file shader distribution. As
   for the other locked builds, provide `GAIUS_CLANG`, `GAIUS_WASM_LD`,
   `GAIUS_WASM_OPT`, `GAIUS_LLVM_VERSION`, `GAIUS_WASM_OPT_VERSION`,
   `GAIUS_WASM_HOST_TOOLS_REPORT` and, when required, `GAIUS_LLVM_LIBRARY_DIR`.
   Use the staged Maven launcher, Python 3.10+, Bash, Node with WasmGC support,
   jq, and the locked Rust/Cargo toolchain with the wasm32 target and offline
   dependencies. Do not supply prebuilt kernels or a private Cargo target.
4. Leave `pages-site` under the build root and `Gaius.html` under final dist
   absent. The recipe retains reports and per-role sidecars in its fresh train
   directory. It publishes those two outputs only after the actual optimized
   modules, staging receipt, kernel mirror tables and embedded module bytes
   pass. The mirror gate validates table semantics, **not** kernel binary parity.
   The tracked release staging gate requires a nonempty in-tree relay registry;
   a public source tree with an empty registry is not a verified release.
