package dev.gaius.browser;

import dev.gaius.browser.render.BrowserSectionSliceCache;
import it.unimi.dsi.fastutil.objects.ObjectArrayList;
import java.util.List;
import java.util.Map;
import net.minecraft.client.renderer.DynamicGpuData;
import net.minecraft.client.renderer.chunk.ChunkSectionLayer;
import net.minecraft.client.renderer.chunk.SectionMesh;
import net.minecraft.client.renderer.chunk.SectionRenderDispatcher;
import net.minecraft.util.Util;
import org.teavm.jso.JSBody;

/**
 * {@code ?cpuesdg=1} (26.3 only): replays the previous output of
 * {@code LevelRenderer.extractSectionDrawGroups} when none of its inputs changed.
 *
 * <p>Main-source class (compiled after the client overrides, so it can use the slice cache and
 * telemetry). Reached only from the patched {@code gaius$extractCachedSectionDrawGroups}, after
 * {@link BrowserChunkDrawCache#frameReuse()}; with the switch off this class is never initialized.
 *
 * <p>The extraction output (section uniforms, draw groups and their indexed draws, and the shared
 * index maximum) is a pure function of: the ordered visible section list; each section's mesh and
 * render origin; every uber buffer slice (covered by {@link BrowserSectionSliceCache#generation()},
 * which changes on every allocationMap put, remove and clear); the dispatcher; the translucent order
 * flag; and each section's fade-in visibility. The first five are compared each frame (identity and
 * ints, no allocation). Visibility depends on the time and on {@code updateUploadTime}, so it is
 * recomputed for every emitted section uniform every frame, and a new uniform record is created only
 * when its value changed. Groups, draws and uniform records are immutable once published, so the
 * same objects are handed out again; a full extraction always creates new ones and never mutates the
 * snapshot. Everything runs on the render thread under the dispatcher lock, as the original loop.
 */
public final class BrowserChunkFrameReuse {
    private static final ChunkSectionLayer[] LAYERS = BrowserChunkSectionLayers.values();

    /** Set by a miss whose outputs started empty; consumed by {@link #record}. */
    private static boolean armed;
    private static boolean valid;
    private static SectionRenderDispatcher dispatcher;
    private static boolean ordered;
    private static long fade;
    private static Object generation;
    private static int largest;

    private static int sectionCount;
    private static SectionRenderDispatcher.RenderSection[] sections = new SectionRenderDispatcher.RenderSection[0];
    private static SectionMesh[] meshes = new SectionMesh[0];
    private static int[] origins = new int[0];

    private static int infoCount;
    private static DynamicGpuData.ChunkSectionInfo[] infos = new DynamicGpuData.ChunkSectionInfo[0];
    private static int[] infoSection = new int[0];
    private static int[] infoVisibility = new int[0];

    private static final Object[][] groups = new Object[LAYERS.length][];
    private static final int[] groupCounts = new int[LAYERS.length];
    private static int drawCount;

    private BrowserChunkFrameReuse() { }

    /**
     * Returns the replayed shared index maximum ({@code >= 0}) after filling the outputs, or
     * {@code -1} with the outputs untouched when the full extraction has to run.
     */
    @SuppressWarnings({"unchecked", "rawtypes"})
    public static int replay(ObjectArrayList<SectionRenderDispatcher.RenderSection> visible,
                             SectionRenderDispatcher currentDispatcher, boolean respectTranslucentOrder,
                             double fadeSeconds, List sectionInfos, Map drawGroups, Object world) {
        armed = false;
        if (currentDispatcher == null || !sectionInfos.isEmpty()) return miss(0);
        for (ChunkSectionLayer layer : LAYERS) {
            List out = (List) drawGroups.get(layer);
            if (out == null || !out.isEmpty()) return miss(0);
        }
        armed = true;
        int n = visible.size();
        long fadeMillis = Util.toMillis(fadeSeconds);
        if (!valid || currentDispatcher != dispatcher || respectTranslucentOrder != ordered || fadeMillis != fade
                || n != sectionCount || BrowserSectionSliceCache.generation() != generation) {
            return miss(0);
        }
        Object[] current = visible.elements();
        currentDispatcher.lock();
        try {
            for (int i = 0, o = 0; i < n; i++, o += 3) {
                SectionRenderDispatcher.RenderSection section = (SectionRenderDispatcher.RenderSection) current[i];
                if (section != sections[i] || section.getSectionMesh() != meshes[i]) return miss(i + 1);
                var origin = section.getRenderOrigin();
                if (origin.getX() != origins[o] || origin.getY() != origins[o + 1] || origin.getZ() != origins[o + 2]) {
                    return miss(i + 1);
                }
            }
            BrowserChunkDrawTelemetry.beginPrepare(world);
            long now = Util.getMillis();
            int refreshed = 0;
            // One exact allocation instead of the growth steps the per-section add() would take.
            if (sectionInfos instanceof java.util.ArrayList<?> list) list.ensureCapacity(infoCount);
            for (int j = 0; j < infoCount; j++) {
                float visibility = sections[infoSection[j]].getVisibility(now, fadeMillis);
                int bits = Float.floatToRawIntBits(visibility);
                DynamicGpuData.ChunkSectionInfo info = infos[j];
                if (bits != infoVisibility[j]) {
                    info = new DynamicGpuData.ChunkSectionInfo(info.x(), info.y(), info.z(), visibility);
                    infos[j] = info;
                    infoVisibility[j] = bits;
                    refreshed++;
                }
                BrowserChunkDrawTelemetry.registerSection(j, info.x(), info.y(), info.z());
                sectionInfos.add(info);
            }
            for (int l = 0; l < LAYERS.length; l++) {
                int count = groupCounts[l];
                if (count == 0) continue;
                List out = (List) drawGroups.get(LAYERS[l]);
                Object[] cached = groups[l];
                for (int g = 0; g < count; g++) out.add(cached[g]);
            }
            if (BrowserChunkDrawCache.measure()) publish(true, n, infoCount, refreshed, 0, totalGroups(), drawCount);
            return largest;
        } finally {
            currentDispatcher.unlock();
        }
    }

