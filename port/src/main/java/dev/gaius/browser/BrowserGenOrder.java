package dev.gaius.browser;

import dev.gaius.browser.ops.VersionOps;
import org.teavm.jso.JSBody;

/**
 * Same-order worldgen experiment of the integrated-server Worker (default off). When the page sent a
 * {@code gaiusGenOrder} diagnostic config (a list of chunk requests), the first server tick whose
 * overworld exists runs that list through {@code VersionOps.genOrderStart}: one blocking chunk request at
 * a time, in the given order, and every requested FULL chunk is dumped in a text form a JVM run of the
 * same list can be compared with (port/scripts/worldgen-genorder). Results go to
 * {@code globalThis.__gaiusGenOrderOut}; nothing here runs unless the config is present.
 */
public final class BrowserGenOrder {
    private static boolean armed = true;

    private BrowserGenOrder() {
    }

    /** Called on the server thread at the start of every tick. */
    public static void tick(Object server) {
        if (!armed || server == null) {
            return;
        }
        String spec = spec();
        if (spec.isEmpty()) {
            armed = false;
            return;
        }
        try {
            if (VersionOps.INSTANCE.genOrderStart(server, spec)) {
                armed = false;
            }
        } catch (RuntimeException | Error failure) {
            armed = false;
            fail(String.valueOf(failure));
        }
    }

    public static void begin() {
        publishState("running", "");
    }

    public static void chunk(int op, String record) {
        publishChunk(op, record);
    }

    public static void log(String line) {
        publishLog(line);
    }

    public static void finish(String summary, String table) {
        publishFinish(summary, table);
    }

    /**
     * Called by the opt-in ChunkStep.apply recorder (TelemetryPatches, debug build flag): one entry per status
     * step of every chunk, in execution order, when the harness sent {@code gaiusGenOrderRing}.
     */
    public static void statusBegin(int x, int z, String status) {
        recordStatus(x, z, status);
    }

    public static void fail(String message) {
        publishState("error", message);
    }

    @JSBody(params = {"x", "z", "status"}, script = """
            if (globalThis.__gaiusGenOrderRingOn !== true) return;
            const ring = globalThis.__gaiusGenOrderRing || (globalThis.__gaiusGenOrderRing = []);
            if (ring.length < 65536) ring.push({seq: ring.length + 1, x: x, z: z, status: String(status), phase: 'begin'});
            """)
    private static native void recordStatus(int x, int z, String status);

    @JSBody(script = "return String(globalThis.__gaiusGenOrder || '');")
    private static native String spec();

    @JSBody(params = {"state", "message"}, script = """
            const out = globalThis.__gaiusGenOrderOut ||
              (globalThis.__gaiusGenOrderOut = {state: 'idle', chunks: {}, log: [], summary: '', table: '', error: ''});
            out.state = String(state);
            if (state === 'error') out.error = String(message);
            """)
    private static native void publishState(String state, String message);

    @JSBody(params = {"op", "record"}, script = """
            const out = globalThis.__gaiusGenOrderOut;
            if (out) out.chunks[String(op)] = String(record);
            """)
    private static native void publishChunk(int op, String record);

    @JSBody(params = {"line"}, script = """
            const out = globalThis.__gaiusGenOrderOut;
            if (out) { out.log.push(String(line)); if (out.log.length > 512) out.log.shift(); }
            """)
    private static native void publishLog(String line);

    @JSBody(params = {"summary", "table"}, script = """
            const out = globalThis.__gaiusGenOrderOut;
            if (out) { out.summary = String(summary); out.table = String(table); out.state = 'done'; }
            """)
    private static native void publishFinish(String summary, String table);
}
