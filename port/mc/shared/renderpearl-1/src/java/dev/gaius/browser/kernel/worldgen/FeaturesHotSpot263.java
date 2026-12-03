package dev.gaius.browser.kernel.worldgen;

import java.io.IOException;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.function.Supplier;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.biome.FeatureSorter;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;

/**
 * HotSpot entry of the WP10 diagnostic mode (JVM only; the Wasm hook is a patch, WP9). The JVM agent
 * ({@code port/scripts/features-handoff/agent}) calls {@link #intercept} at the start of
 * {@code ChunkGenerator.applyBiomeDecoration}. Properties: {@code gaius.features.handoff} = {@code off} (default: vanilla
 * body), {@code ref} (the transcribed ranged decorate over all steps in the real region: checks the transcription), {@code synth} (WP4: synthetic ore cases on saved frames, {@link FeaturesSynth263}),
 * {@code split} (prefix then Java suffix in the real region), {@code fake} (prefix, snapshot, fake kernel, install);
 * {@code gaius.features.kernel} ({@code fake}, {@code exec:<command>} or {@code both:<command>}: vanilla kernel answers, the command is compared per job), {@code gaius.features.poilog},
 * {@code gaius.features.report} / {@code .jobs} / {@code .trace} (+ {@code .trace.full=x,z;x,z}) output files;
 * {@code gaius.features.mutate}, {@code .fault}, {@code .unsupported}, {@code .supported}, and
 * {@code .export}: oracle coverage controls and GFIR export (HotSpot only).
 */
public final class FeaturesHotSpot263 {
    private FeaturesHotSpot263() {
    }

    /** Test hook of the agent: while true {@code Vec3i.hashCode} is another linear combination (the "hash-order" mutation). */
    public static boolean HASH_MUTANT;
    static final String MODE = System.getProperty("gaius.features.handoff", "off");
    private static FeaturesHandoff263 handoff;
    private static FeaturesFakeKernel263 fake;
    private static List<FeatureSorter.StepFeatureData> featuresPerStep;
    private static ChunkGenerator generator;
    private static final StringBuilder TRACE = new StringBuilder();
    private static final Set<String> FULL = new HashSet<>();
    private static boolean hooked;
    private static final ThreadLocal<FeaturesTrace263> PLACEMENT_ACTIVE = new ThreadLocal<>();
    private static final StringBuilder PLACEMENT_TRACE = new StringBuilder();
    private static long placementChunks;
    private static Path snapshotDir;
    private static int snapshotEvery = 1;
    private static boolean featureExportWritten;
    private static final String FEATURE_EXPORT = System.getProperty("gaius.features.export");
    private static final String FEATURE_SEMANTICS_CODE = System.getProperty("gaius.features.semanticsCode", "1");

    /** Kernel wrapper that collects the per-feature trace of every job. */
    private static final class TraceKernel implements FeaturesKernel263 {
        private final FeaturesFakeKernel263 inner;

        TraceKernel(FeaturesFakeKernel263 inner) {
            this.inner = inner;
        }

        @Override
        public byte[] run(byte[] snapshot) throws Exception {
            int cx = (snapshot[5] & 0xff) | (snapshot[6] & 0xff) << 8 | (snapshot[7] & 0xff) << 16 | (snapshot[8] & 0xff) << 24;
            int cz = (snapshot[9] & 0xff) | (snapshot[10] & 0xff) << 8 | (snapshot[11] & 0xff) << 16 | (snapshot[12] & 0xff) << 24;
            inner.traceFull = FULL.contains(cx + "," + cz);
            inner.trace = new FeaturesTrace263(inner.traceFull);
            byte[] diff = inner.run(snapshot);
            TRACE.append(inner.trace.text());
            return diff;
        }

        @Override
        public String name() {
            return inner.name() + "+trace";
        }
    }

