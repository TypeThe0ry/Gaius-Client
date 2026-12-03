package dev.gaius.browser.kernel.worldgen;

import java.lang.reflect.Field;
import java.util.List;
import java.util.concurrent.atomic.AtomicLong;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.biome.FeatureSorter;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.WorldgenRandom;

/**
 * The fake kernel of the WP10 prototype: a {@link FeaturesKernel263} whose compute is the REAL vanilla feature code,
 * run on a world reconstructed only from the snapshot bytes (second object graph: nine fresh proto chunks, a fresh
 * {@code WorldGenRegion} over them). Everything a Rust kernel has to do around its own compute is therefore real: snapshot
 * decode, suffix steps 6..10, diff encode. The kernel never touches the real chunks (the region cache holds the
 * scratch chunks only; a read or write outside the 3x3 throws). Fault injection and mutations (diagnostic builds) let the
 * tests prove that the oracle would see a wrong kernel.
 */
public final class FeaturesFakeKernel263 implements FeaturesKernel263 {
    private final ServerLevel level;
    private final ChunkGenerator generator;
    private final List<FeatureSorter.StepFeatureData> featuresPerStep;
    /** Trace of the last run (null unless tracing is on). */
    public FeaturesTrace263 trace;
    public boolean traceFull;
    /** Timings of the last run (nanoseconds). */
    public long decodeNs;
    public long computeNs;
    public long encodeNs;
    public final FeaturesCodec263.DiffStats diffStats = new FeaturesCodec263.DiffStats();
    public FeaturesDecorate263.Stats runStats = new FeaturesDecorate263.Stats();
    public int spuriousSections;
    private static Field subTickField;
    private final String fault = System.getProperty("gaius.features.fault");
    private int runs;

    public FeaturesFakeKernel263(ServerLevel level, ChunkGenerator generator,
            List<FeatureSorter.StepFeatureData> featuresPerStep) {
        this.level = level;
        this.generator = generator;
        this.featuresPerStep = featuresPerStep;
    }

    @Override
    public String name() {
        return "fake-vanilla";
    }

    @Override
    public byte[] run(byte[] snapshot) throws Exception {
        runs++;
        if (fault != null) {
            if (fault.equals("throw") && runs % 7 == 0) {
                throw new IllegalStateException("injected kernel failure");
            }
            if (fault.equals("timeout") && runs % 7 == 0) {
                throw new java.util.concurrent.TimeoutException("injected kernel timeout");
            }
            if (fault.equals("garbage") && runs % 7 == 0) {
                return new byte[] {1, 2, 3, 4, 5};
            }
            if (fault.equals("truncate") && runs % 7 == 0) {
                byte[] full = runClean(snapshot);
                return java.util.Arrays.copyOf(full, full.length / 2);
            }
        }
        return runClean(snapshot);
    }

    private byte[] runClean(byte[] snapshot) {
        FeaturesHotSpot263.HASH_MUTANT = FeaturesCodec263.mutate("hash-order");
        try {
            return runCleanInner(snapshot);
        } finally {
            FeaturesHotSpot263.HASH_MUTANT = false;
        }
    }

    private byte[] runCleanInner(byte[] snapshot) {
        long t0 = System.nanoTime();
        if (trace != null) {
            trace = new FeaturesTrace263(traceFull);
        }
        FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, snapshot, trace);
        if (!FeaturesCodec263.mutate("subtick")) {
            setSubTick(scratch.region, scratch.subTickCount);
        }
        long t1 = System.nanoTime();
        StructureManager sm = level.structureManager().forWorldGenRegion(scratch.region);
        WorldgenRandom random = FeaturesDecorate263.newRandom(trace);
        if (trace != null) {
            trace.chunk(scratch.cx, scratch.cz);
        }
        FeaturesDecorate263.Stats stats = new FeaturesDecorate263.Stats();
        FeaturesDecorate263.run(generator, scratch.region, scratch.chunks[4], sm, featuresPerStep,
                FeaturesDecorate263.SUFFIX_FROM, 1 << 20, random, trace, FeaturesCodec263.MUTATE, stats);
        long t2 = System.nanoTime();
        FeaturesCodec263.DiffStats ds = new FeaturesCodec263.DiffStats();
        byte[] diff = FeaturesCodec263.encodeDiff(scratch, random.getCount(), ds);
        long t3 = System.nanoTime();
        decodeNs = t1 - t0;
        computeNs = t2 - t1;
        encodeNs = t3 - t2;
        runStats = stats;
        if (stats.appliedStructures != 0) {
            throw new IllegalStateException("suffix placed structure pieces: the chunk must have been declined");
        }
        spuriousSections = scratch.spuriousSections;
        diffStatsCopy(ds);
        return diff;
    }

    private void diffStatsCopy(FeaturesCodec263.DiffStats ds) {
        diffStats.changedSections = ds.changedSections;
        diffStats.wholeSections = ds.wholeSections;
        diffStats.voxels = ds.voxels;
        diffStats.poi = ds.poi;
        diffStats.beOps = ds.beOps;
        diffStats.postMarks = ds.postMarks;
        diffStats.blockTicks = ds.blockTicks;
        diffStats.fluidTicks = ds.fluidTicks;
        diffStats.heightmaps = ds.heightmaps;
        diffStats.primed = ds.primed;
        diffStats.lightReads = ds.lightReads;
        diffStats.lightNonZero = ds.lightNonZero;
    }

    static void setSubTick(WorldGenRegion region, long value) {
        try {
            if (subTickField == null) {
                subTickField = WorldGenRegion.class.getDeclaredField("subTickCount");
                subTickField.setAccessible(true);
            }
            ((AtomicLong) subTickField.get(region)).set(value);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    static long getSubTick(WorldGenRegion region) {
        try {
            if (subTickField == null) {
                subTickField = WorldGenRegion.class.getDeclaredField("subTickCount");
                subTickField.setAccessible(true);
            }
            return ((AtomicLong) subTickField.get(region)).get();
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }
}
