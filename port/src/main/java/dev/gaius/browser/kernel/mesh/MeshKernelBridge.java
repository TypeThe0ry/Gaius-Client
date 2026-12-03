package dev.gaius.browser.kernel.mesh;

import org.teavm.jso.typedarrays.Int8Array;
import org.teavm.jso.typedarrays.Int32Array;
import org.teavm.jso.typedarrays.Int16Array;
import org.teavm.jso.typedarrays.Float32Array;
import dev.gaius.browser.JsArrays;
import dev.gaius.browser.JsBatch;
import dev.gaius.browser.HostLoop;
import dev.gaius.browser.BrowserRenderScheduler;
import dev.gaius.browser.render.BrowserMeshInstallQueue;
import java.util.IdentityHashMap;
import org.teavm.jso.JSBody;
import org.teavm.jso.JSFunctor;
import org.teavm.jso.JSObject;

/**
 * Java side of the page's mesh kernel facade ({@code port/web/kernels/mesh-kernel-job.js},
 * {@code window.__gaiusMeshKernel}). Profile independent: the 26.2 and 26.3 section compiler
 * hooks ({@code MeshKernelHooks} in their version source sets) build the snapshot arrays and
 * call {@link #submit}; finished jobs come back through {@link #poll} as opaque records whose
 * fields the accessors below read.
 *
 * <p>Runtime switch and fallback: {@link #ready()} is false when the facade is missing, the
 * kernel runtime or the mesher kernel is unavailable, {@code ?meshKernel=0} (or
 * {@code ?gaiusMesher=0}) is set, or after {@value #MAX_FAILURES} kernel failures in a row; every
 * caller then keeps the vanilla Java compiler.</p>
 *
 * <p>Results are pulled, never pushed into Java from a JS callback: the facade wakes Java once
 * when a result lands in an empty queue, and the wake starts a TeaVM thread that runs the
 * registered {@link #setDrainer drainer} and then installs within the frame's remaining
 * install budget (BrowserRenderScheduler.installReadyMeshes), so a result that lands while
 * the compile pipeline is idle is installed without waiting for an unrelated frame.
 * {@link #pumpResults()} also runs from every frame (BrowserRenderScheduler.beginFrame), which
 * is where the drainer times out jobs the kernel never answered.</p>
 */
public final class MeshKernelBridge {
    private static final boolean RD32_PROFILE = rd32ProfileJs();
    private static final boolean FAST_SNAPSHOT_ENABLED = fastSnapshotEnabledJs(RD32_PROFILE);
    private static final boolean SNAPSHOT_CHECK_ENABLED = snapshotCheckEnabledJs(RD32_PROFILE);
    private static final boolean SNAPSHOT_TIMING_ENABLED = snapshotTimingEnabledJs(RD32_PROFILE);
    /** Header ints of a submitted job (mirrors HEADER in mesh-kernel-job.js). */
    public static final int H_TICKET = 0;
    public static final int H_EPOCH = 1;
    public static final int H_WIDE = 2;
    public static final int H_PALETTE_COUNT = 3;
    public static final int H_FLAGS = 4;
    public static final int H_SX = 5;
    public static final int H_SY = 6;
    public static final int H_SZ = 7;
    public static final int H_SEED_HI = 8;
    public static final int H_SEED_LO = 9;
    public static final int H_REQUEST_SEQ = 10;
    public static final int H_NON_AIR = 11;
    public static final int H_DISTANCE = 12;
    /** Options.biomeBlendRadius, 0..{@value #MAX_BIOME_BLEND}. */
    public static final int H_BLEND = 13;
    public static final int HEADER_LENGTH = 14;

    /** Largest biome blend radius the kernel reproduces; a larger one keeps the vanilla compiler. */
    public static final int MAX_BIOME_BLEND = 2;

    public static final int FLAG_AO = 1;
    public static final int FLAG_CUTOUT_LEAVES = 2;
    public static final int FLAG_NEARBY = 4;
    public static final int FLAG_PACKED_STATES = 8;

    /** Record status: meshed, the kernel asked for the vanilla compiler, or the job failed. */
    public static final int STATUS_MESHED = 0;
    public static final int STATUS_NEEDS_VANILLA = 2;
    public static final int STATUS_FAILED = -1;

    public static final int LAYER_SOLID = 0;
    public static final int LAYER_CUTOUT = 1;
    public static final int LAYER_TRANSLUCENT = 2;

    private static final int MAX_FAILURES = 3;
    private static final int PUBLISH_INTERVAL = 64;

