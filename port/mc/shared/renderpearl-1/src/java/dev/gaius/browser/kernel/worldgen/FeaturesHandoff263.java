package dev.gaius.browser.kernel.worldgen;

import dev.gaius.browser.kernel.FeatureFrontier;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Set;
import java.util.TreeSet;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.biome.FeatureSorter;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.status.ChunkStatus;

/**
 * Java side of the FEATURES suffix handoff (WP10 prototype; the "WP9-lite" of the design). Replaces
 * {@code ChunkGenerator.applyBiomeDecoration} for one chunk: runs decoration steps 0..5 in Java on the real region
 * (the prefix), snapshots the 3x3, lets a {@link FeaturesKernel263} compute steps 6..10, and installs the returned diff
 * into the real chunks; any job the kernel cannot or must not take runs the Java suffix in place.
 *
 * <p>Job protocol (the design's node life cycle, here synchronous): {@code REGISTERED -> READY (every earlier overlapping
 * job installed) -> prefix -> snapshot -> kernel -> install -> DONE}, on {@link FeatureFrontier}. The decline rules
 * (world, chunk, job) are the design's section 4.2.
 */
public final class FeaturesHandoff263 {
    /** Per job record (nanoseconds and sizes). */
    public static final class Job {
        public int cx;
        public int cz;
        public String decline;
        public boolean handed;
        public long prefixNs;
        public long eligibilityNs;
        public long snapshotNs;
        public long kernelNs;
        public long installNs;
        public long javaSuffixNs;
        public long kernelDecodeNs;
        public long kernelComputeNs;
        public long kernelEncodeNs;
        public int snapshotBytes;
        public int diffBytes;
        public int changedSections;
        public int wholeSections;
        public int voxels;
        public int ticks;
        public int poi;
        public int beOps;
        public int heightmaps;
        public long rngDraws;
        public int features;
        public int primed;
        public int lightReads;
        public int lightNonZero;
    }

    private final FeaturesKernel263 kernel;
    private final List<FeatureSorter.StepFeatureData> featuresPerStep;
    public final FeatureFrontier frontier = new FeatureFrontier();
    public final List<Job> jobs = new ArrayList<>();
    public int kernelErrors;
    public int installFailures;
    public int tickRejected;
    public int frontierNotReady;
    public String worldDecline;
    public String usedTypes = "";
    public int leaks;
    /** Jobs whose diff changes when the existing ticks are left out of the snapshot (the position de-duplication matters). */
    public int tickDedupeMatters;
    private static final boolean TICKSTAT = System.getProperty("gaius.features.tickstat") != null;
    private static final boolean LEAKCHECK = System.getProperty("gaius.features.leakcheck") != null;
    private boolean worldChecked;
    private WorldgenFeatureExport263.BakeResult featureBake;
    private final Set<String> forcedUnsupported;
    private final Set<String> execSupported;
    /** Comma separated type names reported by the FEATURES execution kernel. */
    private static final String SUPPORTED = System.getProperty("gaius.features.supported");
    /** Comma separated type names forced to decline by oracle tests. */
    private static final String UNSUPPORTED = System.getProperty("gaius.features.unsupported");

    public FeaturesHandoff263(FeaturesKernel263 kernel, List<FeatureSorter.StepFeatureData> featuresPerStep) {
        this.kernel = kernel;
        this.featuresPerStep = featuresPerStep;
        this.execSupported = parseNames(SUPPORTED);
        this.forcedUnsupported = parseNames(UNSUPPORTED);
    }

    private static Set<String> parseNames(String text) {
        Set<String> names = new TreeSet<>();
        if (text != null && !text.isBlank()) {
            for (String entry : text.split(",")) {
                String name = entry.trim();
                if (!name.isEmpty()) names.add(name);
            }
        }
        return names;
    }

    private void checkWorld(ChunkGenerator generator, ServerLevel level) {
        worldChecked = true;
        String preflight = FeaturesCoverage263.preflightReason(generator, level);
        if (preflight != null) {
            worldDecline = preflight;
            usedTypes = "0 []";
            return;
        }
        WorldgenFeatureExport263.BakeResult baked = null;
        try {
            baked = WorldgenFeatureExport263.bake(generator, level.registryAccess(), featuresPerStep,
                    FeaturesHotSpot263.featureSemanticsCode());
            featureBake = baked;
            usedTypes = baked.closureTypes.size() + " " + baked.closureTypes;
        } catch (RuntimeException error) {
            System.out.println("FEATURES_COVERAGE bake failed: " + error);
            usedTypes = "unavailable";
            worldDecline = "UNKNOWN_TYPE:unclassified:feature-export";
            return;
        }
        if (worldDecline == null) {
            worldDecline = FeaturesCoverage263.assess(generator, level, baked, execSupported, forcedUnsupported).reason();
        }
    }

