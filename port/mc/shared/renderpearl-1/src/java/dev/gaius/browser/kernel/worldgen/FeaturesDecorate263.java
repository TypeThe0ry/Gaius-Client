package dev.gaius.browser.kernel.worldgen;

import it.unimi.dsi.fastutil.ints.IntArraySet;
import it.unimi.dsi.fastutil.ints.IntSet;
import it.unimi.dsi.fastutil.objects.ObjectArraySet;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.stream.Collectors;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderSet;
import net.minecraft.core.Registry;
import net.minecraft.core.SectionPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.BiomeGenerationSettings;
import net.minecraft.world.level.biome.FeatureSorter;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.levelgen.GenerationStep;
import net.minecraft.world.level.levelgen.WorldgenRandom;
import net.minecraft.world.level.levelgen.XoroshiroRandomSource;
import net.minecraft.world.level.levelgen.placement.FeaturePlacer;
import net.minecraft.world.level.levelgen.placement.PlacedFeature;
import net.minecraft.world.level.levelgen.structure.BoundingBox;
import net.minecraft.world.level.levelgen.structure.Structure;
import net.minecraft.world.level.levelgen.structure.StructureStart;
import net.minecraft.world.level.levelgen.structure.structures.JigsawStructure;

/**
 * {@code ChunkGenerator.applyBiomeDecoration} of 26.3 with a step range (the "applyBiomeDecorationRange" of the design):
 * a transcription of the vanilla bytecode (mirror-lock entry: {@code ChunkGenerator.applyBiomeDecoration} and its lambdas)
 * that runs decoration steps {@code [from, to)} only. The prefix is {@code [0, 6)}, the suffix the kernel's {@code [6, 11)}.
 * Behaviour for {@code [0, max)} equals the vanilla method (checked by the same-order oracle); only the crash-report wrapping
 * is left out.
 */
public final class FeaturesDecorate263 {
    private FeaturesDecorate263() {
    }

    /** The decoration step the kernel starts at: steps 0..5 (lakes .. strongholds) stay in Java. */
    public static final int SUFFIX_FROM = 6;

    /**
     * Oracle option (set by {@link FeaturesHotSpot263} from {@code -Dgaius.features.skip} / {@code .skipFile}, nothing else
     * touches it): the named placed features of the kernel steps ({@code >= SUFFIX_FROM}) are not placed at all, by every
     * runner of {@link #run} (reference, split, the Java suffix, the fake kernel). A Rust kernel that implements only some
     * feature types skips the same set, so both worlds stay comparable (design of the WP4 slice).
     */
    private static java.util.Set<String> skip = java.util.Collections.emptySet();

    /** Installs the skip list (an immutable copy; an empty set switches the option off). */
    public static void setSkip(java.util.Set<String> names) {
        skip = names == null ? java.util.Collections.emptySet() : java.util.Set.copyOf(names);
    }

    /** The placed feature names the oracle skips (empty unless the option is set). */
    public static java.util.Set<String> skipped() {
        return skip;
    }
    public static final int STEP_COUNT = GenerationStep.Decoration.values().length;

    /** Random source that reports every draw. */
    public static final class TraceRandom extends WorldgenRandom {
        private final FeaturesTrace263 trace;

        public TraceRandom(FeaturesTrace263 trace) {
            super(new XoroshiroRandomSource(0L));
            this.trace = trace;
        }

        @Override
        public int next(int bits) {
            int v = super.next(bits);
            trace.rng(bits, v);
            return v;
        }
    }

    public static WorldgenRandom newRandom(FeaturesTrace263 trace) {
        if (trace != null) {
            return new TraceRandom(trace);
        }
        // the vanilla method seeds the source from the clock; every later setDecorationSeed/setFeatureSeed reseeds it
        return new WorldgenRandom(new XoroshiroRandomSource(0L));
    }

    static BoundingBox writableArea(ChunkAccess chunk) {
        ChunkPos p = chunk.getPos();
        int minX = p.getMinBlockX();
        int minZ = p.getMinBlockZ();
        net.minecraft.world.level.LevelHeightAccessor h = chunk.getHeightAccessorForGeneration();
        int minY = h.getMinY() + 1;
        int maxY = h.getMaxY();
        return new BoundingBox(minX, minY, minZ, minX + 15, maxY, minZ + 15);
    }

    /** Statistics of one run. */
    public static final class Stats {
        public int features;
        public int appliedStructures;
    }

