// SPDX-FileCopyrightText: 2026 TypeTheory (Gaius original)
// SPDX-License-Identifier: MIT

package dev.gaius.browser.render;

import dev.gaius.gpu.webgpu.GpuPoolSizing;
import net.minecraft.client.Minecraft;
import org.teavm.jso.JSBody;

/** Renderpearl capacity policy; ownership and retirement remain with the original pools. */
public final class BrowserGpuPoolPolicy {
    private static final boolean GROW = poolGrowEnabled();

    private BrowserGpuPoolPolicy() {}

    @JSBody(script = "return globalThis.__gaiusMemoryConfig?.gaiusPoolGrow !== false;")
    private static native boolean poolGrowEnabled();

    public static int browserUniformCapacity(int demandStart) {
        return GROW ? demandStart : 32767;
    }

    private static int renderDistance() {
        Minecraft client = Minecraft.getInstance();
        return client != null && client.options != null ? client.options.getEffectiveRenderDistance() : 8;
    }

    public static long vertexHeap(int original, long request, int alignment, int existing) {
        // SectionRenderDispatcher uses 16 MiB for vertices; leave the 4 MiB index heap alone.
        if (!GROW || original != 16 * 1024 * 1024) return original;
        return GpuPoolSizing.vertexHeap(request, alignment, existing, renderDistance());
    }

    public static int stagedQuantum(int usage, int request, int original) {
        return GROW && usage == 40 ? GpuPoolSizing.stagedVertexQuantum(request, original) : original;
    }

    public static int uniformFloor(String label, int requested) {
        if (!GROW) return requested;
        // Keep explicit A/B capacities as a floor; allow users to select vanilla-sized starts.
        int defaultFloor = "Dynamic Transforms UBO".equals(label) ? 64 : 256;
        if (requested > 2048) return Integer.highestOneBit(requested - 1) << 1;
        return Math.min(requested, defaultFloor);
    }

    public static int endUniformFrame(GpuPoolSizing.UniformWindow window, String label, int usage,
            int used, int capacity, int stride) {
        // 128 = uniform; 32 here is the vertex storage for instanced section data.
        if (!GROW || (usage != 128 && !"Chunk Sections Instanced".equals(label))) return capacity;
        long previousPeak = window.peakBlocks();
        int next = window.endFrame(used, capacity, renderDistance());
        // Instrument only opt-in experiments, and do not cross the JS bridge on every frame.
        if (next != capacity || previousPeak != window.peakBlocks()) {
            report(label, window.peakBlocks() * stride, next * (double) stride);
        }
        return next;
    }

    @JSBody(params = {"label", "peak", "capacity"}, script = """
            const pools = globalThis.__gaiusGpuPoolProbe;
            if (pools) pools[label] = {peak, capacity};
            """)
    private static native void report(String label, double peak, double capacity);
}