    FeaturesKernel263 kernel() {
        return kernel;
    }

    WorldgenFeatureExport263.BakeResult featureBake() {
        return featureBake;
    }

    /** Replacement of {@code applyBiomeDecoration}. */
    public void apply(ChunkGenerator generator, WorldGenLevel region, ChunkAccess chunk, StructureManager sm) {
        ServerLevel level = region.getLevel();
        if (!worldChecked) {
            checkWorld(generator, level);
        }
        Job job = new Job();
        job.cx = chunk.getPos().x();
        job.cz = chunk.getPos().z();
        jobs.add(job);
        int node = frontier.register(job.cx, job.cz);
        int ready = frontier.pollReady();
        if (ready != node) {
            // vanilla runs the FEATURES tasks one after the other: everything registered earlier must be installed
            frontierNotReady++;
        }
        try {
            long t0 = System.nanoTime();
            FeaturesDecorate263.run(generator, region, chunk, sm, featuresPerStep, 0, FeaturesDecorate263.SUFFIX_FROM,
                    FeaturesDecorate263.newRandom(null), null, null, null);
            long t1 = System.nanoTime();
            job.prefixNs = t1 - t0;
            String decline = worldDecline != null ? worldDecline : eligibility(region, level, chunk, sm, job);
            long t2 = System.nanoTime();
            job.eligibilityNs = t2 - t1;
            if (decline != null) {
                job.decline = decline;
                javaSuffix(generator, region, chunk, sm, job);
                return;
            }
            ChunkAccess[] chunks = window(region, chunk);
            int flags = sm.shouldGenerateStructures() ? FeaturesCodec263.FLAG_GENERATE_STRUCTURES : 0;
            long subTick = FeaturesFakeKernel263.getSubTick((net.minecraft.server.level.WorldGenRegion) region);
            if (FeaturesCodec263.mutate("subtick")) {
                subTick = 12345;
            }
            long s0 = System.nanoTime();
            byte[] snapshot = FeaturesCodec263.encodeSnapshot(level, chunks, subTick, flags);
            FeaturesHotSpot263.dumpSnapshot(snapshot);
            long s1 = System.nanoTime();
            job.snapshotNs = s1 - s0;
            job.snapshotBytes = snapshot.length;
            byte[] diff;
            try {
                if (TICKSTAT) {
                    byte[] without = kernel.run(FeaturesCodec263.encodeSnapshot(level, chunks, subTick, flags, true));
                    byte[] with = kernel.run(snapshot);
                    if (!java.util.Arrays.equals(without, with)) {
                        tickDedupeMatters++;
                    }
                }
                diff = kernel.run(snapshot);
                if (LEAKCHECK) {
                    // the kernel must not have touched the real 3x3: the snapshot of the window is byte identical after the run
                    if (!java.util.Arrays.equals(snapshot, FeaturesCodec263.encodeSnapshot(level, chunks, subTick, flags))) {
                        leaks++;
                    }
                }
                // Structural validation precedes semantic preparation; only preparation rejection is recoverable.
                FeaturesCodec263.validateDiff(diff, chunk.getPos().x(), chunk.getPos().z());
            } catch (Throwable error) {
                kernelErrors++;
                job.decline = "kernel: " + error.getClass().getSimpleName();
                javaSuffix(generator, region, chunk, sm, job);
                return;
            }
            long s2 = System.nanoTime();
            job.kernelNs = s2 - s1;
            job.diffBytes = diff.length;
            FeaturesCodec263.InstallStats stats = new FeaturesCodec263.InstallStats();
            try {
                FeaturesCodec263.installDiff(level, chunks, diff, stats);
            } catch (FeaturesCodec263.DiffRejectedException error) {
                installFailures++;
                job.decline = "install-prepare: " + error.getCause().getClass().getSimpleName();
                javaSuffix(generator, region, chunk, sm, job);
                return;
            } catch (RuntimeException error) {
                installFailures++;
                throw new IllegalStateException("handoff commit failed; destination may be partially installed", error);
            }
            long s3 = System.nanoTime();
            job.installNs = s3 - s2;
            tickRejected += stats.tickRejected;
            job.handed = true;
            job.voxels = stats.voxels;
            job.rngDraws = stats.rngDraws;
            job.poi = stats.poi;
            job.beOps = stats.beOps;
            if (kernel instanceof FeaturesFakeKernel263 fake) {
                job.kernelDecodeNs = fake.decodeNs;
                job.kernelComputeNs = fake.computeNs;
                job.kernelEncodeNs = fake.encodeNs;
                job.changedSections = fake.diffStats.changedSections;
                job.wholeSections = fake.diffStats.wholeSections;
                job.ticks = fake.diffStats.blockTicks + fake.diffStats.fluidTicks;
                job.heightmaps = fake.diffStats.heightmaps;
                job.primed = fake.diffStats.primed;
                job.lightReads = fake.diffStats.lightReads;
                job.lightNonZero = fake.diffStats.lightNonZero;
                job.features = fake.runStats.features;
            }
        } finally {
            frontier.installed(node);
        }
    }

