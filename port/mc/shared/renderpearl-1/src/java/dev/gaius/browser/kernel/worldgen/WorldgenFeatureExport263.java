package dev.gaius.browser.kernel.worldgen;

import com.mojang.serialization.DynamicOps;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.IdentityHashMap;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderSet;
import net.minecraft.core.IdMapper;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.tags.TagKey;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.BiomeGenerationSettings;
import net.minecraft.world.level.biome.FeatureSorter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Property;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.NoiseBasedChunkGenerator;
import net.minecraft.world.level.levelgen.feature.Feature;
import net.minecraft.world.level.levelgen.placement.PlacedFeature;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.core.Direction;

/**
 * Exports the live world-generation feature data consumed by the FEATURES kernel.
 *
 * <p>All registry-backed codecs run through {@link RegistryAccess#createSerializationContext},
 * so references use live registry names and direct holders remain inline. The caller supplies
 * the generator's already memoized {@code featuresPerStep} list; this class never rebuilds or
 * caches it across worlds.
 *
 * <p>Container header: {@code GFIR:u32, version:u16=1, semantics:u8, reserved:u8=0,
 * section_count:u32, total_len:u32}. Each section is {@code tag:u32,len:u32,payload}. The
 * payload layouts are kept in sync with the Rust FEATURES reader: {@code STRS}, {@code FBLK},
 * {@code FTAG}, {@code FBIO}, {@code FSEQ}, {@code FPRG}, {@code FMET} (called FMETA in prose). Every integer is
 * little-endian. Value trees use the typed tags documented by {@link FeatureValueCodec263}.
 */
public final class WorldgenFeatureExport263 {
    private static final int VERSION = 1;
    private static final int NONE = -1;
    private static final int FROM_STEP = 6;
    private static final int MAX_STATE_COUNT = 65_535;
    private static final Direction[] DIRECTIONS = {
        Direction.DOWN, Direction.UP, Direction.NORTH, Direction.SOUTH, Direction.WEST, Direction.EAST
    };
    private static final SupportType[] SUPPORT_TYPES = {SupportType.FULL, SupportType.CENTER, SupportType.RIGID};
    private static volatile StaticBlockCache cachedStaticBlocks;

    private WorldgenFeatureExport263() {
    }

    /**
     * Immutable cache of static block/fluid/state inventory that depends solely on
     * {@link BuiltInRegistries#BLOCK}, {@link BuiltInRegistries#FLUID}, and {@link Block#BLOCK_STATE_REGISTRY}.
     * Safe to pre-compute while parked on the title screen and reuse across worlds and datapacks.
     */
    private static final class StaticBlockCache {
        final List<Block> blocks;
        final Map<Block, Integer> blockIds;
        final int[] blockRegIds;
        final String[] blockNames;
        final String[] blockSimpleNames;
        final BlockLayout[] layoutsByBlockIndex;
        final Map<Block, BlockLayout> layouts;
        final List<String> inventoryStrings;
        final int stateCount;
        final int[] stateBlockIndex;
        final long[] stateFlags;
        final String[] stateFluidName;
        final byte[] stateFluidAmount;
        final int[] stateOrdinalOffsets;
        final int[] stateOrdinals;
        final int[] stateSturdyMask;