    private static boolean disabled;
    private static boolean facadeMissingLogged;
    private static int failuresInARow;
    private static boolean wakeInstalled;
    private static boolean resultPumpScheduled;
    private static Runnable drainer;
    private static boolean draining;
    private static long submitted;
    private static long meshed;
    private static long vanillaFallbacks;
    private static long failures;
    private static long blendSkips;
    private static long snapshotNanos;
    private static long installNanos;
    private static int sinceLastPublish;
    private static boolean facadeReadyConfirmed;
    private static int confirmedTableEpoch = Integer.MIN_VALUE;
    private static final IdentityHashMap<JSObject, int[]> RECORD_META_CACHE = new IdentityHashMap<>();

    private MeshKernelBridge() {
    }

    @JSFunctor
    interface Wake extends JSObject {
        void wake();
    }

    /** True when sections should go to the mesh kernel. */
    public static boolean ready() {
        if (disabled || !dev.gaius.browser.kernel.KernelMirror.enabled("mesher")) {
            return false;
        }
        if (JsBatch.enabled() && facadeReadyConfirmed && wakeInstalled) {
            return true;
        }
        boolean ready;
        try {
            ready = facadeReady();
        } catch (RuntimeException error) {
            if (!facadeMissingLogged) {
                facadeMissingLogged = true;
                System.out.println("[mesh-kernel] facade check failed, sections use the vanilla compiler: "
                        + error);
            }
            return false;
        }
        if (ready && !wakeInstalled) {
            wakeInstalled = true;
            installWake(MeshKernelBridge::onWake);
        }
        if (ready && JsBatch.enabled()) {
            facadeReadyConfirmed = true;
        }
        return ready;
    }

    /** True once {@link #disable} turned the kernel off for this page (repeated failures). */
    public static boolean disabled() {
        return disabled;
    }

    /** Disables the kernel for this page; sections use the vanilla compiler from now on. */
    public static void disable(String reason) {
        if (!disabled) {
            disabled = true;
            facadeReadyConfirmed = false;
            confirmedTableEpoch = Integer.MIN_VALUE;
            RECORD_META_CACHE.clear();
            System.out.println("[mesh-kernel] disabled, sections use the vanilla compiler: " + reason);
            try {
                facadeDisable(reason);
            } catch (RuntimeException ignored) {
                // The facade is gone; the Java flag is enough.
            }
            publishNow();
        }
    }

    /** Publish disable/fallback state immediately; timeout evidence must not wait for the batch. */
    private static void publishNow() {
        try {
            publish((double) submitted, (double) meshed, (double) vanillaFallbacks, (double) failures,
                    (double) blendSkips, snapshotNanos / 1.0e6, installNanos / 1.0e6, disabled);
        } catch (RuntimeException ignored) {
            // Telemetry is optional.
        }
    }

    /** A kernel job or its installation failed; three in a row disable the kernel. */
    public static void noteFailure(String reason) {
        failures++;
        failuresInARow++;
        if (failuresInARow >= MAX_FAILURES) {
            disable(failuresInARow + " failures in a row, last: " + reason);
        } else {
            System.out.println("[mesh-kernel] job failed, section compiled by vanilla: " + reason);
        }
    }

    public static void noteMeshed() {
        failuresInARow = 0;
        meshed++;
        maybePublish();
    }

    public static void noteVanillaFallback() {
        vanillaFallbacks++;
        maybePublish();
    }

    /** A section kept the vanilla compiler because the biome blend radius is out of range. */
    public static void noteBlendSkip() {
        blendSkips++;
        maybePublish();
    }

    public static void noteSnapshotNanos(long nanos) {
        snapshotNanos += nanos;
    }

    public static void noteInstallNanos(long nanos) {
        installNanos += nanos;
    }

    /** Main-thread snapshot fast path; launcher flag keeps the byte-identical fallback. */
    public static boolean fastSnapshotEnabled() {
        return FAST_SNAPSHOT_ENABLED;
    }

    public static boolean snapshotCheckEnabled() {
        return SNAPSHOT_CHECK_ENABLED;
    }

    public static boolean snapshotTimingEnabled() {
        return SNAPSHOT_TIMING_ENABLED;
    }

    public static void recordSnapshotCheck(int sx, int sy, int sz, int firstDifference, int legacyLength,
            int fastLength) {
        recordSnapshotCheckJs(sx, sy, sz, firstDifference, legacyLength, fastLength);
    }

    /** True on the 26.3 profile, read from the staged kernel table so the legacy set needs no MeshProfile. */
    @JSBody(script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "return !!(g.__gaiusKernelSemantics && g.__gaiusKernelSemantics.profile === '26.3');")
    private static native boolean rd32ProfileJs();