    private void javaSuffix(ChunkGenerator generator, WorldGenLevel region, ChunkAccess chunk, StructureManager sm, Job job) {
        long t = System.nanoTime();
        FeaturesDecorate263.run(generator, region, chunk, sm, featuresPerStep, FeaturesDecorate263.SUFFIX_FROM, 1 << 20,
                FeaturesDecorate263.newRandom(null), null, null, null);
        job.javaSuffixNs = System.nanoTime() - t;
    }

    private static ChunkAccess[] window(WorldGenLevel region, ChunkAccess center) {
        ChunkAccess[] chunks = new ChunkAccess[9];
        int cx = center.getPos().x();
        int cz = center.getPos().z();
        for (int dz = -1; dz <= 1; dz++) {
            for (int dx = -1; dx <= 1; dx++) {
                chunks[(dz + 1) * 3 + dx + 1] = region.getChunk(cx + dx, cz + dz);
            }
        }
        return chunks;
    }

    /** Chunk level decline rules (design 4.2); null = the kernel may take the job. */
    private String eligibility(WorldGenLevel region, ServerLevel level, ChunkAccess center, StructureManager sm, Job job) {
        ChunkAccess[] chunks = window(region, center);
        for (ChunkAccess c : chunks) {
            if (c.getClass() != ProtoChunk.class) {
                return "chunk type " + c.getClass().getSimpleName();
            }
            if (c.getPersistedStatus().isOrAfter(ChunkStatus.INITIALIZE_LIGHT)) {
                return "neighbour status " + c.getPersistedStatus().getName();
            }
            if (c.getBlendingData() != null) {
                return "blender";
            }
            if (c.getSections().length != level.getSectionsCount()) {
                return "section count";
            }
        }
        return FeaturesDecorate263.unsupportedStructure(region, sm, center, FeaturesDecorate263.SUFFIX_FROM);
    }

    // ------------------------------------------------------------------ reporting

    private static long pct(long[] sorted, double p) {
        if (sorted.length == 0) {
            return 0;
        }
        int i = (int) Math.min(sorted.length - 1, Math.max(0, Math.round(p * (sorted.length - 1))));
        return sorted[i];
    }

    /** Distribution line: n, p50, p95, mean over the handed jobs after skipping {@code warmup} of them. */
    public static String dist(String label, long[] values) {
        long[] v = values.clone();
        Arrays.sort(v);
        double sum = 0;
        for (long x : v) {
            sum += x;
        }
        return String.format("%-22s n=%d p50=%.3f p95=%.3f mean=%.3f ms", label, v.length, pct(v, 0.5) / 1e6, pct(v, 0.95) / 1e6,
                v.length == 0 ? 0.0 : sum / v.length / 1e6);
    }