    /** Snapshots the outputs of a full extraction that {@link #replay} armed. */
    @SuppressWarnings({"rawtypes"})
    public static void record(int largestIndexCount, ObjectArrayList<SectionRenderDispatcher.RenderSection> visible,
                              SectionRenderDispatcher currentDispatcher, boolean respectTranslucentOrder,
                              double fadeSeconds, List sectionInfos, Map drawGroups) {
        if (!armed) return;
        armed = false;
        int n = visible.size();
        int m = sectionInfos.size();
        if (sections.length < n) {
            int capacity = Math.max(n, sections.length + (sections.length >> 1));
            sections = new SectionRenderDispatcher.RenderSection[capacity];
            meshes = new SectionMesh[capacity];
            origins = new int[capacity * 3];
        }
        if (infos.length < m) {
            int capacity = Math.max(m, infos.length + (infos.length >> 1));
            infos = new DynamicGpuData.ChunkSectionInfo[capacity];
            infoSection = new int[capacity];
            infoVisibility = new int[capacity];
        }
        Object[] current = visible.elements();
        int s = 0;
        for (int i = 0, o = 0; i < n; i++, o += 3) {
            SectionRenderDispatcher.RenderSection section = (SectionRenderDispatcher.RenderSection) current[i];
            sections[i] = section;
            meshes[i] = section.getSectionMesh();
            var origin = section.getRenderOrigin();
            origins[o] = origin.getX();
            origins[o + 1] = origin.getY();
            origins[o + 2] = origin.getZ();
        }
        // Uniform j belongs to the next section, in visible order, with the same render origin.
        for (int j = 0; j < m; j++) {
            DynamicGpuData.ChunkSectionInfo info = (DynamicGpuData.ChunkSectionInfo) sectionInfos.get(j);
            while (s < n && (origins[3 * s] != info.x() || origins[3 * s + 1] != info.y()
                    || origins[3 * s + 2] != info.z())) {
                s++;
            }
            if (s == n) {
                forget(n, j);
                return;
            }
            infos[j] = info;
            infoSection[j] = s++;
            infoVisibility[j] = Float.floatToRawIntBits(info.visibility());
        }
        for (int l = 0; l < LAYERS.length; l++) {
            List out = (List) drawGroups.get(LAYERS[l]);
            int count = out.size();
            Object[] cached = groups[l];
            if (cached == null || cached.length < count) {
                cached = new Object[Math.max(count, cached == null ? 4 : cached.length + (cached.length >> 1))];
                groups[l] = cached;
            }
            for (int g = 0; g < count; g++) cached[g] = out.get(g);
            for (int g = count; g < groupCounts[l]; g++) cached[g] = null;
            groupCounts[l] = count;
        }
        for (int i = n; i < sectionCount; i++) {
            sections[i] = null;
            meshes[i] = null;
        }
        for (int j = m; j < infoCount; j++) infos[j] = null;
        sectionCount = n;
        infoCount = m;
        drawCount = BrowserChunkDrawCache.drawsThisFrame();
        dispatcher = currentDispatcher;
        ordered = respectTranslucentOrder;
        fade = Util.toMillis(fadeSeconds);
        generation = BrowserSectionSliceCache.generation();
        largest = largestIndexCount;
        valid = true;
        if (BrowserChunkDrawCache.measure()) publish(false, n, m, m, drawCount, totalGroups(), drawCount);
    }

    private static int miss(int compared) {
        // compared: sections checked before the first difference (diagnostics only).
        valid = false;
        return -1;
    }

    private static void forget(int n, int m) {
        valid = false;
        java.util.Arrays.fill(sections, 0, n, null);
        java.util.Arrays.fill(meshes, 0, n, null);
        java.util.Arrays.fill(infos, 0, m, null);
        sectionCount = 0;
        infoCount = 0;
    }

    private static int totalGroups() {
        int total = 0;
        for (int count : groupCounts) total += count;
        return total;
    }

    @JSBody(params = {"replayed", "sections", "infos", "newInfos", "newDraws", "groups", "draws"}, script = """
            const s = globalThis.__gaiusCpuesdg ??= {
              frames: 0, replayed: 0, full: 0, sections: 0, infos: 0, newInfos: 0, newDraws: 0,
              groups: 0, draws: 0, recent: new Array(2048)
            };
            s.recent[s.frames % s.recent.length] = [replayed ? 1 : 0, sections, infos, newInfos, newDraws, groups, draws];
            s.frames++;
            if (replayed) s.replayed++; else s.full++;
            s.sections += sections;
            s.infos += infos;
            s.newInfos += newInfos;
            s.newDraws += newDraws;
            s.groups += groups;
            s.draws += draws;
            """)
    private static native void publish(boolean replayed, int sections, int infos, int newInfos, int newDraws,
                                       int groups, int draws);
}