    @JSBody(params = "rd32Profile", script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "return rd32Profile && !!(g.__gaiusLauncherFlags && g.__gaiusLauncherFlags.meshSnapshotCheck === true);")
    private static native boolean snapshotCheckEnabledJs(boolean rd32Profile);

    @JSBody(params = "rd32Profile", script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "return rd32Profile && !!(g.__gaiusLauncherFlags && g.__gaiusLauncherFlags.meshSnapshotTrace === true);")
    private static native boolean snapshotTimingEnabledJs(boolean rd32Profile);

    public static void noteSnapshotPathNanos(boolean fast, long nanos) {
        noteSnapshotPathNanosJs(fast, (double) nanos);
    }

    @JSBody(params = {"fast", "nanos"}, script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var t = g.__gaiusRd32Trace;"
            + "if (t && typeof t.recordSnapshotTiming === 'function') t.recordSnapshotTiming(fast, nanos);")
    private static native void noteSnapshotPathNanosJs(boolean fast, double nanos);

    @JSBody(params = {"sx", "sy", "sz", "firstDifference", "legacyLength", "fastLength"}, script = ""
            + "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var t = g.__gaiusRd32Trace;"
            + "var c = t && t.snapshotCheck;"
            + "if (c && typeof c.recordSnapshotCheck === 'function')"
            + " c.recordSnapshotCheck(sx, sy, sz, firstDifference, legacyLength, fastLength);")
    private static native void recordSnapshotCheckJs(int sx, int sy, int sz, int firstDifference,
            int legacyLength, int fastLength);

    @JSBody(params = "rd32Profile", script = ""
            + "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var flags = g.__gaiusLauncherFlags;"
            + "return !!(flags && (rd32Profile ? flags.meshSnapshotFast === true"
            + " : flags.meshSnapshotFastLegacy === true));")
    private static native boolean fastSnapshotEnabledJs(boolean rd32Profile);

    /**
     * Registers the version-specific result drainer (MeshKernelHooks.drainResults) and hooks
     * {@link #pumpResults()} into every frame of BrowserRenderScheduler.
     */
    public static void setDrainer(Runnable runnable) {
        drainer = runnable;
        BrowserRenderScheduler.setMeshResultPump(runnable == null ? null : MeshKernelBridge::pumpResults);
        // Resource reload invalidates old jobs but leaves the mesher enabled for the new epoch.
        BrowserMeshInstallQueue.setEpochBumpHook(runnable == null ? null : MeshKernelBridge::cancelAll);
    }

    /**
     * Cancels every section job still out (level reset or left, resources reloaded). Each one
     * still comes back as a "cancelled" record, so the drainer settles its bookkeeping.
     */
    public static void cancelAll() {
        confirmedTableEpoch = Integer.MIN_VALUE;
        RECORD_META_CACHE.clear();
        try {
            facadeCancelAll();
        } catch (RuntimeException ignored) {
            // The facade is gone; the answer timeout covers the jobs.
        }
    }

    /** Moves finished kernel results into the install queue; cheap when nothing finished. */
    public static void pumpResults() {
        Runnable current = drainer;
        if (current == null || draining) {
            return;
        }
        draining = true;
        try {
            current.run();
        } finally {
            draining = false;
        }
    }

    /**
     * Continues a bounded result drain from a new host turn. The facade keeps unpolled records in
     * its done queue, so this is needed when a wake delivered more than one activation can carry.
     */
    public static void scheduleResultPump() {
        if (resultPumpScheduled) {
            return;
        }
        resultPumpScheduled = true;
        HostLoop.postMacrotask(() -> HostLoop.startThread(() -> {
            resultPumpScheduled = false;
            deliverResults();
        }));
    }

    /** True while the facade has finished records that Java has not polled yet. */
    public static boolean hasResults() {
        try {
            return facadeHasResults();
        } catch (RuntimeException ignored) {
            return false;
        }
    }

    private static void onWake() {
        HostLoop.startThread(MeshKernelBridge::deliverResults);
    }

    /** Wake path: results into the install queue, then install what this frame's budget allows. */
    private static void deliverResults() {
        pumpResults();
        BrowserRenderScheduler.installReadyMeshes();
    }

    public static boolean hasTable(int epoch) {
        if (JsBatch.enabled() && confirmedTableEpoch == epoch) {
            return true;
        }
        boolean has = facadeHasTable(epoch);
        if (has && JsBatch.enabled()) {
            confirmedTableEpoch = epoch;
        }
        return has;
    }

    /**
     * Returns one validated model table loaded by the page cache, or null when the cache is not
     * ready or has no entry for the current asset hash and this resource pack scope. The facade
     * consumes the entry exactly once.
     */
    public static byte[] takeCachedTable(String scope) {
        try {
            Int8Array view = facadeTakeCachedTable(scope);
            return view == null ? null : view.copyToJavaArray();
        } catch (RuntimeException ignored) {
            return null;
        }
    }