        StaticBlockCache(Registry<Block> blockRegistry, Registry<Fluid> fluidRegistry) {
            this.blocks = sortedBlocks(blockRegistry);
            int blockCount = blocks.size();
            this.blockIds = new IdentityHashMap<>(blockCount * 2);
            this.blockRegIds = new int[blockCount];
            this.blockNames = new String[blockCount];
            this.blockSimpleNames = new String[blockCount];
            this.layoutsByBlockIndex = new BlockLayout[blockCount];
            this.layouts = new IdentityHashMap<>(blockCount * 2);
            List<String> strings = new ArrayList<>(blockCount * 4);
            for (int b = 0; b < blockCount; b++) {
                Block block = blocks.get(b);
                blockIds.put(block, b);
                blockRegIds[b] = blockRegistry.getId(block);
                String name = blockName(blockRegistry, block);
                String simple = block.getClass().getSimpleName();
                blockNames[b] = name;
                blockSimpleNames[b] = simple;
                BlockLayout layout = new BlockLayout(block);
                layoutsByBlockIndex[b] = layout;
                layouts.put(block, layout);
                strings.add(name);
                strings.add(simple);
                for (PropertyLayout property : layout.properties) {
                    strings.add(property.name);
                    strings.addAll(property.values);
                }
            }

            IdMapper<BlockState> stateRegistry = Block.BLOCK_STATE_REGISTRY;
            this.stateCount = stateRegistry.size();
            this.stateBlockIndex = new int[stateCount];
            this.stateFlags = new long[stateCount];
            this.stateFluidName = new String[stateCount];
            this.stateFluidAmount = new byte[stateCount];
            this.stateOrdinalOffsets = new int[stateCount + 1];
            this.stateSturdyMask = new int[stateCount];

            int totalOrdinals = 0;
            for (int stateId = 0; stateId < stateCount; stateId++) {
                BlockState state = stateRegistry.byId(stateId);
                if (state == null) {
                    throw new IllegalStateException("missing global state at id " + stateId);
                }
                Integer blockIndex = blockIds.get(state.getBlock());
                if (blockIndex == null) {
                    throw new IllegalStateException("state block is not in the live block registry: " + stateId);
                }
                stateBlockIndex[stateId] = blockIndex;
                stateOrdinalOffsets[stateId] = totalOrdinals;
                totalOrdinals += layoutsByBlockIndex[blockIndex].properties.size();
            }
            stateOrdinalOffsets[stateCount] = totalOrdinals;
            this.stateOrdinals = new int[totalOrdinals];

            Map<Fluid, String> fluidNameCache = new IdentityHashMap<>();
            for (int stateId = 0; stateId < stateCount; stateId++) {
                BlockState state = stateRegistry.byId(stateId);
                Block block = state.getBlock();
                int blockIndex = stateBlockIndex[stateId];
                long flags = 0;
                if (state.isAir()) flags |= 1L;
                if (state.canBeReplaced()) flags |= 1L << 1;
                if (state.isSolid()) flags |= 1L << 2;
                if (state.liquid()) flags |= 1L << 3;
                if (state.hasBlockEntity()) flags |= 1L << 4;
                if (state.isCollisionShapeFullBlock(EmptyBlockGetter.INSTANCE, BlockPos.ZERO)) flags |= 1L << 5;
                if (Block.isShapeFullBlock(state.getOcclusionShape())) flags |= 1L << 6;
                if (state == block.defaultBlockState()) flags |= 1L << 7;
                for (int face = 0; face < DIRECTIONS.length; face++) {
                    if (Block.isShapeFullBlock(state.getFaceOcclusionShape(DIRECTIONS[face]))) flags |= 1L << (8 + face);
                }
                if (state.isSolidRender()) flags |= 1L << 14;
                if (state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO).getFaceShape(Direction.UP).isEmpty()) {
                    flags |= 1L << 15;
                }
                if (Block.isFaceFull(state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO), Direction.UP)) {
                    flags |= 1L << 48;
                }
                for (int face = 0; face < DIRECTIONS.length; face++) {
                    if (Block.isFaceFull(state.getBlockSupportShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO), DIRECTIONS[face])
                            || Block.isFaceFull(state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO), DIRECTIONS[face])) {
                        flags |= 1L << (49 + face);
                    }
                }
                stateFlags[stateId] = flags;

                FluidState fluid = state.getFluidState();
                if (!fluid.isEmpty()) {
                    Fluid fluidType = fluid.getType();
                    String fluidName;
                    if (fluidNameCache.containsKey(fluidType)) {
                        fluidName = fluidNameCache.get(fluidType);
                    } else {
                        Identifier fluidId = fluidRegistry.getKey(fluidType);
                        fluidName = fluidId == null ? null : fluidId.toString();
                        fluidNameCache.put(fluidType, fluidName);
                        if (fluidName != null) strings.add(fluidName);
                    }
                    stateFluidName[stateId] = fluidName;
                    stateFluidAmount[stateId] = (byte) fluid.getAmount();
                }

                List<PropertyLayout> properties = layoutsByBlockIndex[blockIndex].properties;
                int offset = stateOrdinalOffsets[stateId];
                for (int i = 0; i < properties.size(); i++) {
                    stateOrdinals[offset + i] = properties.get(i).ordinal(state);
                }

                int sturdyMask = 0;
                int bit = 0;
                for (Direction direction : DIRECTIONS) {
                    for (SupportType support : SUPPORT_TYPES) {
                        if (state.isFaceSturdy(EmptyBlockGetter.INSTANCE, BlockPos.ZERO, direction, support)) {
                            sturdyMask |= 1 << bit;
                        }
                        bit++;
                    }
                }
                stateSturdyMask[stateId] = sturdyMask;
            }
            this.inventoryStrings = strings;
        }
    }

    /** Pre-computes the static block/fluid/state inventory while parked on the title screen. */
    public static boolean prewarmStaticBlockCache() {
        return getStaticBlockCache(BuiltInRegistries.BLOCK, BuiltInRegistries.FLUID) != null;
    }

    private static StaticBlockCache getStaticBlockCache(Registry<Block> blockRegistry, Registry<Fluid> fluidRegistry) {
        if (blockRegistry != BuiltInRegistries.BLOCK || fluidRegistry != BuiltInRegistries.FLUID) {
            return null;
        }
        StaticBlockCache existing = cachedStaticBlocks;
        if (existing != null && existing.stateCount == Block.BLOCK_STATE_REGISTRY.size()) {
            return existing;
        }
        StaticBlockCache built = new StaticBlockCache(blockRegistry, fluidRegistry);
        cachedStaticBlocks = built;
        return built;
    }

    /** One typed program root and its canonical codec value. */
    private static final class Program {
        final int kind;
        final String name;
        final Object object;
        final FeatureValueCodec263.Value tree;
        final String treeJson;

        Program(int kind, String name, Object object, FeatureValueCodec263.Value tree, String treeJson) {
            this.kind = kind;
            this.name = name;
            this.object = object;
            this.tree = tree;
            this.treeJson = treeJson;
        }
    }

    /** Per-block property layout computed once per block: properties sorted by name, values sorted by name. */
    private static final class BlockLayout {
        final List<PropertyLayout> properties = new ArrayList<>();

        BlockLayout(Block block) {
            List<Property<?>> sorted = new ArrayList<>(block.getStateDefinition().getProperties());
            sorted.sort((left, right) -> compareUtf8(left.getName(), right.getName()));
            for (Property<?> property : sorted) {
                properties.add(new PropertyLayout(property));
            }
        }
    }

    private static final class PropertyLayout {
        final Property<?> property;
        final String name;
        final List<String> values = new ArrayList<>();
        final Map<String, Integer> ordinalByName = new HashMap<>();

        @SuppressWarnings({"rawtypes", "unchecked"})
        PropertyLayout(Property<?> property) {
            this.property = property;
            this.name = property.getName();
            for (Object value : property.getPossibleValues()) {
                values.add(((Property) property).getName((Comparable) value));
            }
            values.sort(WorldgenFeatureExport263::compareUtf8);
            for (int i = 0; i < values.size(); i++) {
                ordinalByName.put(values.get(i), i);
            }
        }

        @SuppressWarnings({"rawtypes", "unchecked"})
        int ordinal(BlockState state) {
            Comparable value = state.getValue((Property) property);
            Integer ordinal = ordinalByName.get(((Property) property).getName(value));
            if (ordinal == null) {
                throw new IllegalStateException("state property value is absent from its domain: " + name);
            }
            return ordinal;
        }
    }

    /**
     * One block class record of the FMET behaviour table. Flags: bit 0 {@code canSurvive} declared below the
     * base class, bit 1 {@code updateShape} declared, bit 2 class absent from the committed scan table (treated
     * as overriding), bit 3 a block of this class is named by the baked programs.
     */
    private static final class BehaviourClass {
        final String name;
        int flags;

        BehaviourClass(String name, int flags) {
            this.name = name;
            this.flags = flags;
        }

        boolean overrides() {
            return (flags & 7) != 0;
        }

        boolean closureRelevant() {
            return overrides() && (flags & 8) != 0;
        }
    }

    /** A category/name pair used by the coverage report. */
    public static final class TypeName implements Comparable<TypeName> {
        public final int kind;
        public final String name;

        public TypeName(int kind, String name) {
            this.kind = kind;
            this.name = name;
        }

        @Override
        public int compareTo(TypeName other) {
            int byKind = Integer.compare(kind, other.kind);
            return byKind != 0 ? byKind : name.compareTo(other.name);
        }

        @Override
        public String toString() {
            return kind + ":" + name;
        }
    }

    /** Immutable bake result; bytes are safe to pass to the Rust loader. */
    public static final class BakeResult {
        public final byte[] image;
        public final String report;
        public final String canonicalJson;
        public final List<TypeName> closureTypes;
        public final List<String> unboundTags;
        public final int placedCount;
        public final int configuredCount;
        public final int biomeCount;
        public final int stateCount;
        public final int tagCount;
        public final int codecRoundTripMismatches;
        public final boolean sequenceMatches;
        /** Sorted program references that do not resolve to a named program (empty for a sound image). */
        public final List<String> unresolvedReferences;
        /** Sorted closure types whose name is not in the live registry of their kind (empty for a sound image). */
        public final List<String> misclassifiedTypes;

        private BakeResult(byte[] image, String report, String canonicalJson, List<TypeName> closureTypes,
                List<String> unboundTags, int placedCount, int configuredCount, int biomeCount, int stateCount,
                int tagCount, int codecRoundTripMismatches, boolean sequenceMatches,
                List<String> unresolvedReferences, List<String> misclassifiedTypes) {
            this.image = image;
            this.report = report;
            this.canonicalJson = canonicalJson;
            this.closureTypes = Collections.unmodifiableList(new ArrayList<>(closureTypes));
            this.unboundTags = Collections.unmodifiableList(new ArrayList<>(unboundTags));
            this.placedCount = placedCount;
            this.configuredCount = configuredCount;
            this.biomeCount = biomeCount;
            this.stateCount = stateCount;
            this.tagCount = tagCount;
            this.codecRoundTripMismatches = codecRoundTripMismatches;
            this.sequenceMatches = sequenceMatches;
            this.unresolvedReferences = Collections.unmodifiableList(new ArrayList<>(unresolvedReferences));
            this.misclassifiedTypes = Collections.unmodifiableList(new ArrayList<>(misclassifiedTypes));
        }
    }

    private static final class Section {
        final String name;
        final byte[] body;

        Section(String name, byte[] body) {
            this.name = name;
            this.body = body;
        }
    }

    /**
     * Bakes one live generator after its registry tags have been bound.
     *
     * @param generator live chunk generator
     * @param registries live level registry access, including bound tags
     * @param featuresPerStep the generator's memoized FeatureSorter result
     * @param semanticsCode the selected profile's featureSemantics.code
     */
    public static BakeResult bake(ChunkGenerator generator, RegistryAccess registries,
            List<FeatureSorter.StepFeatureData> featuresPerStep, int semanticsCode) {
        return bakeInternal(generator, registries, featuresPerStep, semanticsCode, true);
    }

    /** Runtime fast path: produces the identical GFIR image and coverage checks without codec round-trip or JSON/text reports. */
    public static BakeResult bakeForRuntime(ChunkGenerator generator, RegistryAccess registries,
            List<FeatureSorter.StepFeatureData> featuresPerStep, int semanticsCode) {
        return bakeInternal(generator, registries, featuresPerStep, semanticsCode, false);
    }

    private static BakeResult bakeInternal(ChunkGenerator generator, RegistryAccess registries,
            List<FeatureSorter.StepFeatureData> featuresPerStep, int semanticsCode, boolean fullDiagnostics) {
        if (semanticsCode < 0 || semanticsCode > 255) {
            throw new IllegalArgumentException("feature semantics code is outside u8");
        }
        if (generator == null || registries == null || featuresPerStep == null) {
            throw new NullPointerException("generator, registries, and memoized sequence are required");
        }
        long phaseStarted = System.nanoTime();
        Registry<PlacedFeature> placedRegistry = registries.lookupOrThrow(Registries.PLACED_FEATURE);
        Registry<Feature> featureRegistry = registries.lookupOrThrow(Registries.FEATURE);
        Registry<Biome> biomeRegistry = registries.lookupOrThrow(Registries.BIOME);
        Registry<Block> blockRegistry = registries.lookupOrThrow(Registries.BLOCK);
        Registry<Fluid> fluidRegistry = registries.lookupOrThrow(Registries.FLUID);
        DynamicOps<FeatureValueCodec263.Value> ops = registries.createSerializationContext(FeatureValueCodec263.ops());
        logBakePhase("registry-access", phaseStarted);

        phaseStarted = System.nanoTime();
        Collector collector = new Collector(placedRegistry, featureRegistry, ops);
        collector.providers = loadProviders(registries, ops);
        collector.blockRegistry = blockRegistry;
        boolean sequenceMatches = checkSequence(featuresPerStep);
        for (int step = FROM_STEP; step < featuresPerStep.size(); step++) {
            for (PlacedFeature feature : featuresPerStep.get(step).features()) {
                collector.queuePlaced(feature);
            }
        }
        collector.drain();
        logBakePhase("program-codec-closure", phaseStarted);

        phaseStarted = System.nanoTime();
        List<Program> programs = new ArrayList<>(collector.placedOrder);
        programs.addAll(collector.configuredOrder);
        programs.sort(Comparator.comparingInt((Program p) -> p.kind)
                .thenComparing(p -> p.name, Comparator.nullsFirst(String::compareTo))
                .thenComparing(p -> p.treeJson));
        IdentityHashMap<Program, Integer> programIds = new IdentityHashMap<>();
        List<Program> placedPrograms = new ArrayList<>();
        List<Program> configuredPrograms = new ArrayList<>();
        for (int i = 0; i < programs.size(); i++) {
            Program program = programs.get(i);
            programIds.put(program, i);
            if (program.kind == 0) {
                placedPrograms.add(program);
            } else {
                configuredPrograms.add(program);
            }
        }
        Map<PlacedFeature, Integer> placedIds = new IdentityHashMap<>();
        for (Map.Entry<PlacedFeature, Program> entry : collector.placedByObject.entrySet()) {
            placedIds.put(entry.getKey(), programIds.get(entry.getValue()));
        }
        List<String> unresolved = checkReferences(programs);
        logBakePhase("program-order", phaseStarted);

        phaseStarted = System.nanoTime();
        Set<Holder<Biome>> possible = generator.getBiomeSource().possibleBiomes();
        List<Holder<Biome>> biomes = new ArrayList<>(possible);
        biomes.sort(Comparator.comparingInt(holder -> biomeRegistry.getId(holder.value())));
        if (biomes.size() != possible.size()) {
            throw new IllegalStateException("possible biome set changed while baking");
        }

        FeatureValueCodec263.StringTable strings = new FeatureValueCodec263.StringTable();
        for (Program program : programs) {
            FeatureValueCodec263.collectStrings(program.tree, strings);
            if (program.name != null) strings.add(program.name);
        }
        String mutation = activeMutation();
        StaticBlockCache staticBlocks = (mutating(mutation, "ir-prop-order") || mutating(mutation, "ir-state-flag"))
                ? null : getStaticBlockCache(blockRegistry, fluidRegistry);
        Map<Block, Integer> blockIds;
        List<Block> blocks;
        Map<Block, BlockLayout> layouts;
        if (staticBlocks != null) {
            blockIds = staticBlocks.blockIds;
            blocks = staticBlocks.blocks;
            layouts = staticBlocks.layouts;
            for (int i = 0; i < staticBlocks.inventoryStrings.size(); i++) {
                strings.add(staticBlocks.inventoryStrings.get(i));
            }
        } else {
            blockIds = blockIndices(blockRegistry);
            blocks = sortedBlocks(blockRegistry);
            layouts = new IdentityHashMap<>();
            for (Block block : blocks) {
                BlockLayout layout = new BlockLayout(block);
                layouts.put(block, layout);
                strings.add(blockName(blockRegistry, block));
                strings.add(block.getClass().getSimpleName());
                for (PropertyLayout property : layout.properties) {
                    strings.add(property.name);
                    for (String value : property.values) {
                        strings.add(value);
                    }
                }
            }
        }
        Set<String> tagNames = collectTagNames(programs);
        for (String implicit : FeatureImplicitTags263.all()) {
            tagNames.add(normalizeTagName(implicit));
        }
        for (String tagName : tagNames) {
            strings.add(tagName);
        }
        for (Holder<Biome> biome : biomes) {
            strings.add(registryName(biomeRegistry.getResourceKey(biome.value())));
        }
        if (staticBlocks == null) {
            for (int stateId = 0; stateId < Block.BLOCK_STATE_REGISTRY.size(); stateId++) {
                BlockState state = Block.BLOCK_STATE_REGISTRY.byId(stateId);
                if (state != null) {
                    Identifier fluidId = fluidRegistry.getKey(state.getFluidState().getType());
                    if (fluidId != null && !state.getFluidState().isEmpty()) {
                        strings.add(fluidId.toString());
                    }
                }
            }
        }
        logBakePhase("table-inventory", phaseStarted);

        phaseStarted = System.nanoTime();
        List<TypeName> closureTypes = new ArrayList<>(collectTypes(programs));
        List<String> misclassified = checkTypeKinds(closureTypes);
        List<BehaviourClass> behaviourClasses = collectBehaviourClasses(blockRegistry, blocks, programs);
        for (BehaviourClass behaviour : behaviourClasses) {
            strings.add(behaviour.name);
            if (behaviour.closureRelevant()) {
                closureTypes.add(new TypeName(7, behaviour.name));
            }
        }
        Collections.sort(closureTypes);
        logBakePhase("closure-types", phaseStarted);
        phaseStarted = System.nanoTime();
        List<String> unboundTags = new ArrayList<>();
        byte[] statesSection = staticBlocks != null
                ? encodeBlocksFromCache(staticBlocks, strings)
                : encodeBlocks(blockRegistry, fluidRegistry, blocks, layouts, blockIds, strings, mutation);
        logBakePhase("FBLK", phaseStarted);
        phaseStarted = System.nanoTime();
        byte[] tagsSection = encodeTags(blockRegistry, blocks, blockIds, tagNames, strings, unboundTags, mutation);
        logBakePhase("FTAG", phaseStarted);
        phaseStarted = System.nanoTime();
        byte[] biomeSection = encodeBiomes(generator, biomeRegistry, biomes, featuresPerStep, placedPrograms, strings,
                ops, mutation);
        logBakePhase("FBIO", phaseStarted);
        phaseStarted = System.nanoTime();
        byte[] sequenceSection = encodeSequence(featuresPerStep, placedIds, sequenceMatches, mutation);
        logBakePhase("FSEQ", phaseStarted);
        phaseStarted = System.nanoTime();
        byte[] programSection = encodePrograms(programs, strings, mutation);
        logBakePhase("FPRG", phaseStarted);
        phaseStarted = System.nanoTime();
        byte[] stringsSection = encodeStrings(strings);
        logBakePhase("STRS", phaseStarted);
        List<Section> sections = new ArrayList<>();
        sections.add(new Section("STRS", stringsSection));
        sections.add(new Section("FBLK", statesSection));
        sections.add(new Section("FTAG", tagsSection));
        sections.add(new Section("FBIO", biomeSection));
        sections.add(new Section("FSEQ", sequenceSection));
        sections.add(new Section("FPRG", programSection));
        phaseStarted = System.nanoTime();
        byte[] image = encodeContainer(semanticsCode, sections, programs, biomes.size(),
                Block.BLOCK_STATE_REGISTRY.size(), tagNames.size(), closureTypes, behaviourClasses, strings);
        logBakePhase("container", phaseStarted);
        int mismatches = 0;
        String json = "";
        String report = "";
        if (fullDiagnostics) {
            phaseStarted = System.nanoTime();
            mismatches = checkRoundTrip(programs, ops);
            logBakePhase("vanilla-codec-roundtrip", phaseStarted);
            json = canonicalJson(programs, closureTypes, unboundTags, mismatches, sequenceMatches);
            report = report(programs, placedPrograms, configuredPrograms, biomes.size(),
                    Block.BLOCK_STATE_REGISTRY.size(), tagNames.size(), image.length, closureTypes, unboundTags,
                    mismatches, sequenceMatches, unresolved, misclassified, behaviourClasses);
        }
        return new BakeResult(image, report, json, closureTypes, unboundTags, placedPrograms.size(),
                configuredPrograms.size(), biomes.size(), Block.BLOCK_STATE_REGISTRY.size(), tagNames.size(), mismatches,
                sequenceMatches, unresolved, misclassified);
    }

    private static void logBakePhase(String phase, long started) {
        System.out.println("FEATURES_BAKE phase=" + phase + " ms=" + ((System.nanoTime() - started) / 1_000_000L));
    }

    private static String activeMutation() {
        String mutation = FeaturesMutations263.active();
        if (mutation == null || !mutation.startsWith("ir-")) return null;
        switch (mutation) {
            case "ir-tag-drop":
            case "ir-hasfeature-flip":
            case "ir-seq-swap":
            case "ir-float-as-double":
            case "ir-state-flag":
            case "ir-prop-order":
            case "ir-defaults-omit":
            case "ir-biome-id-off":
                System.out.println("FEATURES_BAKE mutation=" + mutation);
                return mutation;
            default:
                throw new IllegalArgumentException("unknown gaius.features.mutate value: " + mutation);
        }
    }

    private static boolean mutating(String active, String name) {
        return active != null && active.equals(name);
    }

    /**
     * Resolves every program reference of the baked trees against the named programs: a placed root names a
     * configured program in {@code feature}; every other placed-holder field names a placed program (or holds an
     * inline root). Returns the sorted unresolved references as {@code kind:name}; tag references do not resolve.
     */
    private static List<String> checkReferences(List<Program> programs) {
        Set<String> namedPlaced = new TreeSet<>();
        Set<String> namedConfigured = new TreeSet<>();
        for (Program program : programs) {
            if (program.name == null) continue;
            if (program.kind == 0) namedPlaced.add(program.name); else namedConfigured.add(program.name);
        }
        Set<String> unresolved = new TreeSet<>();
        for (Program program : programs) {
            if (program.kind == 0) {
                checkPlacedRoot(program.tree, namedPlaced, namedConfigured, unresolved);
            } else {
                checkConfiguredTree(program.tree, null, namedPlaced, namedConfigured, unresolved);
            }
        }
        return new ArrayList<>(unresolved);
    }

    private static void checkPlacedRoot(FeatureValueCodec263.Value root, Set<String> namedPlaced,
            Set<String> namedConfigured, Set<String> unresolved) {
        if (root.kind() != FeatureValueCodec263.Value.Kind.MAP) {
            unresolved.add("placed:<not-a-map>");
            return;
        }
        FeatureValueCodec263.Value feature = root.mapValue().get("feature");
        if (feature == null) {
            unresolved.add("placed:<missing-feature>");
        } else if (feature.kind() == FeatureValueCodec263.Value.Kind.STRING) {
            if (!namedConfigured.contains(feature.stringValue())) {
                unresolved.add("configured:" + feature.stringValue());
            }
        } else {
            checkConfiguredTree(feature, null, namedPlaced, namedConfigured, unresolved);
        }
        FeatureValueCodec263.Value placement = root.mapValue().get("placement");
        if (placement != null) checkConfiguredTree(placement, "placement", namedPlaced, namedConfigured, unresolved);
    }

    private static void checkConfiguredTree(FeatureValueCodec263.Value value, String field, Set<String> namedPlaced,
            Set<String> namedConfigured, Set<String> unresolved) {
        switch (value.kind()) {
            case STRING:
                if (field != null && PLACED_HOLDER_FIELDS.contains(field)) {
                    String name = value.stringValue();
                    if (!namedPlaced.contains(name)) unresolved.add("placed:" + name);
                }
                return;
            case LIST:
                for (FeatureValueCodec263.Value child : value.listValue()) {
                    checkConfiguredTree(child, field, namedPlaced, namedConfigured, unresolved);
                }
                return;
            case MAP:
                Map<String, FeatureValueCodec263.Value> map = value.mapValue();
                if (map.containsKey("feature") && map.containsKey("placement")) {
                    checkPlacedRoot(value, namedPlaced, namedConfigured, unresolved);
                    return;
                }
                if ("minecraft:weighted_random_selector".equals(stringValue(map.get("type")))) {
                    FeatureValueCodec263.Value weighted = map.get("features");
                    if (weighted != null && weighted.kind() == FeatureValueCodec263.Value.Kind.LIST) {
                        for (FeatureValueCodec263.Value entry : weighted.listValue()) {
                            if (entry.kind() != FeatureValueCodec263.Value.Kind.MAP) continue;
                            FeatureValueCodec263.Value data = entry.mapValue().get("data");
                            if (data != null) {
                                checkConfiguredTree(data, "feature", namedPlaced, namedConfigured, unresolved);
                            }
                        }
                    }
                }
                for (Map.Entry<String, FeatureValueCodec263.Value> entry : map.entrySet()) {
                    checkConfiguredTree(entry.getValue(), entry.getKey(), namedPlaced, namedConfigured, unresolved);
                }
                return;
            default:
                return;
        }
    }

    /**
     * Checks that every closure type name (kind guessed from the field it sits under) is registered under its
     * kind in the live vanilla type registries. Misclassification would hide behind a self-consistent Rust copy
     * of the same field-name rules, so the registries are the authority.
     */
    private static List<String> checkTypeKinds(List<TypeName> types) {
        Set<String> wrong = new TreeSet<>();
        for (TypeName type : types) {
            Identifier id = Identifier.tryParse(type.name);
            boolean known;
            switch (type.kind) {
                case 0:
                    known = id != null && BuiltInRegistries.FEATURE_TYPE.containsKey(id);
                    break;
                case 1:
                    known = id != null && BuiltInRegistries.PLACEMENT_MODIFIER_TYPE.containsKey(id);
                    break;
                case 2:
                    known = id != null && BuiltInRegistries.BLOCK_PREDICATE_TYPE.containsKey(id);
                    break;
                case 3:
                    known = id != null && (BuiltInRegistries.INT_PROVIDER_TYPE.containsKey(id)
                            || BuiltInRegistries.FLOAT_PROVIDER_TYPE.containsKey(id)
                            || BuiltInRegistries.HEIGHT_PROVIDER_TYPE.containsKey(id)
                            || BuiltInRegistries.BLOCK_STATE_PROVIDER_TYPE.containsKey(id));
                    break;
                case 4:
                    known = id != null && (BuiltInRegistries.FOLIAGE_PLACER_TYPE.containsKey(id)
                            || BuiltInRegistries.TRUNK_PLACER_TYPE.containsKey(id)
                            || BuiltInRegistries.ROOT_PLACER_TYPE.containsKey(id));
                    break;
                case 5:
                    known = id != null && BuiltInRegistries.TREE_DECORATOR_TYPE.containsKey(id);
                    break;
                case 6:
                    known = id != null && BuiltInRegistries.FEATURE_SIZE_TYPE.containsKey(id);
                    break;
                case 8:
                    known = id != null && (BuiltInRegistries.RULE_TEST.containsKey(id)
                            || BuiltInRegistries.POS_RULE_TEST.containsKey(id));
                    break;
                default:
                    known = false;
                    break;
            }
            if (!known) wrong.add(type.kind + ":" + type.name);
        }
        return new ArrayList<>(wrong);
    }

    /**
     * One behaviour record per block class simple name in the live block registry. Flags come from the
     * committed bytecode scan table ({@link FeatureBehaviourTable263}); a class missing from it is marked
     * unknown. "Used" marks classes of blocks whose registry name occurs as a string anywhere in the baked
     * programs outside type, tag and feature-reference fields (state ids, block predicates, rule tests);
     * tag members are not counted because tags only select blocks, they never place them.
     */
    private static List<BehaviourClass> collectBehaviourClasses(Registry<Block> blockRegistry, List<Block> blocks,
            List<Program> programs) {
        Set<String> named = new TreeSet<>();
        for (Program program : programs) {
            collectBlockNames(program.tree, null, named);
        }
        Map<String, BehaviourClass> byName = new java.util.TreeMap<>();
        for (Block block : blocks) {
            String simple = block.getClass().getSimpleName();
            BehaviourClass record = byName.get(simple);
            if (record == null) {
                int scan = FeatureBehaviourTable263.flags(simple);
                record = new BehaviourClass(simple, scan < 0 ? 4 : scan);
                byName.put(simple, record);
            }
            if (named.contains(blockName(blockRegistry, block))) record.flags |= 8;
        }
        return new ArrayList<>(byName.values());
    }

    private static void collectBlockNames(FeatureValueCodec263.Value value, String key, Set<String> names) {
        switch (value.kind()) {
            case STRING:
                if (key == null || !(key.equals("type") || key.equals("predicate_type") || key.equals("tag")
                        || PLACED_HOLDER_FIELDS.contains(key))) {
                    names.add(value.stringValue());
                }
                return;
            case LIST:
                for (FeatureValueCodec263.Value child : value.listValue()) collectBlockNames(child, key, names);
                return;
            case MAP:
                for (Map.Entry<String, FeatureValueCodec263.Value> entry : value.mapValue().entrySet()) {
                    collectBlockNames(entry.getValue(), entry.getKey(), names);
                }
                return;
            default:
                return;
        }
    }

    private static boolean checkSequence(List<FeatureSorter.StepFeatureData> featuresPerStep) {
        boolean matches = true;
        for (FeatureSorter.StepFeatureData step : featuresPerStep) {
            List<PlacedFeature> features = step.features();
            for (int i = 0; i < features.size(); i++) {
                if (step.indexMapping().applyAsInt(features.get(i)) != i) {
                    matches = false;
                }
            }
        }
        return matches;
    }

    /**
     * Program closure walker. Named programs are keyed by (kind, registry name) and are never merged
     * with anything else; unnamed (inline) programs are deduplicated by (kind, canonical tree), so one
     * inline value reached through live objects and through a re-parsed value tree is stored once.
     */
    private static final class Collector {
        final Registry<PlacedFeature> placedRegistry;
        final Registry<Feature> featureRegistry;
        final DynamicOps<FeatureValueCodec263.Value> ops;
        final IdentityHashMap<PlacedFeature, Program> placedByObject = new IdentityHashMap<>();
        final IdentityHashMap<Feature, Program> configuredByObject = new IdentityHashMap<>();
        final Map<String, Program> namedPlaced = new HashMap<>();
        final Map<String, Program> namedConfigured = new HashMap<>();
        final Map<String, Program> inlinePlaced = new HashMap<>();
        final Map<String, Program> inlineConfigured = new HashMap<>();
        final List<Program> placedOrder = new ArrayList<>();
        final List<Program> configuredOrder = new ArrayList<>();
        final ArrayDeque<PlacedFeature> pendingPlaced = new ArrayDeque<>();
        final Set<PlacedFeature> queuedPlaced = Collections.newSetFromMap(new IdentityHashMap<>());
        /** Registered block state providers by name (WP6: inlined where a holder field names one). */
        Map<String, FeatureValueCodec263.Value> providers = Map.of();
        Registry<Block> blockRegistry;

        Collector(Registry<PlacedFeature> placedRegistry, Registry<Feature> featureRegistry,
                DynamicOps<FeatureValueCodec263.Value> ops) {
            this.placedRegistry = placedRegistry;
            this.featureRegistry = featureRegistry;
            this.ops = ops;
        }

        void queuePlaced(PlacedFeature feature) {
            if (!placedByObject.containsKey(feature) && queuedPlaced.add(feature)) pendingPlaced.addLast(feature);
        }

        void drain() {
            while (!pendingPlaced.isEmpty()) {
                PlacedFeature feature = pendingPlaced.removeFirst();
                queuedPlaced.remove(feature);
                if (placedByObject.containsKey(feature)) continue;
                FeatureValueCodec263.Value tree = FeatureValueCodec263.require(
                        PlacedFeature.DIRECT_CODEC.encodeStart(ops, feature));
                String json = FeatureValueCodec263.toJson(tree);
                String name = registryName(placedRegistry.getResourceKey(feature));
                Program existing = name != null ? namedPlaced.get(name) : inlinePlaced.get(json);
                if (existing != null) {
                    placedByObject.put(feature, existing);
                    continue;
                }
                Program program = new Program(0, name, feature, tree, json);
                if (name != null) namedPlaced.put(name, program); else inlinePlaced.put(json, program);
                placedByObject.put(feature, program);
                placedOrder.add(program);
                collectConfigured(feature);
            }
        }

        private void collectConfigured(PlacedFeature placed) {
            ArrayDeque<Feature> pending = new ArrayDeque<>();
            placed.getFeatures().forEach(holder -> pending.addLast(holder.value()));
            while (!pending.isEmpty()) {
                Feature feature = pending.removeFirst();
                if (configuredByObject.containsKey(feature)) {
                    continue;
                }
                FeatureValueCodec263.Value tree = normalizeWp6(FeatureValueCodec263.require(
                        Feature.DIRECT_CODEC.encodeStart(ops, feature)), null, providers, blockRegistry, 0);
                String json = FeatureValueCodec263.toJson(tree);
                String name = registryName(featureRegistry.getResourceKey(feature));
                Program existing = name != null ? namedConfigured.get(name) : inlineConfigured.get(json);
                if (existing != null) {
                    configuredByObject.put(feature, existing);
                    continue;
                }
                Program program = new Program(1, name, feature, tree, json);
                if (name != null) namedConfigured.put(name, program); else inlineConfigured.put(json, program);
                configuredOrder.add(program);
                configuredByObject.put(feature, program);
                collectNestedPlaced(tree, null);
                feature.getSubFeatures().forEach(holder -> pending.addLast(holder.value()));
            }
        }

        private void collectNestedPlaced(FeatureValueCodec263.Value value, String field) {
            switch (value.kind()) {
                case STRING:
                    if (field != null && PLACED_HOLDER_FIELDS.contains(field)) {
                        String name = value.stringValue();
                        if (name.startsWith("#")) {
                            Identifier id = Identifier.tryParse(name.substring(1));
                            if (id != null) {
                                TagKey<PlacedFeature> tag = TagKey.create(Registries.PLACED_FEATURE, id);
                                placedRegistry.get(tag).ifPresent(set -> set.stream()
                                        .forEach(holder -> queuePlaced(holder.value())));
                            }
                        } else {
                            Identifier id = Identifier.tryParse(name);
                            PlacedFeature nested = id == null ? null : placedRegistry.getValue(id);
                            if (nested != null) queuePlaced(nested);
                        }
                    }
                    return;
                case LIST:
                    for (FeatureValueCodec263.Value child : value.listValue()) {
                        collectNestedPlaced(child, field);
                    }
                    return;
                case MAP:
                    Map<String, FeatureValueCodec263.Value> map = value.mapValue();
                    if ("minecraft:weighted_random_selector".equals(stringValue(map.get("type")))) {
                        FeatureValueCodec263.Value weighted = map.get("features");
                        if (weighted != null && weighted.kind() == FeatureValueCodec263.Value.Kind.LIST) {
                            for (FeatureValueCodec263.Value entry : weighted.listValue()) {
                                if (entry.kind() != FeatureValueCodec263.Value.Kind.MAP) continue;
                                FeatureValueCodec263.Value data = entry.mapValue().get("data");
                                if (data != null) collectNestedPlaced(data, "feature");
                            }
                        }
                    }
                    if (map.containsKey("feature") && map.containsKey("placement")) {
                        PlacedFeature nested = PlacedFeature.DIRECT_CODEC.parse(ops, value)
                                .getOrThrow(message -> new IllegalArgumentException("nested placed feature: " + message));
                        queuePlaced(nested);
                        return;
                    }
                    for (Map.Entry<String, FeatureValueCodec263.Value> entry : map.entrySet()) {
                        collectNestedPlaced(entry.getValue(), entry.getKey());
                    }
                    return;
                default:
                    return;
            }
        }
    }

    /** JSON keys of {@code Holder<BlockStateProvider>} fields: a bare string there is a registry reference. */
    private static final Set<String> PROVIDER_HOLDER_FIELDS = Set.of(
            "to_place", "state_provider", "ground_state", "trunk_provider", "foliage_provider", "below_trunk_provider",
            "root_state_provider", "hanging_root_state_provider", "cap_provider", "stem_provider",
            "provider", "fallback", "then", "block_provider", "fluid", "barrier");

    /** Encodes every registered block state provider (the {@code worldgen/block_state_provider} registry) by name. */
    private static Map<String, FeatureValueCodec263.Value> loadProviders(RegistryAccess registries,
            DynamicOps<FeatureValueCodec263.Value> ops) {
        Map<String, FeatureValueCodec263.Value> out = new HashMap<>();
        Registry<net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider> registry =
                registries.lookupOrThrow(Registries.BLOCK_STATE_PROVIDER);
        for (Map.Entry<ResourceKey<net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider>,
                net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider> entry
                : registry.entrySet()) {
            out.put(entry.getKey().identifier().toString(), FeatureValueCodec263.require(
                    net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider.DIRECT_CODEC
                            .encodeStart(ops, entry.getValue())));
        }
        return out;
    }

    /**
     * WP6 normalisation of a configured feature tree: (1) a bare string in a {@code Holder<BlockStateProvider>}
     * field names a registered provider and is replaced by that provider's tree (evaluation depends on the value
     * only); (2) {@code random_block.blocks} given as a tag becomes the explicit list of block names in the live
     * tag order ({@code HolderSet.getRandomElement} picks by index into that order, which FTAG does not keep).
     */
    private static FeatureValueCodec263.Value normalizeWp6(FeatureValueCodec263.Value value, String key,
            Map<String, FeatureValueCodec263.Value> providers, Registry<Block> blockRegistry, int depth) {
        if (depth > 64) throw new IllegalStateException("feature tree nesting");
        switch (value.kind()) {
            case STRING:
                if (key != null && (PROVIDER_HOLDER_FIELDS.contains(key) || key.equals("rotated:state"))
                        && !value.stringValue().startsWith("#")) {
                    FeatureValueCodec263.Value provider = providers.get(value.stringValue());
                    if (provider != null) return normalizeWp6(provider, null, providers, blockRegistry, depth + 1);
                }
                return value;
            case LIST: {
                List<FeatureValueCodec263.Value> list = new ArrayList<>();
                for (FeatureValueCodec263.Value child : value.listValue()) {
                    list.add(normalizeWp6(child, key, providers, blockRegistry, depth + 1));
                }
                return FeatureValueCodec263.Value.list(list);
            }
            case MAP: {
                Map<String, FeatureValueCodec263.Value> map = new HashMap<>();
                boolean randomBlock = "minecraft:random_block".equals(stringValue(value.mapValue().get("type")));
                for (Map.Entry<String, FeatureValueCodec263.Value> entry : value.mapValue().entrySet()) {
                    FeatureValueCodec263.Value child = entry.getValue();
                    if (randomBlock && entry.getKey().equals("blocks")
                            && child.kind() == FeatureValueCodec263.Value.Kind.STRING
                            && child.stringValue().startsWith("#")) {
                        Identifier id = Identifier.tryParse(child.stringValue().substring(1));
                        var named = id == null ? java.util.Optional.<HolderSet.Named<Block>>empty()
                                : blockRegistry.get(TagKey.create(Registries.BLOCK, id));
                        if (named.isPresent()) {
                            List<FeatureValueCodec263.Value> names = new ArrayList<>();
                            named.get().stream().forEach(holder -> names.add(FeatureValueCodec263.Value.string(
                                    holder.unwrapKey().orElseThrow().identifier().toString())));
                            map.put(entry.getKey(), FeatureValueCodec263.Value.list(names));
                            continue;
                        }
                    }
                    // `state` is a provider holder only inside a `rotated` provider (a `would_survive` predicate has a block state)
                    String childKey = entry.getKey().equals("state") && "minecraft:rotated".equals(stringValue(value.mapValue().get("type")))
                            ? "rotated:state" : entry.getKey();
                    map.put(entry.getKey(), normalizeWp6(child, childKey, providers, blockRegistry, depth + 1));
                }
                return FeatureValueCodec263.Value.map(map);
            }
            default:
                return value;
        }
    }

    private static final Set<String> PLACED_HOLDER_FIELDS = Set.of(
            "default", "feature", "feature_false", "feature_true", "features", "ground_feature",
            "root_feature", "vegetation_feature");

    private static String stringValue(FeatureValueCodec263.Value value) {
        return value != null && value.kind() == FeatureValueCodec263.Value.Kind.STRING ? value.stringValue() : null;
    }

    private static String registryName(java.util.Optional<? extends ResourceKey<?>> key) {
        return key.map(value -> value.identifier().toString()).orElse(null);
    }

    private static Map<Block, Integer> blockIndices(Registry<Block> registry) {
        Map<Block, Integer> result = new IdentityHashMap<>();
        List<Block> blocks = sortedBlocks(registry);
        for (int i = 0; i < blocks.size(); i++) {
            result.put(blocks.get(i), i);
        }
        return result;
    }

    private static List<Block> sortedBlocks(Registry<Block> registry) {
        List<Block> blocks = new ArrayList<>();
        registry.stream().forEach(blocks::add);
        blocks.sort(Comparator.comparingInt(registry::getId));
        return blocks;
    }

    private static String blockName(Registry<Block> registry, Block block) {
        Identifier id = registry.getKey(block);
        if (id == null) {
            throw new IllegalStateException("block is missing a registry id: " + block.getClass().getName());
        }
        return id.toString();
    }

    private static int compareUtf8(String left, String right) {
        byte[] leftBytes = left.getBytes(StandardCharsets.UTF_8);
        byte[] rightBytes = right.getBytes(StandardCharsets.UTF_8);
        int common = Math.min(leftBytes.length, rightBytes.length);
        for (int i = 0; i < common; i++) {
            int byByte = Integer.compare(leftBytes[i] & 0xff, rightBytes[i] & 0xff);
            if (byByte != 0) return byByte;
        }
        return Integer.compare(leftBytes.length, rightBytes.length);
    }

    private static byte[] encodeBlocksFromCache(StaticBlockCache cache, FeatureValueCodec263.StringTable strings) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        int blockCount = cache.blocks.size();
        out.u32(blockCount);
        for (int b = 0; b < blockCount; b++) {
            out.u32(cache.blockRegIds[b]);
            out.u32(strings.index(cache.blockNames[b]));
            out.u32(strings.index(cache.blockSimpleNames[b]));
            List<PropertyLayout> properties = cache.layoutsByBlockIndex[b].properties;
            out.u32(properties.size());
            for (int i = 0; i < properties.size(); i++) {
                PropertyLayout property = properties.get(i);
                out.u32(strings.index(property.name));
                out.u32(property.values.size());
                for (int v = 0; v < property.values.size(); v++) {
                    out.u32(strings.index(property.values.get(v)));
                }
            }
        }
        int stateCount = cache.stateCount;
        out.u32(stateCount);
        Map<String, Integer> fluidStringIndices = new HashMap<>();
        for (int stateId = 0; stateId < stateCount; stateId++) {
            out.u32(stateId);
            out.u32(cache.stateBlockIndex[stateId]);
            out.i64(cache.stateFlags[stateId]);
            String fluidName = cache.stateFluidName[stateId];
            if (fluidName == null) {
                out.u32(NONE);
            } else {
                Integer fluidIndex = fluidStringIndices.get(fluidName);
                if (fluidIndex == null) {
                    fluidIndex = strings.index(fluidName);
                    fluidStringIndices.put(fluidName, fluidIndex);
                }
                out.u32(fluidIndex);
            }
            out.u8(cache.stateFluidAmount[stateId] & 0xff);
            int start = cache.stateOrdinalOffsets[stateId];
            int end = cache.stateOrdinalOffsets[stateId + 1];
            for (int i = start; i < end; i++) {
                out.u32(cache.stateOrdinals[i]);
            }
            out.u32(cache.stateSturdyMask[stateId]);
        }
        return out.toByteArray();
    }

    private static byte[] encodeBlocks(Registry<Block> blockRegistry, Registry<Fluid> fluidRegistry, List<Block> blocks,
            Map<Block, BlockLayout> layouts, Map<Block, Integer> blockIds, FeatureValueCodec263.StringTable strings,
            String mutation) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        boolean reverseProperties = mutating(mutation, "ir-prop-order");
        out.u32(blocks.size());
        for (Block block : blocks) {
            out.u32(blockRegistry.getId(block));
            out.u32(strings.index(blockName(blockRegistry, block)));
            out.u32(strings.index(block.getClass().getSimpleName()));
            List<PropertyLayout> properties = layouts.get(block).properties;
            out.u32(properties.size());
            for (int i = 0; i < properties.size(); i++) {
                PropertyLayout property = properties.get(reverseProperties ? properties.size() - 1 - i : i);
                out.u32(strings.index(property.name));
                out.u32(property.values.size());
                for (String value : property.values) {
                    out.u32(strings.index(value));
                }
            }
        }
        IdMapper<BlockState> stateRegistry = Block.BLOCK_STATE_REGISTRY;
        out.u32(stateRegistry.size());
        Map<Fluid, Integer> fluidStrings = new IdentityHashMap<>();
        for (int stateId = 0; stateId < stateRegistry.size(); stateId++) {
            BlockState state = stateRegistry.byId(stateId);
            if (state == null) {
                throw new IllegalStateException("missing global state at id " + stateId);
            }
            Block block = state.getBlock();
            Integer blockIndex = blockIds.get(block);
            if (blockIndex == null) {
                throw new IllegalStateException("state block is not in the live block registry: " + stateId);
            }
            long flags = 0;
            if (state.isAir()) flags |= 1L;
            if (state.canBeReplaced()) flags |= 1L << 1;
            if (state.isSolid()) flags |= 1L << 2;
            if (state.liquid()) flags |= 1L << 3;
            if (state.hasBlockEntity()) flags |= 1L << 4;
            if (state.isCollisionShapeFullBlock(EmptyBlockGetter.INSTANCE, BlockPos.ZERO)) flags |= 1L << 5;
            if (Block.isShapeFullBlock(state.getOcclusionShape())) flags |= 1L << 6;
            // WP6 additions (bits 7..15): default state, per-face full occlusion, solid render, collision UP face empty
            if (state == block.defaultBlockState()) flags |= 1L << 7;
            for (int face = 0; face < DIRECTIONS.length; face++) {
                if (Block.isShapeFullBlock(state.getFaceOcclusionShape(DIRECTIONS[face]))) flags |= 1L << (8 + face);
            }
            if (state.isSolidRender()) flags |= 1L << 14;
            if (state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO).getFaceShape(Direction.UP).isEmpty()) {
                flags |= 1L << 15;
            }
            // fork A additions (bits 48..54): snow layer support (collision shape UP face is full) and, per face, the
            // MultifaceBlock.canAttachTo test (the support shape or the collision shape has a full face on that side)
            if (Block.isFaceFull(state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO), Direction.UP)) {
                flags |= 1L << 48;
            }
            for (int face = 0; face < DIRECTIONS.length; face++) {
                if (Block.isFaceFull(state.getBlockSupportShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO), DIRECTIONS[face])
                        || Block.isFaceFull(state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO), DIRECTIONS[face])) {
                    flags |= 1L << (49 + face);
                }
            }
            if (stateId == 1 && mutating(mutation, "ir-state-flag")) flags ^= 1L << 2;
            out.u32(stateId);
            out.u32(blockIndex);
            out.i64(flags);
            FluidState fluid = state.getFluidState();
            if (fluid.isEmpty()) {
                out.u32(NONE);
            } else {
                Integer fluidIndex = fluidStrings.get(fluid.getType());
                if (fluidIndex == null) {
                    Identifier fluidName = fluidRegistry.getKey(fluid.getType());
                    fluidIndex = fluidName == null ? NONE : strings.index(fluidName.toString());
                    fluidStrings.put(fluid.getType(), fluidIndex);
                }
                out.u32(fluidIndex);
            }
            out.u8(fluid.isEmpty() ? 0 : fluid.getAmount());
            List<PropertyLayout> properties = layouts.get(block).properties;
            for (int i = 0; i < properties.size(); i++) {
                out.u32(properties.get(reverseProperties ? properties.size() - 1 - i : i).ordinal(state));
            }
            int sturdyMask = 0;
            int bit = 0;
            for (Direction direction : DIRECTIONS) {
                for (SupportType support : SUPPORT_TYPES) {
                    if (state.isFaceSturdy(EmptyBlockGetter.INSTANCE, BlockPos.ZERO, direction, support)) {
                        sturdyMask |= 1 << bit;
                    }
                    bit++;
                }
            }
            out.u32(sturdyMask);
        }
        return out.toByteArray();
    }

    private static Set<String> collectTagNames(List<Program> programs) {
        Set<String> tags = new TreeSet<>();
        for (Program program : programs) {
            collectTags(program.tree, null, tags);
        }
        return tags;
    }

    private static void collectTags(FeatureValueCodec263.Value value, String key, Set<String> tags) {
        switch (value.kind()) {
            case STRING:
                String text = value.stringValue();
                if (text.startsWith("#")) {
                    tags.add(normalizeTagName(text.substring(1)));
                } else if (key != null && key.toLowerCase(java.util.Locale.ROOT).contains("tag")
                        && Identifier.tryParse(text) != null) {
                    tags.add(normalizeTagName(text));
                }
                break;
            case LIST:
                for (FeatureValueCodec263.Value child : value.listValue()) {
                    collectTags(child, key, tags);
                }
                break;
            case MAP:
                for (Map.Entry<String, FeatureValueCodec263.Value> entry : value.mapValue().entrySet()) {
                    // block state property values (`stage: "0"`) are never tag names
                    if (entry.getKey().equals("properties")) continue;
                    collectTags(entry.getValue(), entry.getKey(), tags);
                }
                break;
            default:
                break;
        }
    }

    private static String normalizeTagName(String name) {
        return name.startsWith("#") ? name.substring(1) : name;
    }

    private static byte[] encodeTags(Registry<Block> blockRegistry, List<Block> blocks, Map<Block, Integer> blockIds,
            Set<String> tagNames, FeatureValueCodec263.StringTable strings, List<String> unbound, String mutation) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        out.u32(tagNames.size());
        for (String tagName : tagNames) {
            Identifier id = Identifier.tryParse(tagName);
            if (id == null) {
                unbound.add(tagName);
                out.u32(strings.index(tagName));
                out.u32(1);
                out.u32(NONE);
                continue;
            }
            TagKey<Block> key = TagKey.create(Registries.BLOCK, id);
            boolean bound = blockRegistry.get(key).isPresent();
            if (!bound) {
                unbound.add(tagName);
            }
            List<Integer> members = new ArrayList<>();
            if (bound) {
                for (Block block : blocks) {
                    Identifier blockKey = blockRegistry.getKey(block);
                    Holder.Reference<Block> holder = blockKey == null ? null : blockRegistry.get(blockKey).orElse(null);
                    if (holder != null && holder.is(key)) {
                        members.add(blockIds.get(block));
                    }
                }
            }
            out.u32(strings.index(tagName));
            if (!bound) {
                out.u32(1);
                out.u32(NONE);
            } else if (mutating(mutation, "ir-tag-drop") && tagName.equals("minecraft:logs") && !members.isEmpty()) {
                out.u32(members.size() - 1);
                for (int i = 0; i < members.size() - 1; i++) out.u32(members.get(i));
            } else {
                out.u32(members.size());
                for (int member : members) out.u32(member);
            }
        }
        Collections.sort(unbound);
        return out.toByteArray();
    }

    private static byte[] encodeBiomes(ChunkGenerator generator, Registry<Biome> biomeRegistry, List<Holder<Biome>> biomes,
            List<FeatureSorter.StepFeatureData> featuresPerStep,
            List<Program> placedPrograms, FeatureValueCodec263.StringTable strings,
            DynamicOps<FeatureValueCodec263.Value> ops, String mutation) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        out.u32(biomes.size());
        for (int biomeIndex = 0; biomeIndex < biomes.size(); biomeIndex++) {
            Holder<Biome> holder = biomes.get(biomeIndex);
            Biome biome = holder.value();
            BiomeGenerationSettings settings = generator.getBiomeGenerationSettings(holder);
            ResourceKey<Biome> key = biomeRegistry.getResourceKey(biome).orElse(null);
            String name = key == null ? holder.getRegisteredNameIfPresent().orElseThrow() : key.identifier().toString();
            out.u32(biomeRegistry.getId(biome) + (biomeIndex == biomes.size() - 1 && mutating(mutation, "ir-biome-id-off") ? 1 : 0));
            out.u32(strings.index(name));
            FeatureValueCodec263.Value biomeTree = FeatureValueCodec263.require(
                    Biome.DIRECT_CODEC.encodeStart(ops, biome));
            FeatureValueCodec263.Value modifier = biomeTree.mapValue().get("temperature_modifier");
            FeatureValueCodec263.Value downfall = biomeTree.mapValue().get("downfall");
            int flags = (biome.hasPrecipitation() ? 1 : 0) | (isFrozenModifier(modifier) ? 2 : 0);
            out.u8(flags);
            out.f32(biome.getBaseTemperature());
            out.f32(asFloat(downfall, "downfall"));
            out.u32(featuresPerStep.size());
            List<HolderSet<PlacedFeature>> biomeSteps = settings.features();
            for (int step = 0; step < featuresPerStep.size(); step++) {
                List<Integer> indices = new ArrayList<>();
                if (step < biomeSteps.size()) {
                    for (Holder<PlacedFeature> placed : biomeSteps.get(step).stream().toList()) {
                        int index = featuresPerStep.get(step).indexMapping().applyAsInt(placed.value());
                        if (index < 0 || index >= featuresPerStep.get(step).features().size()) {
                            throw new IllegalStateException("biome sequence index is out of range at step " + step);
                        }
                        indices.add(index);
                    }
                }
                out.u32(indices.size());
                for (int index : indices) out.u32(index);
            }
            byte[] bits = new byte[(placedPrograms.size() + 7) >>> 3];
            for (int i = 0; i < placedPrograms.size(); i++) {
                PlacedFeature placed = (PlacedFeature) placedPrograms.get(i).object;
                boolean has = settings.hasFeature(placed);
                if (biomeIndex == 0 && i == 0 && mutating(mutation, "ir-hasfeature-flip")) has = !has;
                if (has) {
                    bits[i >>> 3] |= (byte) (1 << (i & 7));
                }
            }
            out.u32(bits.length);
            out.bytes(bits);
        }
        return out.toByteArray();
    }

    private static boolean isFrozenModifier(FeatureValueCodec263.Value modifier) {
        return modifier != null && modifier.kind() == FeatureValueCodec263.Value.Kind.STRING
                && "frozen".equals(modifier.stringValue());
    }

    private static float asFloat(FeatureValueCodec263.Value value, String field) {
        if (value != null && value.kind() == FeatureValueCodec263.Value.Kind.F32) return value.floatValue();
        if (value != null && value.kind() == FeatureValueCodec263.Value.Kind.F64) return (float) value.doubleValue();
        throw new IllegalStateException("biome codec did not encode " + field + " as a floating-point value");
    }

    private static byte[] encodeSequence(List<FeatureSorter.StepFeatureData> featuresPerStep,
            Map<PlacedFeature, Integer> placedIds, boolean sequenceMatches, String mutation) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        out.u32(featuresPerStep.size());
        for (int step = 0; step < featuresPerStep.size(); step++) {
            List<PlacedFeature> features = featuresPerStep.get(step).features();
            out.u32(features.size());
            for (int index = 0; index < features.size(); index++) {
                int source = index;
                if (step == 9 && features.size() > 1 && mutating(mutation, "ir-seq-swap") && index < 2) {
                    source = 1 - index;
                }
                if (step < FROM_STEP) {
                    out.u32(NONE);
                } else {
                    Integer id = placedIds.get(features.get(source));
                    if (id == null) {
                        throw new IllegalStateException("featuresPerStep entry is absent from FPRG at step " + step);
                    }
                    out.u32(id);
                }
            }
        }
        if (!sequenceMatches) {
            throw new IllegalStateException("FeatureSorter indexMapping does not match its memoized feature order");
        }
        return out.toByteArray();
    }

    private static byte[] encodePrograms(List<Program> programs, FeatureValueCodec263.StringTable strings,
            String mutation) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        out.u32(programs.size());
        boolean widen = mutating(mutation, "ir-float-as-double");
        boolean omit = mutating(mutation, "ir-defaults-omit");
        for (Program program : programs) {
            out.u8(program.kind);
            out.u32(program.name == null ? NONE : strings.index(program.name));
            FeatureValueCodec263.Value tree = program.tree;
            if (widen && program.name != null) {
                FeatureValueCodec263.Value widened = widenFirstFloat(tree);
                if (widened != null) {
                    tree = widened;
                    widen = false;
                }
            }
            if (omit && program.kind == 1 && program.name != null && tree.kind() == FeatureValueCodec263.Value.Kind.MAP
                    && tree.mapValue().containsKey("ignore_vines")) {
                // an optional field with a codec default (false) that the baker emitted: drop it from the image
                Map<String, FeatureValueCodec263.Value> copy = new java.util.TreeMap<>(tree.mapValue());
                copy.remove("ignore_vines");
                tree = FeatureValueCodec263.Value.map(copy);
                omit = false;
            }
            FeatureValueCodec263.writeValue(out, tree, strings);
        }
        return out.toByteArray();
    }

    /** Returns a copy of {@code value} whose first F32 is widened to F64, or null when there is none. */
    private static FeatureValueCodec263.Value widenFirstFloat(FeatureValueCodec263.Value value) {
        switch (value.kind()) {
            case F32:
                return FeatureValueCodec263.Value.f64(value.floatValue());
            case LIST: {
                List<FeatureValueCodec263.Value> children = new ArrayList<>(value.listValue());
                for (int i = 0; i < children.size(); i++) {
                    FeatureValueCodec263.Value changed = widenFirstFloat(children.get(i));
                    if (changed != null) {
                        children.set(i, changed);
                        return FeatureValueCodec263.Value.list(children);
                    }
                }
                return null;
            }
            case MAP: {
                Map<String, FeatureValueCodec263.Value> copy = new java.util.TreeMap<>(value.mapValue());
                for (Map.Entry<String, FeatureValueCodec263.Value> entry : copy.entrySet()) {
                    FeatureValueCodec263.Value changed = widenFirstFloat(entry.getValue());
                    if (changed != null) {
                        entry.setValue(changed);
                        return FeatureValueCodec263.Value.map(copy);
                    }
                }
                return null;
            }
            default:
                return null;
        }
    }

    private static byte[] encodeStrings(FeatureValueCodec263.StringTable strings) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        strings.writeTo(out);
        return out.toByteArray();
    }

    private static byte[] encodeContainer(int semanticsCode, List<Section> sections, List<Program> programs,
            int biomeCount, int stateCount, int tagCount, List<TypeName> types, List<BehaviourClass> behaviourClasses,
            FeatureValueCodec263.StringTable strings) {
        Section emptyMeta = new Section("FMET", encodeMeta(FROM_STEP, programs, biomeCount, stateCount, tagCount,
                types, behaviourClasses, strings));
        List<Section> all = new ArrayList<>(sections);
        all.add(emptyMeta);
        int totalLength = 16;
        for (Section section : all) totalLength += 8 + section.body.length;
        byte[] header = header(semanticsCode, all.size(), totalLength);
        byte[] provisional = concat(header, encodeSections(all));
        byte[] digest;
        try {
            digest = MessageDigest.getInstance("SHA-256").digest(provisional);
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException("SHA-256 is unavailable", e);
        }
        Section meta = new Section("FMET", encodeMeta(FROM_STEP, programs, biomeCount, stateCount, tagCount,
                types, behaviourClasses, strings, digest));
        all.set(all.size() - 1, meta);
        return concat(header, encodeSections(all));
    }

    private static byte[] encodeMeta(int fromStep, List<Program> programs, int biomeCount, int stateCount, int tagCount,
            List<TypeName> types, List<BehaviourClass> behaviours, FeatureValueCodec263.StringTable strings) {
        return encodeMeta(fromStep, programs, biomeCount, stateCount, tagCount, types, behaviours, strings, new byte[32]);
    }

    private static byte[] encodeMeta(int fromStep, List<Program> programs, int biomeCount, int stateCount, int tagCount,
            List<TypeName> types, List<BehaviourClass> behaviours, FeatureValueCodec263.StringTable strings, byte[] digest) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        out.u32(fromStep);
        int placed = 0;
        int configured = 0;
        for (Program program : programs) {
            if (program.kind == 0) placed++; else configured++;
        }
        out.u32(placed);
        out.u32(configured);
        out.u32(biomeCount);
        out.u32(stateCount);
        out.u32(tagCount);
        out.u32(types.size());
        for (TypeName type : types) {
            out.u8(type.kind);
            out.u32(strings.index(type.name));
        }
        out.u32(behaviours.size());
        for (BehaviourClass behaviour : behaviours) {
            out.u32(strings.index(behaviour.name));
            out.u8(behaviour.flags);
        }
        out.bytes(digest);
        return out.toByteArray();
    }

    private static byte[] header(int semanticsCode, int sectionCount, int totalLength) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        out.u32(0x52494647); // GFIR in little-endian bytes.
        out.u16(VERSION);
        out.u8(semanticsCode);
        out.u8(0);
        out.u32(sectionCount);
        out.u32(totalLength);
        return out.toByteArray();
    }

    private static byte[] encodeSections(List<Section> sections) {
        FeatureValueCodec263.Writer out = new FeatureValueCodec263.Writer();
        for (Section section : sections) {
            out.u32(tag(section.name));
            out.u32(section.body.length);
            out.bytes(section.body);
        }
        return out.toByteArray();
    }

    private static int tag(String text) {
        return (text.charAt(0) & 0xff)
                | ((text.charAt(1) & 0xff) << 8)
                | ((text.charAt(2) & 0xff) << 16)
                | ((text.charAt(3) & 0xff) << 24);
    }

    private static byte[] concat(byte[] first, byte[] second) {
        byte[] result = Arrays.copyOf(first, first.length + second.length);
        System.arraycopy(second, 0, result, first.length, second.length);
        return result;
    }

    private static int checkRoundTrip(List<Program> programs, DynamicOps<FeatureValueCodec263.Value> ops) {
        int mismatches = 0;
        for (Program program : programs) {
            try {
                FeatureValueCodec263.Value reencoded;
                if (program.kind == 0) {
                    PlacedFeature placed = PlacedFeature.DIRECT_CODEC.parse(ops, program.tree)
                            .getOrThrow(message -> new IllegalArgumentException("placed feature decode: " + message));
                    reencoded = FeatureValueCodec263.require(PlacedFeature.DIRECT_CODEC.encodeStart(ops, placed));
                } else {
                    Feature feature = Feature.DIRECT_CODEC.parse(ops, program.tree)
                            .getOrThrow(message -> new IllegalArgumentException("configured feature decode: " + message));
                    reencoded = FeatureValueCodec263.require(Feature.DIRECT_CODEC.encodeStart(ops, feature));
                }
                if (!program.tree.equals(reencoded)) {
                    mismatches++;
                    System.out.println("FEATURES_BAKE_CODEC_MISMATCH kind=" + program.kind + " name=" + program.name);
                }
            } catch (RuntimeException error) {
                mismatches++;
                System.out.println("FEATURES_BAKE_CODEC_ERROR kind=" + program.kind + " name=" + program.name
                        + " detail=" + error.getMessage());
            }
        }
        return mismatches;
    }

    private static List<TypeName> collectTypes(List<Program> programs) {
        Set<TypeName> types = new TreeSet<>();
        for (Program program : programs) {
            collectTypes(program.tree, program.kind == 0 ? 1 : 0, types);
        }
        return new ArrayList<>(types);
    }

    private static void collectTypes(FeatureValueCodec263.Value value, int defaultKind, Set<TypeName> types) {
        if (value.kind() == FeatureValueCodec263.Value.Kind.LIST) {
            for (FeatureValueCodec263.Value child : value.listValue()) collectTypes(child, defaultKind, types);
        } else if (value.kind() == FeatureValueCodec263.Value.Kind.MAP) {
            for (Map.Entry<String, FeatureValueCodec263.Value> entry : value.mapValue().entrySet()) {
                String key = entry.getKey();
                FeatureValueCodec263.Value child = entry.getValue();
                if (key.equals("properties")) continue; // block state property values are not type names
                if (child.kind() == FeatureValueCodec263.Value.Kind.STRING) {
                    String name = child.stringValue();
                    if ("type".equals(key)) types.add(new TypeName(defaultKind, name));
                    else if ("predicate_type".equals(key)) types.add(new TypeName(8, name));
                }
                collectTypes(child, childKind(key, defaultKind), types);
            }
        }
    }

    private static int childKind(String field, int currentKind) {
        String key = field.toLowerCase(java.util.Locale.ROOT);
        if (key.contains("predicate") || key.equals("allowed_search_condition")
                || key.equals("allowed_placement") || key.equals("allowed_tree_position")
                || key.equals("can_place_feature") || key.equals("can_place_on")
                || key.equals("can_replace") || key.equals("can_replace_with_air_or_fluid")
                || key.equals("can_replace_with_barrier") || key.equals("continue_through")
                || key.equals("if_true") || key.equals("match") || key.equals("project_through")
                || key.equals("replaceable_blocks") || key.equals("target")
                || key.equals("target_condition")) return 2;
        if (key.equals("placement") || key.endsWith("_placement")) return 1;
        if (isProviderField(key)) return 3;
        if (key.contains("placer")) return 4;
        if (key.contains("decorator")) return 5;
        if (key.equals("minimum_size")) return 6;
        if (key.equals("feature") || key.equals("features") || key.equals("sub_feature")) return 0;
        return currentKind;
    }

    private static boolean isProviderField(String key) {
        if (key.contains("provider") || key.equals("to_place") || key.equals("block") || key.equals("state")) {
            return true;
        }
        switch (key) {
            case "bend_length":
            case "branch_amount":
            case "branch_count":
            case "branch_end_offset_from_top":
            case "branch_horizontal_length":
            case "column_radius":
            case "column_reach":
            case "count":
            case "crown_height":
            case "data":
            case "density":
            case "depth":
            case "extra_branch_length":
            case "extra_branch_steps":
            case "height":
            case "height_scale":
            case "log_length":
            case "offset":
            case "outer_wall_distance":
            case "radius":
            case "rim_size":
            case "size":
            case "source":
            case "speleothem_block_layer_thickness":
            case "stalactite_bluntness":
            case "stalagmite_bluntness":
            case "trunk_height":
            case "trunk_offset_y":
            case "values":
            case "wetness":
            case "wind_speed":
            case "x":
            case "xz_offset":
            case "xz_radius":
            case "xz_size":
            case "y":
            case "y_offset":
            case "y_size":
            case "z":
                return true;
            default:
                return false;
        }
    }

    private static String canonicalJson(List<Program> programs, List<TypeName> types, List<String> unboundTags,
            int mismatches, boolean sequenceMatches) {
        StringBuilder out = new StringBuilder(32_768);
        out.append("{\"programs\":[");
        for (int i = 0; i < programs.size(); i++) {
            if (i != 0) out.append(',');
            Program program = programs.get(i);
            out.append("{\"kind\":").append(program.kind).append(",\"name\":");
            appendJsonString(out, program.name);
            out.append(",\"value\":").append(FeatureValueCodec263.toJson(program.tree)).append('}');
        }
        out.append("],\"types\":[");
        for (int i = 0; i < types.size(); i++) {
            if (i != 0) out.append(',');
            out.append("{\"kind\":").append(types.get(i).kind).append(",\"name\":");
            appendJsonString(out, types.get(i).name);
            out.append('}');
        }
        out.append("],\"unboundTags\":[");
        for (int i = 0; i < unboundTags.size(); i++) {
            if (i != 0) out.append(',');
            appendJsonString(out, unboundTags.get(i));
        }
        return out.append("],\"codecRoundTripMismatches\":").append(mismatches)
                .append(",\"sequenceMatches\":").append(sequenceMatches).append('}').toString();
    }

    private static void appendJsonString(StringBuilder out, String value) {
        if (value == null) {
            out.append("null");
            return;
        }
        out.append('"');
        for (int i = 0; i < value.length(); i++) {
            char c = value.charAt(i);
            switch (c) {
                case '"': out.append("\\\""); break;
                case '\\': out.append("\\\\"); break;
                case '\n': out.append("\\n"); break;
                case '\r': out.append("\\r"); break;
                case '\t': out.append("\\t"); break;
                default:
                    if (c < 0x20) out.append("\\u00").append(Character.forDigit(c >> 4, 16)).append(Character.forDigit(c & 15, 16)); else out.append(c);
            }
        }
        out.append('"');
    }

    private static String report(List<Program> programs, List<Program> placed, List<Program> configured,
            int biomes, int states, int tags, int bytes, List<TypeName> types, List<String> unbound,
            int mismatches, boolean sequenceMatches, List<String> unresolved, List<String> misclassified,
            List<BehaviourClass> behaviours) {
        int relevant = 0;
        int overriding = 0;
        int unknownClasses = 0;
        for (BehaviourClass behaviour : behaviours) {
            if (behaviour.overrides()) overriding++;
            if (behaviour.closureRelevant()) relevant++;
            if ((behaviour.flags & 4) != 0) unknownClasses++;
        }
        StringBuilder out = new StringBuilder();
        out.append("format=GFIR v1\n")
                .append("placed=").append(placed.size()).append('\n')
                .append("configured=").append(configured.size()).append('\n')
                .append("programs=").append(programs.size()).append('\n')
                .append("biomes=").append(biomes).append('\n')
                .append("states=").append(states).append('\n')
                .append("tags=").append(tags).append('\n')
                .append("imageBytes=").append(bytes).append('\n')
                .append("sequenceMatches=").append(sequenceMatches).append('\n')
                .append("codecRoundTripMismatches=").append(mismatches).append('\n')
                .append("unboundTags=").append(unbound).append('\n')
                .append("unresolvedReferences=").append(unresolved).append('\n')
                .append("misclassifiedTypes=").append(misclassified).append('\n')
                .append("behaviourClasses=").append(behaviours.size()).append('\n')
                .append("behaviourOverriding=").append(overriding).append('\n')
                .append("behaviourUnknown=").append(unknownClasses).append('\n')
                .append("behaviourClosure=").append(relevant).append('\n')
                .append("closureTypes=").append(types).append('\n');
        return out.toString();
    }
}