    @SuppressWarnings("unchecked")
    private static synchronized void init(ChunkGenerator gen, ServerLevel level) {
        if (hooked && generator == gen) {
            return;
        }
        try {
            Field f = ChunkGenerator.class.getDeclaredField("featuresPerStep");
            f.setAccessible(true);
            featuresPerStep = ((Supplier<List<FeatureSorter.StepFeatureData>>) f.get(gen)).get();
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
        generator = gen;
        FeaturesDecorate263.setSkip(loadSkip());
        String full = System.getProperty("gaius.features.trace.full");
        if (full != null) {
            for (String s : full.split(";")) {
                FULL.add(s.trim());
            }
        }
        String dumpsnap = System.getProperty("gaius.features.dumpsnap");
        if (dumpsnap != null && !dumpsnap.isEmpty()) {
            String[] parts = dumpsnap.split(",", 2);
            snapshotDir = Path.of(parts[0]);
            if (parts.length == 2) {
                snapshotEvery = Math.max(1, Integer.parseInt(parts[1]));
            }
            try {
                Files.createDirectories(snapshotDir);
            } catch (IOException e) {
                throw new IllegalStateException("cannot create snapshot directory " + snapshotDir, e);
            }
        }
        if (MODE.equals("fake")) {
            String choice = System.getProperty("gaius.features.kernel", "fake");
            FeaturesKernel263 kernel;
            if (choice.startsWith("both:")) {
                // oracle: the vanilla-code kernel is the answer, the external kernel is compared job by job (isolation)
                fake = new FeaturesFakeKernel263(level, gen, featuresPerStep);
                FeaturesKernel263 reference = System.getProperty("gaius.features.trace") != null ? new TraceKernel(fake) : fake;
                kernel = new FeaturesCompareKernel263(reference,
                        new FeaturesExecKernel263(choice.substring(5), Long.getLong("gaius.features.timeoutMs", 10_000L)));
            } else if (choice.startsWith("exec:")) {
                // an external process speaks the frames (the future native Rust kernel); see FeaturesExecKernel263
                kernel = new FeaturesExecKernel263(choice.substring(5), Long.getLong("gaius.features.timeoutMs", 10_000L));
            } else {
                fake = new FeaturesFakeKernel263(level, gen, featuresPerStep);
                kernel = System.getProperty("gaius.features.trace") != null ? new TraceKernel(fake) : fake;
            }
            handoff = new FeaturesHandoff263(kernel, featuresPerStep);
        }
        if (!hooked) {
            hooked = true;
            Runtime.getRuntime().addShutdownHook(new Thread(FeaturesHotSpot263::finish));
        }
    }

    /**
     * The oracle's skip list: {@code -Dgaius.features.skip=a,b,c} and/or {@code -Dgaius.features.skipFile=<file>} (one placed
     * feature name per line, {@code #} comments). See {@link FeaturesDecorate263#setSkip}.
     */
    private static Set<String> loadSkip() {
        Set<String> names = new HashSet<>();
        String inline = System.getProperty("gaius.features.skip");
        if (inline != null) {
            for (String name : inline.split(",")) {
                if (!name.isBlank()) {
                    names.add(name.trim());
                }
            }
        }
        String file = System.getProperty("gaius.features.skipFile");
        if (file != null && !file.isBlank()) {
            try {
                for (String line : Files.readAllLines(Path.of(file.trim()), StandardCharsets.UTF_8)) {
                    String name = line.trim();
                    if (!name.isEmpty() && !name.startsWith("#")) {
                        names.add(name);
                    }
                }
            } catch (IOException e) {
                throw new IllegalStateException("cannot read gaius.features.skipFile " + file, e);
            }
        }
        return names;
    }

    /** Called by the agent at the start of {@code applyBiomeDecoration}; true = handled, the vanilla body is skipped. */
    public static boolean intercept(ChunkGenerator gen, WorldGenLevel region, ChunkAccess chunk, StructureManager sm) {
        if (MODE.equals("off")) {
            return false;
        }
        ServerLevel level = region.getLevel();
        init(gen, level);
        if (MODE.equals("synth")) {
            if ("trees".equals(System.getProperty("gaius.features.synth.kind"))) {
                FeaturesSynthTrees263.runOnce(level, gen);
            } else if (System.getProperty("gaius.features.synthb.cases") != null) {
                FeaturesSynthB263.runOnce(level, gen);
            } else {
                FeaturesSynth263.runOnce(level, gen);
            }
            return false;
        }
        if (MODE.equals("synth-sculk")) {
            FeaturesSynthSculk263.runOnce(level, gen);
            return false;
        }
        if (MODE.equals("probe")) {
            if (System.getProperty("gaius.features.placementProbe") == null) {
                throw new IllegalStateException("probe mode requires -Dgaius.features.placementProbe=true");
            }
            try {
                Class.forName("net.minecraft.world.level.levelgen.placement.FeaturePlacer");
            } catch (ClassNotFoundException e) {
                throw new IllegalStateException(e);
            }
            if (!"2".equals(System.getProperty("gaius.features.placementProbe.callsites"))) {
                throw new IllegalStateException("FeaturePlacer placement probe was not transformed");
            }
            boolean full = FULL.contains(chunk.getPos().x() + "," + chunk.getPos().z());
            byte[] snapshot = snapshot(level, region, chunk, sm);
            dumpSnapshot(snapshot);
            FeaturesTrace263 trace = new FeaturesTrace263(full, true);
            FeaturesCodec263.Scratch scratch = FeaturesCodec263.decodeSnapshot(level, snapshot, trace);
            trace.chunk(scratch.cx, scratch.cz);
            if (BIOME_DUMP_FILE != null) {
                dumpBiomes(level, scratch);
            }
            // Structures are outside the placement contract and would write into the frozen world.
            StructureManager noStructures = new StructureManager(scratch.region,
                    new net.minecraft.world.level.levelgen.WorldOptions(level.getSeed(), false, false), null);
            PLACEMENT_ACTIVE.set(trace);
            try {
                FeaturesDecorate263.run(gen, scratch.region, scratch.chunks[4], noStructures, featuresPerStep, 1, 1 << 20,
                        FeaturesDecorate263.newRandom(trace), trace, null, null);
                PLACEMENT_TRACE.append(trace.text());
                placementChunks++;
            } finally {
                PLACEMENT_ACTIVE.remove();
            }
            // The transformed method returns here only after the untouched vanilla body is allowed to run.
            return false;
        }
        if (MODE.equals("ref") || MODE.equals("split") || MODE.equals("probe")) {
            writeFeatureExportIfRequested(gen, level);
        }
        switch (MODE) {
            case "ref":
                FeaturesDecorate263.run(gen, region, chunk, sm, featuresPerStep, 0, 1 << 20, FeaturesDecorate263.newRandom(null), null, null, null);
                return true;
            case "split":
                FeaturesDecorate263.run(gen, region, chunk, sm, featuresPerStep, 0, FeaturesDecorate263.SUFFIX_FROM,
                        FeaturesDecorate263.newRandom(null), null, null, null);
                FeaturesDecorate263.run(gen, region, chunk, sm, featuresPerStep, FeaturesDecorate263.SUFFIX_FROM, 1 << 20,
                        FeaturesDecorate263.newRandom(null), null, null, null);
                return true;
            case "fake":
                try {
                    handoff.apply(gen, region, chunk, sm);
                } finally {
                    writeFeatureExportIfRequested(gen, level);
                }
                return true;
            default:
                throw new IllegalStateException("gaius.features.handoff=" + MODE);
        }
    }

    private static final String BIOME_DUMP_FILE;
    private static final int BIOME_DUMP_SAMPLES;
    private static final StringBuilder BIOME_LINES = new StringBuilder();
    private static final StringBuilder BIOME_NAMES = new StringBuilder();
    private static final Set<Integer> BIOME_NAME_IDS = new HashSet<>();

    static {
        // -Dgaius.features.dumpbiomes=<file>,<N>: per probed chunk, N zoomed-biome lookups of the real region
        String spec = System.getProperty("gaius.features.dumpbiomes");
        if (spec == null || spec.isEmpty()) {
            BIOME_DUMP_FILE = null;
            BIOME_DUMP_SAMPLES = 0;
        } else {
            String[] parts = spec.split(",", 2);
            BIOME_DUMP_FILE = parts[0];
            BIOME_DUMP_SAMPLES = parts.length == 2 ? Integer.parseInt(parts[1]) : 112;
        }
    }

    /**
     * Records {@code getBiome(pos)} (BiomeManager zoom over the stored quarts) of the scratch region at pseudo-random
     * positions whose zoom neighbourhood lies inside the 3x3 chunks (x, z in -14..29 around the chunk origin; y from 24
     * below the build floor to 24 above the ceiling, so the vertical clamp is exercised), as global biome ids.
     */
    static void dumpBiomes(ServerLevel level, FeaturesCodec263.Scratch scratch) {
        net.minecraft.core.Registry<net.minecraft.world.level.biome.Biome> biomes = level.registryAccess().lookupOrThrow(net.minecraft.core.registries.Registries.BIOME);
        long s = (scratch.cx * 0x9e3779b97f4a7c15L) ^ (scratch.cz * 0xc2b2ae3d27d4eb4fL) ^ 0x1234567L;
        int minY = level.getMinY();
        int height = level.getHeight();
        BIOME_LINES.append("BCHUNK ").append(scratch.cx).append(' ').append(scratch.cz).append('\n');
        for (int i = 0; i < BIOME_DUMP_SAMPLES; i++) {
            s ^= s << 13;
            s ^= s >>> 7;
            s ^= s << 17;
            int x = scratch.cx * 16 - 14 + (int) Long.remainderUnsigned(s, 44);
            s ^= s << 13;
            s ^= s >>> 7;
            s ^= s << 17;
            int z = scratch.cz * 16 - 14 + (int) Long.remainderUnsigned(s, 44);
            s ^= s << 13;
            s ^= s >>> 7;
            s ^= s << 17;
            int y = minY - 24 + (int) Long.remainderUnsigned(s, height + 48);
            var biome = scratch.region.getBiome(new net.minecraft.core.BlockPos(x, y, z)).value();
            int id = biomes.getId(biome);
            if (BIOME_NAME_IDS.add(id)) {
                var key = biomes.getKey(biome);
                if (key == null) {
                    throw new IllegalStateException("sampled biome has no registry key");
                }
                BIOME_NAMES.append(id).append(' ').append(key).append('\n');
            }
            BIOME_LINES.append("B ").append(x).append(' ').append(y).append(' ').append(z).append(' ').append(id).append('\n');
        }
    }

    /** Called by the FeaturePlacer transformer at both vanilla Feature.place call sites. */
    public static boolean probePlace(net.minecraft.world.level.levelgen.feature.Feature feature,
            WorldGenLevel level, ChunkGenerator generator, net.minecraft.util.RandomSource random,
            net.minecraft.core.BlockPos pos) {
        FeaturesTrace263 t = PLACEMENT_ACTIVE.get();
        if (t != null) {
            t.application(pos.getX(), pos.getY(), pos.getZ());
            return false;
        }
        return feature.place(level, generator, random, pos);
    }

    private static byte[] snapshot(ServerLevel level, WorldGenLevel region, ChunkAccess center, StructureManager sm) {
        ChunkAccess[] chunks = new ChunkAccess[9];
        int cx = center.getPos().x();
        int cz = center.getPos().z();
        for (int dz = -1; dz <= 1; dz++) {
            for (int dx = -1; dx <= 1; dx++) {
                chunks[(dz + 1) * 3 + dx + 1] = region.getChunk(cx + dx, cz + dz);
            }
        }
        long subTick = FeaturesFakeKernel263.getSubTick((net.minecraft.server.level.WorldGenRegion) region);
        int flags = sm.shouldGenerateStructures() ? FeaturesCodec263.FLAG_GENERATE_STRUCTURES : 0;
        return FeaturesCodec263.encodeSnapshot(level, chunks, subTick, flags);
    }

    private static long snapshotsSeen;

    /** Dumps the exact already-encoded kernel input; no second encode or world mutation. */
    static void dumpSnapshot(byte[] snapshot) {
        long sequence = snapshotsSeen++;
        if (snapshotDir == null || sequence % snapshotEvery != 0) {
            return;
        }
        int cx = java.nio.ByteBuffer.wrap(snapshot, 5, 4).order(java.nio.ByteOrder.LITTLE_ENDIAN).getInt();
        int cz = java.nio.ByteBuffer.wrap(snapshot, 9, 4).order(java.nio.ByteOrder.LITTLE_ENDIAN).getInt();
        Path out = snapshotDir.resolve("chunk-" + cx + "-" + cz + ".fsn1");
        try {
            Files.write(out, snapshot, StandardOpenOption.CREATE_NEW);
        } catch (IOException e) {
            throw new IllegalStateException("cannot write snapshot " + out, e);
        }
    }

    static int featureSemanticsCode() {
        try {
            int code = Integer.parseInt(FEATURE_SEMANTICS_CODE);
            if (code < 0 || code > 255) throw new NumberFormatException("outside u8");
            return code;
        } catch (NumberFormatException error) {
            throw new IllegalStateException("gaius.features.semanticsCode must be an integer in 0..255", error);
        }
    }

    private static void writeFeatureExportIfRequested(ChunkGenerator gen, ServerLevel level) {
        if (featureExportWritten || FEATURE_EXPORT == null || FEATURE_EXPORT.isBlank()) return;
        WorldgenFeatureExport263.BakeResult baked = handoff == null ? null : handoff.featureBake();
        if (baked == null && handoff == null && FeaturesCoverage263.preflightReason(gen, level) == null) {
            baked = WorldgenFeatureExport263.bake(gen, level.registryAccess(), featuresPerStep, featureSemanticsCode());
        }
        if (baked == null) return;
        try {
            writeFeatureExport(FEATURE_EXPORT, baked);
            featureExportWritten = true;
        } catch (IOException error) {
            System.out.println("FEATURES_EXPORT write failed " + error);
        }
    }

    static void writeFeatureExport(String file, WorldgenFeatureExport263.BakeResult baked) throws IOException {
        Path path = Path.of(file);
        Files.write(path, baked.image);
        Files.writeString(Path.of(file + ".report.txt"), baked.report, StandardCharsets.UTF_8);
        Files.writeString(Path.of(file + ".json"), baked.canonicalJson, StandardCharsets.UTF_8);
        System.out.println("FEATURES_EXPORT bytes=" + baked.image.length + " report=" + file + ".report.txt");
    }

    private static final StringBuilder POI_LOG = new StringBuilder();
    private static long poiEvents;

    /** Called by the agent at the start of {@code ServerLevel.updatePOIOnBlockStateChange}: the POI call log (see the agent). */
    public static synchronized void poiEvent(net.minecraft.core.BlockPos pos, net.minecraft.world.level.block.state.BlockState old,
            net.minecraft.world.level.block.state.BlockState now) {
        if (net.minecraft.world.entity.ai.village.poi.PoiTypes.hasPoi(old) || net.minecraft.world.entity.ai.village.poi.PoiTypes.hasPoi(now)) {
            poiEvents++;
            POI_LOG.append(pos.getX()).append(' ').append(pos.getY()).append(' ').append(pos.getZ()).append(' ')
                    .append(net.minecraft.world.level.block.Block.getId(old)).append(' ')
                    .append(net.minecraft.world.level.block.Block.getId(now)).append('\n');
        }
    }

    private static boolean finished;

    /** Prints and writes the report (idempotent); called by the harness after the run and by a shutdown hook. */
    public static synchronized void finish() {
        String poiFile = System.getProperty("gaius.features.poilog");
        if (poiFile != null && !finished) {
            try {
                Files.writeString(Path.of(poiFile), POI_LOG, StandardCharsets.UTF_8);
                System.out.println("FEATURES_POILOG events=" + poiEvents);
            } catch (IOException e) {
                System.out.println("FEATURES_POILOG write failed " + e);
            }
        }
        if (finished) {
            finished = true;
            return;
        }
        finished = true;
        if (System.getProperty("gaius.features.rawBrightnessLog") != null) {
            System.out.println(FeaturesCodec263.RecordingRegion.rawBrightnessReport());
        }
        String trace = System.getProperty("gaius.features.trace");
        if (MODE.equals("probe")) {
            if (trace != null) {
                try {
                    Files.writeString(Path.of(trace), PLACEMENT_TRACE, StandardCharsets.UTF_8);
                    if (BIOME_DUMP_FILE != null) {
                        Files.writeString(Path.of(BIOME_DUMP_FILE), BIOME_LINES, StandardCharsets.UTF_8);
                        String namesFile = BIOME_DUMP_FILE.endsWith(".txt")
                                ? BIOME_DUMP_FILE.substring(0, BIOME_DUMP_FILE.length() - 4) + ".names"
                                : BIOME_DUMP_FILE + ".names";
                        Files.writeString(Path.of(namesFile), BIOME_NAMES, StandardCharsets.UTF_8);
                    }
                } catch (IOException e) {
                    throw new IllegalStateException(e);
                }
            }
            return;
        }
        if (handoff == null) {
            return;
        }
        String compare = System.getProperty("gaius.features.compare");
        if (compare != null && handoff.kernel() instanceof FeaturesCompareKernel263 both) {
            try {
                Files.writeString(Path.of(compare), both.report(), StandardCharsets.UTF_8);
            } catch (IOException e) {
                System.out.println("FEATURES_COMPARE write failed " + e);
            }
            System.out.print("FEATURES_COMPARE " + both.report().replace("\n", "\nFEATURES_COMPARE ") + "\n");
        }
        String warm = System.getProperty("gaius.features.warmup", "100");
        String text = handoff.report(Integer.parseInt(warm));
        System.out.println("FEATURES_HANDOFF_SUMMARY " + text.replace("\n", "\nFEATURES_HANDOFF_SUMMARY "));
        try {
            String report = System.getProperty("gaius.features.report");
            if (report != null) {
                Files.writeString(Path.of(report), text, StandardCharsets.UTF_8);
            }
            String jobs = System.getProperty("gaius.features.jobs");
            if (jobs != null) {
                StringBuilder csv = new StringBuilder("cx,cz,handed,decline,prefixNs,eligNs,snapNs,kernelNs,installNs,javaSuffixNs,kDecNs,kCompNs,kEncNs,"
                        + "snapBytes,diffBytes,changedSec,wholeSec,voxels,ticks,poi,beOps,hm,rng,features,primed,lightReads,lightNonZero\n");
                for (FeaturesHandoff263.Job j : handoff.jobs) {
                    csv.append(j.cx).append(',').append(j.cz).append(',').append(j.handed ? 1 : 0).append(',')
                            .append(j.decline == null ? "" : j.decline.replace(',', ';')).append(',').append(j.prefixNs).append(',')
                            .append(j.eligibilityNs).append(',').append(j.snapshotNs).append(',').append(j.kernelNs).append(',')
                            .append(j.installNs).append(',').append(j.javaSuffixNs).append(',').append(j.kernelDecodeNs).append(',')
                            .append(j.kernelComputeNs).append(',').append(j.kernelEncodeNs).append(',').append(j.snapshotBytes).append(',')
                            .append(j.diffBytes).append(',').append(j.changedSections).append(',').append(j.wholeSections).append(',')
                            .append(j.voxels).append(',').append(j.ticks).append(',').append(j.poi).append(',').append(j.beOps).append(',')
                            .append(j.heightmaps).append(',').append(j.rngDraws).append(',').append(j.features).append(',').append(j.primed)
                            .append(',').append(j.lightReads).append(',').append(j.lightNonZero).append('\n');
                }
                Files.writeString(Path.of(jobs), csv, StandardCharsets.UTF_8);
            }
            trace = System.getProperty("gaius.features.trace");
            if (trace != null) {
                Files.writeString(Path.of(trace), TRACE, StandardCharsets.UTF_8);
            }
        } catch (IOException e) {
            System.out.println("FEATURES_HANDOFF_SUMMARY write failed " + e);
        }
    }
}