    /** True once the asynchronous page cache lookup has completed. */
    public static boolean tableCacheReady() {
        try {
            return facadeTableCacheReady();
        } catch (RuntimeException ignored) {
            return true;
        }
    }

    /**
     * Persists the facade's current model table under {@code scope} (a resource pack stack whose
     * contents the asset hash identifies). Fresh exports only; a cached table is never stored back.
     */
    public static void storeTable(String scope) {
        try {
            facadeStoreTable(scope);
        } catch (RuntimeException ignored) {
            // The cache is an optimisation only.
        }
    }

    /** Hands a new model table to the facade (copied there); false when the facade is missing. */
    public static boolean setTable(byte[] bytes, int length, int epoch) {
        if (disabled || !dev.gaius.browser.kernel.KernelMirror.enabled("mesher")) {
            return false;
        }
        try {
            confirmedTableEpoch = Integer.MIN_VALUE;
            boolean ok = facadeSetTable(bytes, length, epoch);
            if (ok && JsBatch.enabled()) {
                confirmedTableEpoch = epoch;
            }
            return ok;
        } catch (RuntimeException error) {
            noteFailure("model table rejected: " + error);
            return false;
        }
    }

    /**
     * Submits one section job. {@code ids16} is used unless {@code header[H_WIDE]} is set, then
     * {@code ids32}. All arrays are reused by the caller; the facade copies them before returning.
     */
    public static boolean submit(int[] header, short[] ids16, int[] ids32, byte[] light, byte[] quarts,
            int[] palette, byte[] swamp, float[] floats, int[] packedStates, int packedStateLength) {
        if (!ready()) {
            return false;
        }
        boolean sent;
        if (header[H_WIDE] != 0) {
            sent = facadeSubmitWide(header, ids32, light, quarts, palette, swamp, floats,
                    packedStates, packedStateLength);
        } else {
            sent = facadeSubmit(header, ids16, light, quarts, palette, swamp, floats,
                    packedStates, packedStateLength);
        }
        if (sent) {
            submitted++;
        }
        return sent;
    }

    /** Next finished record, or null. */
    public static JSObject poll() {
        if (JsBatch.enabled() && JsArrays.LINEAR_MEMORY) {
            int metaAddr = JsArrays.scratch(44);
            JSObject record = facadePollWithMetaJs(metaAddr);
            if (record != null) {
                int[] meta = new int[11];
                for (int i = 0; i < 11; i++) {
                    meta[i] = JsArrays.getInt32(metaAddr + (i << 2));
                }
                if (RECORD_META_CACHE.size() >= 256) {
                    RECORD_META_CACHE.clear();
                }
                RECORD_META_CACHE.put(record, meta);
            }
            return record;
        }
        return facadePoll();
    }

    private static int[] cachedMeta(JSObject record) {
        return (record == null || RECORD_META_CACHE.isEmpty()) ? null : RECORD_META_CACHE.get(record);
    }

    @JSBody(params = "metaAddr", script = ""
            + "var scope = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var kernel = scope.__gaiusMeshKernel;"
            + "if (!kernel) return null;"
            + "var record = kernel.poll();"
            + "if (!record) return null;"
            + "var linear = scope.__gaiusLinear;"
            + "if (!linear.i32.length) linear.refresh();"
            + "var i32 = linear.i32, baseIdx = (metaAddr >>> 2);"
            + "i32[baseIdx] = record.ticket | 0;"
            + "i32[baseIdx + 1] = record.status | 0;"
            + "i32[baseIdx + 2] = record.visLo | 0;"
            + "i32[baseIdx + 3] = record.visHi | 0;"
            + "i32[baseIdx + 4] = record.detail | 0;"
            + "var quads = record.quads;"
            + "i32[baseIdx + 5] = quads ? (quads[0] | 0) : 0;"
            + "i32[baseIdx + 6] = quads ? (quads[1] | 0) : 0;"
            + "i32[baseIdx + 7] = quads ? (quads[2] | 0) : 0;"
            + "var res = record.result, layers = res && res.layers;"
            + "i32[baseIdx + 8] = layers && layers.solid && layers.solid.vertices ? layers.solid.vertices.byteLength : -1;"
            + "i32[baseIdx + 9] = layers && layers.cutout && layers.cutout.vertices ? layers.cutout.vertices.byteLength : -1;"
            + "i32[baseIdx + 10] = layers && layers.translucent && layers.translucent.vertices ? layers.translucent.vertices.byteLength : -1;"
            + "return record;")
    private static native JSObject facadePollWithMetaJs(int metaAddr);

