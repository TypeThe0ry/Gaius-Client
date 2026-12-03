package dev.gaius.browser;

import org.teavm.jso.JSBody;

/**
 * Opt-in Wasm-to-JS boundary batching switch ({@code ?jsbatch=1}, default off).
 *
 * <p>On the JavaScript target this class caches the switch and realm-constant predicates, and runs
 * registered frame-end telemetry flushes. On the WebAssembly GC target its sibling in
 * {@code src/target-wasmgc/java} also exposes direct linear-memory reads of the shared GPU status
 * block without crossing into JavaScript.</p>
 */
public final class JsBatch {
    private static int enabledState;
    private static int workerState;
    private static Runnable frameFlush1;
    private static Runnable frameFlush2;
    private static Runnable gpuFlush;

    private JsBatch() {
    }

    /**
     * True when boundary batching is enabled via explicit override ({@code __gaiusJsBatch},
     * {@code __gaiusSwitches.jsbatch}, or {@code ?jsbatch=1|0}) or the profile's
     * {@code __gaiusJsBatchDefault} flag.
     */
    public static boolean enabled() {
        int state = enabledState;
        if (state == 0) {
            try {
                state = readEnabledJs() ? 1 : -1;
            } catch (Throwable ignored) {
                state = -1;
            }
            enabledState = state;
        }
        return state > 0;
    }

    /** Realm-constant WorkerGlobalScope check, cached after first read. */
    public static boolean isWorkerRuntime() {
        int state = workerState;
        if (state == 0) {
            try {
                state = isWorkerRuntimeJs() ? 1 : -1;
            } catch (Throwable ignored) {
                state = -1;
            }
            workerState = state;
        }
        return state > 0;
    }

    public static void registerStatusBlock(int address) {
        // Linear-memory status block is WasmGC-only.
    }

    public static int statusAddress() {
        return 0;
    }

    /** Returns 1 if usable, 0 if lost/unavailable, or -1 when no shared status block is bound. */
    public static int webGpuDeviceUsable() {
        return -1;
    }

    /** Returns 1 if WebGPU context is active & available, 0 if not, or -1 when unbound. */
    public static int webGpuContextAvailable() {
        return -1;
    }

    public static int gpuGeneration() {
        return 0;
    }

    public static int completedFenceEpoch() {
        return 0;
    }

    public static int failedFenceEpoch() {
        return 0;
    }

    public static void registerFrameFlush(Runnable callback) {
        if (callback == null || callback == frameFlush1 || callback == frameFlush2) {
            return;
        }
        if (frameFlush1 == null) {
            frameFlush1 = callback;
        } else if (frameFlush2 == null) {
            frameFlush2 = callback;
        }
    }

    public static void flushFrameEnd() {
        Runnable a = frameFlush1;
        if (a != null) {
            a.run();
        }
        Runnable b = frameFlush2;
        if (b != null) {
            b.run();
        }
    }

    public static void registerGpuFlush(Runnable callback) {
        gpuFlush = callback;
    }

    /** Flushes any buffered WebGPU commands before an external JS pass encodes on the same encoder. */
    public static void flushGpuCommands() {
        Runnable callback = gpuFlush;
        if (callback != null) {
            callback.run();
        }
    }

    @JSBody(script = """
            if (globalThis.__gaiusJsBatch === true) return true;
            if (globalThis.__gaiusJsBatch === false) return false;
            if (globalThis.__gaiusSwitches && typeof globalThis.__gaiusSwitches.jsbatch === 'boolean') {
              return globalThis.__gaiusSwitches.jsbatch;
            }
            try {
              var s = globalThis.location && globalThis.location.search ? String(globalThis.location.search) : '';
              var m = s.match(/[?&]jsbatch=([^&]*)/gi);
              if (m && m.length > 0) {
                var v = m[m.length - 1].split('=')[1] || '';
                if (/^(0|false|off)$/i.test(v)) return false;
                if (/^(1|true|on)$/i.test(v)) return true;
              }
            } catch (_) {
            }
            return globalThis.__gaiusJsBatchDefault === true;
            """)
    private static native boolean readEnabledJs();

    @JSBody(script = "return typeof WorkerGlobalScope !== 'undefined' && globalThis instanceof WorkerGlobalScope;")
    private static native boolean isWorkerRuntimeJs();
}
