# gaius-fabric (milestone 1)

Build-time Fabric client mod support for GaiusPatcher. Mods are read from the user's own jars on their machine,
woven into the Gaius-patched client jar before TeaVM sees it, and described in a receipt and a lock file.

    gaius-fabric.sh preflight --client-jar J --mods DIR --profile 26.3 --out OUT
    gaius-fabric.sh weave     --client-jar J --mods DIR --profile 26.3 --out OUT --out-jar woven.jar [--lock-in mods.lock.json] [--safe-mode]
    gaius-fabric.sh restore   --client-jar J --lock-in mods.lock.json --out-jar boot.jar

In a wasm build set `GAIUS_FABRIC_MODS=<dir of jars>` (optionally `GAIUS_FABRIC_LOCK`, `GAIUS_FABRIC_SAFE_MODE=1`);
`port/scripts/build-wasmgc.sh` weaves after the overlay and resource steps, writes `dist/fabric/{receipt.json,mods.lock.json,preflight.txt}`
and stops before TeaVM if preflight finds an error. Without the variable the original jar is used.

Supported: `@Inject` at HEAD/RETURN (cancellable, void and value), `@ModifyReturnValue` at RETURN, `@Accessor` get/set, client and main entrypoints,
profiles 26.3, 26.2, 1.21.11. Everything else (Overwrite, Redirect, captured locals, plugins, Fabric API modules) is refused by preflight with the reason.
Handlers must not use instance state of their own mixin class.

Tests: `tests/run-tests.sh` (synthetic game jar) and `tests/real-jar-check.sh <client-named.jar>` (set GAIUS_CLASSPATH to the library jars).

## .mrpack packs

    gaius-fabric.sh mrpack --mrpack PACK.mrpack [--cache DIR] --out-mods MODS_DIR --out OUT

Reads `modrinth.index.json` (formatVersion 1, Fabric only), keeps client mods, and resolves each jar offline from the
pack's `overrides/` or from DIR (files named by their sha512), checking sha1 and sha512 from the index. Unresolved files are
listed with their download URLs. `OUT/mrpack.lock.json` records the pack contents; run the weaver on MODS_DIR afterwards.

## Fabric API subset

Mods that depend on `fabric-api` resolve against a small, original, API-compatible subset in `api/src` (compiled against the game jar at weave time):
`Event`/`EventFactory`, `ClientTickEvents` (client and world start/end), `ScreenEvents.BEFORE_INIT/AFTER_INIT`, `ScreenMouseEvents`
(`allowMouseClick/Release/Drag`, `afterMouseScroll`), `FabricLoader.isModLoaded`, `EnvType`, `@Environment`.
Hooks into the game are written only when a mod references the matching class (`Minecraft.tick`, `ClientLevel.tick`, `Screen.init/removed`,
and wrappers around the Screen mouse calls in `MouseHandler`). Everything else a mod uses from Fabric API is refused by preflight with the class name.
Also supported: `@Invoker`, `@Mutable` accessors, `--classpath` for library names, and entrypoint kinds of absent mods (e.g. `modmenu`) are left out.