    /**
     * Java is done with {@code record} (its vertices and order were copied out, or it will never be
     * installed): the facade hands the result buffer back to a kernel worker for reuse. No accessor
     * may read the record afterwards.
     */
    public static void release(JSObject record) {
        if (record != null && !RECORD_META_CACHE.isEmpty()) {
            RECORD_META_CACHE.remove(record);
        }
        releaseJs(record);
    }

    @JSBody(params = "record", script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "if (record && k && typeof k.release === 'function') k.release(record);")
    private static native void releaseJs(JSObject record);

    // --- record accessors ----------------------------------------------------------------------

    public static int ticket(JSObject record) {
        int[] meta = cachedMeta(record);
        return meta != null ? meta[0] : ticketJs(record);
    }

    @JSBody(params = "record", script = "return record.ticket | 0;")
    private static native int ticketJs(JSObject record);

    public static int status(JSObject record) {
        int[] meta = cachedMeta(record);
        return meta != null ? meta[1] : statusJs(record);
    }

    @JSBody(params = "record", script = "return record.status | 0;")
    private static native int statusJs(JSObject record);

    @JSBody(params = "record", script = "return record.code ? String(record.code) : '';")
    public static native String code(JSObject record);

    @JSBody(params = "record", script = "return record.message ? String(record.message) : '';")
    public static native String message(JSObject record);

    public static int quadCount(JSObject record, int layer) {
        int[] meta = cachedMeta(record);
        if (meta != null && layer >= 0 && layer <= 2) {
            return meta[5 + layer];
        }
        return quadCountJs(record, layer);
    }

    @JSBody(params = {"record", "layer"}, script = "return record.quads[layer] | 0;")
    private static native int quadCountJs(JSObject record, int layer);

    public static int visibilityLo(JSObject record) {
        int[] meta = cachedMeta(record);
        return meta != null ? meta[2] : visibilityLoJs(record);
    }

    @JSBody(params = "record", script = "return record.visLo | 0;")
    private static native int visibilityLoJs(JSObject record);

    public static int visibilityHi(JSObject record) {
        int[] meta = cachedMeta(record);
        return meta != null ? meta[3] : visibilityHiJs(record);
    }

    @JSBody(params = "record", script = "return record.visHi | 0;")
    private static native int visibilityHiJs(JSObject record);

    public static int detail(JSObject record) {
        int[] meta = cachedMeta(record);
        return meta != null ? meta[4] : detailJs(record);
    }

    @JSBody(params = "record", script = "return record.detail | 0;")
    private static native int detailJs(JSObject record);

    /**
     * Copies the vanilla BLOCK vertices of {@code layer} into {@code target} at {@code offset};
     * returns the bytes copied, or -1 when the record has no vertices for the layer.
     */
    @JSBody(params = {"record", "layer", "target", "offset"}, script = ""
            + "var names = ['solid', 'cutout', 'translucent'];"
            + "if (!record.result) return -1;"
            + "var l = record.result.layers[names[layer]];"
            + "if (!l || !l.vertices) return -1;"
            + "var v = l.vertices;"
            + "if (offset < 0 || offset + v.byteLength > target.length) return -1;"
            + "target.set(new Int8Array(v.buffer, v.byteOffset, v.byteLength), offset);"
            + "return v.byteLength;")
    private static native int copyVerticesJs(JSObject record, int layer, Int8Array target, int offset);

    public static int copyVertices(JSObject record, int layer, byte[] target, int offset) {
        Int8Array targetView = JsArrays.int8(target);
        int result = copyVerticesJs(record, layer, targetView, offset);
        JsArrays.readBack(targetView, target);
        return result;
    }

    /**
     * WebAssembly GC: copies the vanilla BLOCK vertices of {@code layer} straight into linear
     * memory at {@code address}, a direct buffer's address of at least {@code capacity} bytes
     * (BrowserMemory); returns the bytes copied, or -1 when the record has no vertices for the
     * layer or they do not fit. One copy, where {@link #copyVertices} needs a Java array (on
     * WebAssembly GC: a typed-array copy in, one out and the copy into the buffer).
     */
    public static int copyVerticesToLinear(JSObject record, int layer, long address, int capacity) {
        JsArrays.installLinearViews();
        return copyVerticesLinearJs(record, layer, (int) address, capacity);
    }