    /** Text report: counters and the per-chunk timing distributions over handed jobs (first {@code warmup} excluded). */
    public String report(int warmup) {
        StringBuilder out = new StringBuilder();
        int handed = 0;
        int declined = 0;
        java.util.Map<String, Integer> reasons = new java.util.TreeMap<>();
        for (Job j : jobs) {
            if (j.handed) {
                handed++;
            } else {
                declined++;
                reasons.merge(j.decline == null ? "?" : j.decline, 1, Integer::sum);
            }
        }
        out.append("HANDOFF kernel=").append(kernel.name()).append(" jobs=").append(jobs.size()).append(" handed=").append(handed)
                .append(" declined=").append(declined).append(reasons).append(" kernelErrors=").append(kernelErrors)
                .append(" installFailures=").append(installFailures).append(" tickRejected=").append(tickRejected)
                .append(" frontierNotReady=").append(frontierNotReady).append(" worldDecline=").append(worldDecline).append('\n');
        List<Job> hs = new ArrayList<>();
        int seen = 0;
        for (Job j : jobs) {
            if (j.handed && seen++ >= warmup) {
                hs.add(j);
            }
        }
        long primed = 0;
        long lightReads = 0;
        long lightNonZero = 0;
        long poi = 0;
        long beOps = 0;
        long ticks = 0;
        long voxels = 0;
        for (Job j : jobs) {
            primed += j.primed;
            lightReads += j.lightReads;
            lightNonZero += j.lightNonZero;
            poi += j.poi;
            beOps += j.beOps;
            ticks += j.ticks;
            voxels += j.voxels;
        }
        out.append("HAZARDS totals over jobs: heightmapsPrimedBySuffix=").append(primed).append(" poiLog=").append(poi).append(" beOps=").append(beOps)
                .append(" newTicks=").append(ticks).append(" voxelsInstalled=").append(voxels).append(" lightReads=").append(lightReads)
                .append(" lightNonZero=").append(lightNonZero).append(" tickDedupeMatters=").append(tickDedupeMatters).append(" realWorldLeaks=").append(leaks).append(LEAKCHECK ? " (leakcheck on)" : " (leakcheck off)").append('\n');
        out.append("HEIGHTMAP masks in snapshots (bit = Heightmap.Types ordinal: WORLD_SURFACE_WG, WORLD_SURFACE, OCEAN_FLOOR_WG, OCEAN_FLOOR, MOTION_BLOCKING, MOTION_BLOCKING_NO_LEAVES): ")
                .append(FeaturesCodec263.MASKS).append('\n');
        out.append("TYPES steps6-10 ").append(usedTypes).append('\n');
        out.append("WARMUP skipped=").append(Math.min(warmup, handed)).append(" measured=").append(hs.size()).append('\n');
        String[] names = {"prefix(0-5) java", "snapshot encode", "kernel total", "  kernel decode", "  kernel compute 6-10", "  kernel diff encode",
                "diff install", "JAVA-SIDE (enc+install)"};
        long[][] cols = new long[names.length][hs.size()];
        for (int i = 0; i < hs.size(); i++) {
            Job j = hs.get(i);
            cols[0][i] = j.prefixNs;
            cols[1][i] = j.snapshotNs;
            cols[2][i] = j.kernelNs;
            cols[3][i] = j.kernelDecodeNs;
            cols[4][i] = j.kernelComputeNs;
            cols[5][i] = j.kernelEncodeNs;
            cols[6][i] = j.installNs;
            cols[7][i] = j.snapshotNs + j.installNs;
        }
        for (int i = 0; i < names.length; i++) {
            out.append(dist(names[i], cols[i])).append('\n');
        }
        long[] sizes = new long[hs.size()];
        long[] dsz = new long[hs.size()];
        long[] vox = new long[hs.size()];
        for (int i = 0; i < hs.size(); i++) {
            sizes[i] = hs.get(i).snapshotBytes;
            dsz[i] = hs.get(i).diffBytes;
            vox[i] = hs.get(i).voxels;
        }
        Arrays.sort(sizes);
        Arrays.sort(dsz);
        Arrays.sort(vox);
        out.append(String.format("snapshot bytes p50=%d p95=%d  diff bytes p50=%d p95=%d  voxels/diff p50=%d p95=%d%n", pct(sizes, 0.5), pct(sizes, 0.95),
                pct(dsz, 0.5), pct(dsz, 0.95), pct(vox, 0.5), pct(vox, 0.95)));
        double ratioSum = 0;
        double ratioN = 0;
        for (Job j : hs) {
            if (j.kernelComputeNs > 0) {
                ratioSum += (double) (j.snapshotNs + j.installNs) / j.kernelComputeNs;
                ratioN++;
            }
        }
        out.append(String.format("snapshot encode split over all jobs (mean ms/job): sections=%.3f block entities=%.3f ticks=%.3f%n",
                FeaturesCodec263.ENCODE_SPLIT[0] / 1e6 / Math.max(1, jobs.size()), FeaturesCodec263.ENCODE_SPLIT[2] / 1e6 / Math.max(1, jobs.size()),
                FeaturesCodec263.ENCODE_SPLIT[3] / 1e6 / Math.max(1, jobs.size())));
        out.append("direct container encodes=").append(FeaturesCodec263.fastContainers).append(" pack fallbacks=").append(FeaturesCodec263.fastFallbacks).append('\n');
        out.append(String.format("java-side overhead / vanilla suffix compute (mean of per-chunk ratios) = %.3f%n", ratioN == 0 ? 0 : ratioSum / ratioN));
        return out.toString();
    }
}