    /**
     * Runs steps {@code [from, to)} of the decoration of {@code chunk} on {@code level}.
     *
     * @param trace   per-feature trace or null
     * @param orderMutation test hook: sort the feature indices of a step in this direction ("desc") instead of ascending
     */
    public static void run(ChunkGenerator generator, WorldGenLevel level, ChunkAccess chunk, StructureManager sm,
            List<FeatureSorter.StepFeatureData> featuresPerStep, int from, int to, WorldgenRandom random,
            FeaturesTrace263 trace, String orderMutation, Stats stats) {
        ChunkPos chunkPos = chunk.getPos();
        if (SharedConstants.debugVoidTerrain(chunkPos)) {
            return;
        }
        SectionPos sectionPos = SectionPos.of(chunkPos, level.getMinSectionY());
        BlockPos origin = sectionPos.origin();
        Registry<Structure> structureRegistry = level.registryAccess().lookupOrThrow(Registries.STRUCTURE);
        Map<Integer, List<Structure>> structuresByStep = structureRegistry.stream()
                .collect(Collectors.groupingBy(structure -> structure.step().ordinal()));
        long decorationSeed = random.setDecorationSeed(level.getSeed(), origin.getX(), origin.getZ());
        Set<Holder<Biome>> biomes = new ObjectArraySet<>();
        ChunkPos.rangeClosed(sectionPos.chunk(), 1).forEach(p -> {
            ChunkAccess c = level.getChunk(p.x(), p.z());
            for (LevelChunkSection section : c.getSections()) {
                section.getBiomes().getAll(biomes::add);
            }
        });
        biomes.retainAll(generator.getBiomeSource().possibleBiomes());
        int stepCount = featuresPerStep.size();
        FeaturePlacer placer = new FeaturePlacer(level, generator);
        Registry<PlacedFeature> placedRegistry = level.registryAccess().lookupOrThrow(Registries.PLACED_FEATURE);
        int steps = Math.max(STEP_COUNT, stepCount);
        for (int step = from; step < Math.min(to, steps); step++) {
            int structureIndex = 0;
            if (sm.shouldGenerateStructures()) {
                for (Structure structure : structuresByStep.getOrDefault(step, Collections.emptyList())) {
                    random.setFeatureSeed(decorationSeed, structureIndex, step);
                    if (trace != null) {
                        trace.begin(step, 1000 + structureIndex, "structure");
                    }
                    for (net.minecraft.world.level.levelgen.structure.StructureStart start : sm.startsForStructure(
                            sectionPos.x(), sectionPos.z(), structure)) {
                        start.placeInChunk(level, sm, generator, random, writableArea(chunk), chunkPos);
                        if (stats != null) {
                            stats.appliedStructures++;
                        }
                    }
                    structureIndex++;
                }
            }
            if (step < stepCount) {
                IntSet indices = new IntArraySet();
                FeatureSorter.StepFeatureData data = featuresPerStep.get(step);
                for (Holder<Biome> biome : biomes) {
                    BiomeGenerationSettings settings = generator.getBiomeGenerationSettings(biome);
                    List<HolderSet<PlacedFeature>> perStep = settings.features();
                    if (step >= perStep.size()) {
                        continue;
                    }
                    perStep.get(step).stream().map(Holder::value).forEach(pf -> indices.add(data.indexMapping().applyAsInt(pf)));
                }
                int[] sorted = indices.toIntArray();
                Arrays.sort(sorted);
                if ("feature-order".equals(orderMutation) && FeaturesMutations263.enabled("feature-order") && step == 9) {
                    for (int i = 0, j = sorted.length - 1; i < j; i++, j--) {
                        int t = sorted[i];
                        sorted[i] = sorted[j];
                        sorted[j] = t;
                    }
                }
                for (int index : sorted) {
                    PlacedFeature placed = data.features().get(index);
                    if (!skip.isEmpty() && step >= SUFFIX_FROM
                            && skip.contains(placedRegistry.getResourceKey(placed).map(k -> k.identifier().toString()).orElse("?"))) {
                        continue;
                    }
                    random.setFeatureSeed(decorationSeed, index, step);
                    if (trace != null) {
                        trace.begin(step, index, placedRegistry.getResourceKey(placed).map(k -> k.identifier().toString()).orElse("?"));
                    }
                    placer.placeWithBiomeCheck(placed, random, origin);
                    if (stats != null) {
                        stats.features++;
                    }
                }
            }
        }
        if (trace != null) {
            trace.end();
        }
        level.setCurrentlyGenerating(null);
    }

    static final String UNSUPPORTED_STRUCTURE = "STRUCTURE_PIECES_UNSUPPORTED:";

    /** Whether omitting the structure loop in the selected suffix is observable. */
    static String unsupportedStructure(WorldGenLevel level, StructureManager manager, ChunkAccess chunk, int from) {
        if (!manager.shouldGenerateStructures()) return null;
        ChunkPos center = chunk.getPos();
        BoundingBox area = writableArea(chunk);
        Registry<Structure> registry = level.registryAccess().lookupOrThrow(Registries.STRUCTURE);
        // Vanilla looks up references on the center, even when the owning start is outside the snapshot.
        // The post-prefix block snapshot already contains all earlier-step effects.
        for (Structure structure : registry) {
            if (structure.step().ordinal() < from) continue;
            for (StructureStart start : manager.startsForStructure(center.x(), center.z(), structure)) {
                // JigsawStructure is final and inherits the empty Structure.afterPlace. A missing intersection
                // alone is insufficient for a structure whose afterPlace may consume random or mutate the world.
                if (!(structure instanceof JigsawStructure)
                        || (!FeaturesMutations263.enabled("ignore-suffix-pieces") && intersects(start, area))) {
                    var id = registry.getKey(structure);
                    return id == null ? "STRUCTURE_STATE_UNAVAILABLE" : UNSUPPORTED_STRUCTURE + id;
                }
            }
        }
        // Later features independently reseed their decoration RNG. No structure in this suffix ran code.
        return null;
    }

    static boolean intersects(StructureStart start, BoundingBox area) {
        for (var piece : start.getPieces()) {
            if (piece.getBoundingBox().intersects(area)) return true;
        }
        return false;
    }
}