    @JSBody(params = {"record", "layer", "address", "capacity"}, script = ""
            + "var names = ['solid', 'cutout', 'translucent'];"
            + "if (!record.result) return -1;"
            + "var l = record.result.layers[names[layer]];"
            + "if (!l || !l.vertices) return -1;"
            + "var v = l.vertices;"
            + "if (v.byteLength > capacity) return -1;"
            + "var linear = globalThis.__gaiusLinear;"
            + "if (!linear.u8.length) { linear.refresh(); }"
            + "linear.u8.set(new Uint8Array(v.buffer, v.byteOffset, v.byteLength), address >>> 0);"
            + "return v.byteLength;")
    private static native int copyVerticesLinearJs(JSObject record, int layer, int address, int capacity);

    /** Bytes of vanilla BLOCK vertices the record holds for {@code layer}; -1 when absent. */
    public static int vertexBytes(JSObject record, int layer) {
        int[] meta = cachedMeta(record);
        if (meta != null && layer >= 0 && layer <= 2) {
            return meta[8 + layer];
        }
        return vertexBytesJs(record, layer);
    }

    @JSBody(params = {"record", "layer"}, script = ""
            + "var names = ['solid', 'cutout', 'translucent'];"
            + "if (!record.result) return -1;"
            + "var l = record.result.layers[names[layer]];"
            + "return l && l.vertices ? l.vertices.byteLength : -1;")
    private static native int vertexBytesJs(JSObject record, int layer);

    /** Copies the translucent quad order (farthest first) into {@code target}; -1 when absent. */
    @JSBody(params = {"record", "target"}, script = ""
            + "if (!record.result) return -1;"
            + "var o = record.result.layers.translucent.order;"
            + "if (!o || o.length > target.length) return -1;"
            + "target.set(new Int32Array(o.buffer, o.byteOffset, o.length));"
            + "return o.length;")
    private static native int copyTranslucentOrderJs(JSObject record, Int32Array target);

    public static int copyTranslucentOrder(JSObject record, int[] target) {
        Int32Array targetView = JsArrays.int32(target);
        int result = copyTranslucentOrderJs(record, targetView);
        JsArrays.readBack(targetView, target);
        return result;
    }

    // --- facade ---------------------------------------------------------------------------------

    @JSBody(script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "return !!k && typeof k.ready === 'function' && k.ready() === true;")
    private static native boolean facadeReady();

    @JSBody(params = "reason", script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "if (k && typeof k.disable === 'function') k.disable(reason);")
    private static native void facadeDisable(String reason);

    @JSBody(params = "wake", script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "if (k && typeof k.setWake === 'function') k.setWake(wake);")
    private static native void installWake(Wake wake);

    @JSBody(params = "epoch", script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "return !!k && k.hasTable(epoch) === true;")
    private static native boolean facadeHasTable(int epoch);

    @JSBody(params = "scope", script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "return k && typeof k.takeCachedTable === 'function' ? k.takeCachedTable(scope) : null;")
    private static native Int8Array facadeTakeCachedTable(String scope);

    @JSBody(params = "scope", script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "if (k && typeof k.storeTable === 'function') k.storeTable(scope);")
    private static native void facadeStoreTable(String scope);

    @JSBody(script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "return !k || typeof k.tableCacheReady !== 'function' || k.tableCacheReady() === true;")
    private static native boolean facadeTableCacheReady();

