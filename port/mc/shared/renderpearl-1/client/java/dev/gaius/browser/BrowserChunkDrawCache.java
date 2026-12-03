package dev.gaius.browser;

import com.mojang.renderpearl.api.buffers.GpuBuffer;
import com.mojang.renderpearl.api.pipeline.IndexType;
import java.util.List;
import net.minecraft.client.renderer.chunk.SectionMesh;
import net.minecraft.client.renderer.chunk.SectionRenderDispatcher;
import org.teavm.jso.JSBody;

/**
 * Stable inputs to the 26.3 terrain draw-group loop. Never caches a frame's group or uniform itself;
 * whole-frame replay controlled by {@code cpuesdg} lives in {@link BrowserChunkFrameReuse}.
 */
public final class BrowserChunkDrawCache {
    // Bit 0: ?chunkcache=1, bit 1: cpuesdg (frame replay on top of this cache), bit 2: counters.
    private static final int FLAGS = flagsAtStartup();
    private static final boolean ENABLED = (FLAGS & 3) != 0;
    private static final boolean FRAME_REUSE = (FLAGS & 2) != 0;
    private static final boolean MEASURE = (FLAGS & 4) != 0;
    private static Object clearEpoch;
    private static int sections;
    private static int rebuilt;
    private static int draws;

    static {
        if (ENABLED) clearEpoch = new Object();
    }

    private BrowserChunkDrawCache() { }

    public static boolean enabled() { return ENABLED; }

    /** When enabled, {@link BrowserChunkFrameReuse} replays unchanged frames. Implies {@link #enabled()}. */
    public static boolean frameReuse() { return FRAME_REUSE; }

    public static boolean measure() { return MEASURE; }

    /** Coarse teardown invalidation; ordinary allocation changes invalidate only their mesh. */
    public static void clear() { clearEpoch = new Object(); }

    public static Entry entry(Entry previous, SectionRenderDispatcher dispatcher) {
        if (previous != null && previous.epoch == clearEpoch && previous.dispatcher == dispatcher) {
            if (!previous.ready) {
                // Do not publish a partial previous extraction, e.g. after an exception.
                java.util.Arrays.fill(previous.layers, null);
            }
            return previous;
        }
        return new Entry(dispatcher);
    }

    /** Owned by its compiled mesh, and only used under the dispatcher lock. */
    public static final class Entry {
        private final SectionRenderDispatcher dispatcher;
        private final Object epoch = clearEpoch;
        private final Draw[] layers = new Draw[BrowserChunkSectionLayers.values().length];
        private boolean ready;

        private Entry(SectionRenderDispatcher dispatcher) { this.dispatcher = dispatcher; }

        public Draw draw(int layer) {
            Draw draw = layers[layer];
            if (MEASURE && draw != null) draws++;
            return draw;
        }
    }

    public record Draw(SectionMesh.SectionDraw spec, int groupHash, GpuBuffer vertexBuffer,
                       GpuBuffer indexBuffer, IndexType indexType, int firstIndex, int baseVertex) { }

    public static void remember(Entry entry, int layer, SectionMesh.SectionDraw spec, int groupHash,
                                GpuBuffer vertexBuffer, GpuBuffer indexBuffer, IndexType indexType,
                                int firstIndex, int baseVertex) {
        if (MEASURE) draws++;
        if (entry != null) {
            entry.layers[layer] = new Draw(spec, groupHash, vertexBuffer, indexBuffer, indexType,
                    firstIndex, baseVertex);
        }
    }

    public static void beginFrame() {
        sections = 0;
        rebuilt = 0;
        draws = 0;
    }

    /** Indexed draws emitted by the current full extraction; counted only with the counters on. */
    public static int drawsThisFrame() { return draws; }

    public static boolean beginSection(Entry entry) {
        boolean hit = entry != null && entry.ready;
        if (MEASURE) {
            sections++;
            if (!hit) rebuilt++;
        }
        return hit;
    }

    public static void endSection(Entry entry) {
        if (entry != null) entry.ready = true;
    }

    public static void endFrame() {
        if (MEASURE) publish(sections, rebuilt, true);
    }

    public static void baseline(List<?> visible, SectionRenderDispatcher dispatcher) {
        if (MEASURE) {
            int size = dispatcher == null ? 0 : visible.size();
            publish(size, size, false);
        }
    }

    @JSBody(script = """
            const p = new URLSearchParams(globalThis.location?.search || '');
            const cpuesdg = p.get('cpuesdg');
            const replay = cpuesdg === '1' || (cpuesdg !== '0' && globalThis.__gaiusCpuesdgDefault === true);
            return (p.get('chunkcache') === '1' ? 1 : 0) | (replay ? 2 : 0)
                | (p.get('chunkcachecount') === '1' || p.get('cpuesdgcount') === '1' ? 4 : 0);
            """)
    private static native int flagsAtStartup();

    @JSBody(params = {"total", "rebuilt", "enabled"}, script = """
            const s = globalThis.__gaiusChunkCache ??= {
              enabled: !!enabled, frames: 0, total: 0, rebuilt: 0, recent: new Array(2048)
            };
            s.recent[s.frames % s.recent.length] = [total, rebuilt];
            s.frames++;
            s.total += total;
            s.rebuilt += rebuilt;
            """)
    private static native void publish(int total, int rebuilt, boolean enabled);
}
