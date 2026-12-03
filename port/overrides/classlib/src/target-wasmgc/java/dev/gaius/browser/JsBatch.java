package dev.gaius.browser;

import org.teavm.interop.Address;
import org.teavm.jso.JSBody;

/**
 * WebAssembly GC implementation of the opt-in {@code ?jsbatch=1} boundary-batching coordinator.
 *
 * <p>Holds the cached boot-time switch, realm-constant Worker predicate, per-frame telemetry flush
 * hooks, and a 5-int linear-memory status block written by {@code gpu-glue.js} on device state
 * transitions and fence completions so hot predicates execute as single Wasm loads with zero
 * Wasm-to-JS calls.</p>
 */
public final class JsBatch {
    private static int enabledState;
    private static int workerState;
    private static int statusBlockAddress;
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
        statusBlockAddress = address;
    }

    public static int statusAddress() {
        return statusBlockAddress;
    }

    /** Returns 1 if usable, 0 if lost/unavailable, or -1 when no shared status block is bound. */
    public static int webGpuDeviceUsable() {
        int addr = statusBlockAddress;
        if (addr == 0) {
            return -1;
        }
        return Address.fromInt(addr).getInt();
    }

    /** Returns 1 if WebGPU context is active & available, 0 if not, or -1 when unbound. */
    public static int webGpuContextAvailable() {
        int addr = statusBlockAddress;
        if (addr == 0) {
            return -1;
        }
        return Address.fromInt(addr + 4).getInt();
    }

    public static int gpuGeneration() {
        int addr = statusBlockAddress;
        if (addr == 0) {
            return 0;
        }
        return Address.fromInt(addr + 8).getInt();
    }

    public static int completedFenceEpoch() {
        int addr = statusBlockAddress;
        if (addr == 0) {
            return 0;
        }
        return Address.fromInt(addr + 12).getInt();
    }

    public static int failedFenceEpoch() {
        int addr = statusBlockAddress;
        if (addr == 0) {
            return 0;
        }
        return Address.fromInt(addr + 16).getInt();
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