    @JSBody(params = {"bytes", "length", "epoch"}, script = ""
            + "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "return !!k && k.setTable(bytes, length, epoch) === true;")
    private static native boolean facadeSetTableJs(Int8Array bytes, int length, int epoch);

    private static boolean facadeSetTable(byte[] bytes, int length, int epoch) {
        return facadeSetTableJs(JsArrays.int8(bytes), length, epoch);
    }

    @JSBody(params = {"header", "ids", "light", "quarts", "palette", "swamp", "floats", "packed", "packedLength"}, script = ""
            + "const globalObject = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "const meshKernel = globalObject.__gaiusMeshKernel;"
            + "return !!meshKernel && meshKernel.submitJob(header, ids, light, quarts, palette, swamp, floats, packed, packedLength) === true;")
    private static native boolean facadeSubmitJs(Int32Array header, Int16Array ids, Int8Array light, Int8Array quarts, Int32Array palette, Int8Array swamp, Float32Array floats, Int32Array packed, int packedLength);

    private static boolean facadeSubmit(int[] header, short[] ids, byte[] light, byte[] quarts, int[] palette, byte[] swamp, float[] floats, int[] packed, int packedLength) {
        if (JsBatch.enabled() && JsArrays.LINEAR_MEMORY) {
            return facadeSubmitLinear(false, header, ids, null, light, quarts, palette, swamp, floats, packed, packedLength);
        }
        return facadeSubmitJs(JsArrays.int32(header), JsArrays.int16(ids), JsArrays.int8(light), JsArrays.int8(quarts), JsArrays.int32(palette), JsArrays.int8(swamp), JsArrays.float32(floats), JsArrays.int32(packed), packedLength);
    }

    @JSBody(params = {"header", "ids", "light", "quarts", "palette", "swamp", "floats", "packed", "packedLength"}, script = ""
            + "const globalObject = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "const meshKernel = globalObject.__gaiusMeshKernel;"
            + "return !!meshKernel && meshKernel.submitJob(header, ids, light, quarts, palette, swamp, floats, packed, packedLength) === true;")
    private static native boolean facadeSubmitWideJs(Int32Array header, Int32Array ids, Int8Array light, Int8Array quarts, Int32Array palette, Int8Array swamp, Float32Array floats, Int32Array packed, int packedLength);

    private static boolean facadeSubmitWide(int[] header, int[] ids, byte[] light, byte[] quarts, int[] palette, byte[] swamp, float[] floats, int[] packed, int packedLength) {
        if (JsBatch.enabled() && JsArrays.LINEAR_MEMORY) {
            return facadeSubmitLinear(true, header, null, ids, light, quarts, palette, swamp, floats, packed, packedLength);
        }
        return facadeSubmitWideJs(JsArrays.int32(header), JsArrays.int32(ids), JsArrays.int8(light), JsArrays.int8(quarts), JsArrays.int32(palette), JsArrays.int8(swamp), JsArrays.float32(floats), JsArrays.int32(packed), packedLength);
    }

    private static boolean facadeSubmitLinear(boolean wide, int[] header, short[] ids16, int[] ids32,
            byte[] light, byte[] quarts, int[] palette, byte[] swamp, float[] floats, int[] packed, int packedLength) {
        int hdrLen = header.length;
        int idsLen = wide ? ids32.length : ids16.length;
        int lightLen = light.length;
        int quartsLen = quarts.length;
        int palLen = palette.length;
        int swampLen = swamp.length;
        int floatsLen = floats.length;
        int packedLen = packed == null ? 0 : Math.min(packed.length, Math.max(0, packedLength));
        int off = 72; // 18-int descriptor header
        int hdrOff = off; off += hdrLen << 2;
        int idsOff = off; off += ((wide ? (idsLen << 2) : (idsLen << 1)) + 3) & ~3;
        int lightOff = off; off += (lightLen + 3) & ~3;
        int quartsOff = off; off += (quartsLen + 3) & ~3;
        int palOff = off; off += palLen << 2;
        int swampOff = off; off += (swampLen + 3) & ~3;
        int floatsOff = off; off += floatsLen << 2;
        int packedOff = off; off += packedLen << 2;
        int base = JsArrays.scratch(off);
        JsArrays.putInt32(base, wide ? 1 : 0);
        JsArrays.putInt32(base + 4, packedLength);
        JsArrays.putInt32(base + 8, hdrOff);
        JsArrays.putInt32(base + 12, hdrLen);
        JsArrays.putInt32(base + 16, idsOff);
        JsArrays.putInt32(base + 20, idsLen);
        JsArrays.putInt32(base + 24, lightOff);
        JsArrays.putInt32(base + 28, lightLen);
        JsArrays.putInt32(base + 32, quartsOff);
        JsArrays.putInt32(base + 36, quartsLen);
        JsArrays.putInt32(base + 40, palOff);
        JsArrays.putInt32(base + 44, palLen);
        JsArrays.putInt32(base + 48, swampOff);
        JsArrays.putInt32(base + 52, swampLen);
        JsArrays.putInt32(base + 56, floatsOff);
        JsArrays.putInt32(base + 60, floatsLen);
        JsArrays.putInt32(base + 64, packedOff);
        JsArrays.putInt32(base + 68, packed == null ? -1 : packedLen);
        JsArrays.writeInt32At(base + hdrOff, header, 0, hdrLen);
        if (wide) {
            JsArrays.writeInt32At(base + idsOff, ids32, 0, idsLen);
        } else {
            JsArrays.writeInt16At(base + idsOff, ids16, 0, idsLen);
        }
        JsArrays.writeInt8At(base + lightOff, light, 0, lightLen);
        JsArrays.writeInt8At(base + quartsOff, quarts, 0, quartsLen);
        JsArrays.writeInt32At(base + palOff, palette, 0, palLen);
        JsArrays.writeInt8At(base + swampOff, swamp, 0, swampLen);
        JsArrays.writeFloat32At(base + floatsOff, floats, 0, floatsLen);
        if (packedLen > 0) {
            JsArrays.writeInt32At(base + packedOff, packed, 0, packedLen);
        }
        return facadeSubmitLinearJs(base);
    }

    @JSBody(params = "baseAddr", script = ""
            + "const scope = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "const meshKernel = scope.__gaiusMeshKernel;"
            + "if (!meshKernel) return false;"
            + "const linear = scope.__gaiusLinear;"
            + "if (!linear.i32.length) linear.refresh();"
            + "const baseByte = baseAddr >>> 0, desc = linear.i32, descIdx = baseByte >>> 2;"
            + "const wide = desc[descIdx] !== 0, packedLength = desc[descIdx + 1] | 0;"
            + "const hdr = linear.i32.subarray((baseByte + desc[descIdx + 2]) >>> 2, ((baseByte + desc[descIdx + 2]) >>> 2) + desc[descIdx + 3]);"
            + "const ids = wide"
            + "  ? linear.i32.subarray((baseByte + desc[descIdx + 4]) >>> 2, ((baseByte + desc[descIdx + 4]) >>> 2) + desc[descIdx + 5])"
            + "  : linear.i16.subarray((baseByte + desc[descIdx + 4]) >>> 1, ((baseByte + desc[descIdx + 4]) >>> 1) + desc[descIdx + 5]);"
            + "const light = linear.i8.subarray(baseByte + desc[descIdx + 6], baseByte + desc[descIdx + 6] + desc[descIdx + 7]);"
            + "const quarts = linear.i8.subarray(baseByte + desc[descIdx + 8], baseByte + desc[descIdx + 8] + desc[descIdx + 9]);"
            + "const pal = linear.i32.subarray((baseByte + desc[descIdx + 10]) >>> 2, ((baseByte + desc[descIdx + 10]) >>> 2) + desc[descIdx + 11]);"
            + "const swamp = linear.i8.subarray(baseByte + desc[descIdx + 12], baseByte + desc[descIdx + 12] + desc[descIdx + 13]);"
            + "const floats = linear.f32.subarray((baseByte + desc[descIdx + 14]) >>> 2, ((baseByte + desc[descIdx + 14]) >>> 2) + desc[descIdx + 15]);"
            + "const packedLen = desc[descIdx + 17] | 0;"
            + "const packed = packedLen < 0 ? null : linear.i32.subarray((baseByte + desc[descIdx + 16]) >>> 2, ((baseByte + desc[descIdx + 16]) >>> 2) + packedLen);"
            + "return meshKernel.submitJob(hdr, ids, light, quarts, pal, swamp, floats, packed, packedLength) === true;")
    private static native boolean facadeSubmitLinearJs(int baseAddr);

    @JSBody(script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "if (k && typeof k.cancelAll === 'function') k.cancelAll();")
    private static native void facadeCancelAll();

    @JSBody(script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "if (!k) return null;"
            + "var r = k.poll();"
            + "return r ? r : null;")
    private static native JSObject facadePoll();

    @JSBody(script = "var g = typeof globalThis !== 'undefined' ? globalThis : self;"
            + "var k = g.__gaiusMeshKernel;"
            + "if (!k) return false;"
            + "if (typeof k.hasResults === 'function') return k.hasResults() === true;"
            + "if (typeof k.status === 'function') { var s = k.status(); return !!s && (s.queued | 0) > 0; }"
            + "return false;")
    private static native boolean facadeHasResults();

    // --- telemetry ------------------------------------------------------------------------------

    private static void maybePublish() {
        if (++sinceLastPublish < PUBLISH_INTERVAL) {
            return;
        }
        sinceLastPublish = 0;
        try {
            publish((double) submitted, (double) meshed, (double) vanillaFallbacks, (double) failures,
                    (double) blendSkips, snapshotNanos / 1.0e6, installNanos / 1.0e6, disabled);
        } catch (RuntimeException ignored) {
            // Telemetry is optional.
        }
    }

    @JSBody(params = {"submitted", "meshed", "fallbacks", "failures", "blendSkips", "snapshotMs", "installMs",
            "disabled"},
            script = "const globalObject = typeof globalThis !== 'undefined' ? globalThis : self;"
                    + "const state = globalObject.__gaiusChunkPipelineTelemetry || (globalObject.__gaiusChunkPipelineTelemetry = {});"
                    + "state.meshKernelSubmitted = submitted;"
                    + "state.meshKernelMeshed = meshed;"
                    + "state.meshKernelVanillaFallbacks = fallbacks;"
                    + "state.meshKernelFailures = failures;"
                    + "state.meshKernelBlendSkips = blendSkips;"
                    + "state.meshKernelSnapshotMs = snapshotMs;"
                    + "state.meshKernelInstallMs = installMs;"
                    + "state.meshKernelDisabled = disabled;")
    private static native void publish(double submitted, double meshed, double fallbacks, double failures,
            double blendSkips, double snapshotMs, double installMs, boolean disabled);
}
