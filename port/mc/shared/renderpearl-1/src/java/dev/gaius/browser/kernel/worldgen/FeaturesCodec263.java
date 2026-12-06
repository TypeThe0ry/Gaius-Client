package dev.gaius.browser.kernel.worldgen;

import dev.gaius.browser.kernel.mesh.MeshKernelAccess;
import dev.gaius.browser.kernel.worldgen.FeaturesBuf263.R;
import dev.gaius.browser.kernel.worldgen.FeaturesBuf263.W;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.function.Supplier;
import java.util.stream.LongStream;
import it.unimi.dsi.fastutil.shorts.ShortArrayList;
import it.unimi.dsi.fastutil.shorts.ShortList;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.IdMap;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.level.GenerationChunkHolder;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.util.RandomSource;
import net.minecraft.util.StaticCache2D;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.ai.village.poi.PoiTypes;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.EntityBlock;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.GlobalPalette;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.PalettedContainer;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.chunk.PalettedContainerRO;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.Strategy;
import net.minecraft.world.level.chunk.UpgradeData;
import net.minecraft.world.level.chunk.status.ChunkPyramid;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.chunk.status.ChunkStep;
import net.minecraft.world.level.chunk.status.ChunkType;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.levelgen.PositionalRandomFactory;
import net.minecraft.world.level.levelgen.WorldgenRandom;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.ticks.ProtoChunkTicks;
import net.minecraft.world.ticks.SavedTick;
import net.minecraft.world.ticks.TickPriority;

/**
 * The data path of the FEATURES kernel handoff (WP10 prototype): snapshot encode (real region to bytes), snapshot decode
 * (bytes to a scratch 3x3 world: nine proto chunks and a {@link WorldGenRegion} over them), diff encode (scratch world
 * after the suffix to bytes) and diff install (bytes into the real chunks). Nothing here runs feature code; the compute
 * between decode and diff encode is the kernel's ({@link FeaturesFakeKernel263}: vanilla code, a Rust kernel later).
 *
 * <p>Snapshot {@code FSN1} (little endian, varints are LEB128): header {@code magic i32, version u8, cx i32, cz i32,
 * minSectionY i32, sections u8, seed i64, gameTime i64, subTickCount i64, seaLevel i32, flags u8}; then nine chunk
 * records in z-major order (dz -1..1, dx -1..1): {@code status u8, heightmapMask u8, per set bit (type ordinal order)
 * raw long[] (vi count, longs)}, per section the block container and the biome container
 * ({@code vi paletteSize, vi globalId*, u8 bits (0 = single value), vi longCount, longs}), the block entities
 * ({@code vi n; x y z i32, kind u8 (0 pending NBT, 1 object), vi len, NBT bytes}), the existing block and fluid ticks
 * ({@code vi n; vi typeId, x y z i32, delay i32, priority u8}; the kernel needs them for the position de-duplication).
 *
 * <p>Snapshot version 2 inserts the validated structure phase record after flags. It captures ordered references
 * (owner chunk, registered structure ID, start bounds and piece bounds) for the center's step-7 starts, whose
 * placement completed in Java before the snapshot. The ordered claims are followed by {@code SRB1 i32, vi n}
 * and the complete independently collected center-reference set of start records from the owning chunks.
 * Each claim must match exactly one owner record, including all piece bounds and their order. Version 2 ends
 * with the SHA-256 of all preceding frame bytes; a valid digest does not substitute for this binding.
 *
 * <p>Snapshot version 3 puts the post-prefix xoroshiro engine state ({@code lo i64, hi i64}) and a
 * {@code hasStructurePhase u8} byte after flags. When present, the structure phase has exactly the v2 layout.
 * Like v2, the payload ends with its SHA-256 digest. Unconsumed streams use v1 or the bound v2 structure layout.
 *
 * <p>Diff {@code FDF1}: header {@code magic, version, cx, cz, stats}; per chunk (same order): changed sections
 * ({@code vi n; vi sectionIndex, mode u8 (0 voxel list: vi n, (u16 voxelIndex, vi stateId)*; 1 whole container)}),
 * heightmaps ({@code mask u8, per set bit raw long[]}, after-state of every map that changed or appeared), block entity
 * operations in call order ({@code vi n; op u8 (0 setNbt, 1 setEntity, 2 remove), x y z, [vi len, NBT]}), post-processing
 * marks (positions), new block ticks, new fluid ticks ({@code vi n; vi typeId, x y z, priority u8}), and finally the
 * ordered POI log ({@code vi n; x y z i32, vi oldStateId, vi newStateId}).
 */
public final class FeaturesCodec263 {
    private FeaturesCodec263() {
    }

    public static final int SNAP_MAGIC = 0x314e5346; // "FSN1"
    public static final int DIFF_MAGIC = 0x31464446; // "FDF1"
    public static final int VERSION = 1;
    static final int STRUCTURE_PHASE_VERSION = 2;
    static final int REGION_RANDOM_VERSION = 3;
    static final int REGION_RANDOM_PHASE_OFFSET = 47 + 2 * Long.BYTES;

    /** Mutation name selected by GAIUS_FEATURES_MUTANT; null in ordinary runs. */
    static final String MUTATE = FeaturesMutations263.active();

    static boolean mutate(String name) {
        return MUTATE != null && MUTATE.equals(name);
    }

    // ------------------------------------------------------------------ containers

    private static final boolean DIRECT = !"pack".equals(System.getProperty("gaius.features.encode"));
    private static Strategy<?> blocksStrategy;
    public static long fastFallbacks;
    public static long fastContainers;

    /** Uses the existing shape-checked container accessors; unpatched JVM containers use pack(). */
    @SuppressWarnings("unchecked")
    private static <T> boolean writeDirect(W w, PalettedContainerRO<T> container, Strategy<T> strategy) {
        if (w == null || strategy == null || !(container instanceof MeshKernelAccess.Paletted access)) {
            return false;
        }
        net.minecraft.world.level.chunk.Palette<T> palette =
                (net.minecraft.world.level.chunk.Palette<T>) access.gaius$palette();
        net.minecraft.util.BitStorage storage = access.gaius$storage();
        if (palette == null || storage == null || palette instanceof GlobalPalette<?>) {
            return false;
        }
        int n = palette.getSize();
        if (n <= 0 || n > strategy.entryCount() || storage.getSize() != strategy.entryCount()) {
            return false;
        }
        // the frame is read back by PalettedContainer.unpack, which insists on the storage width of its own
        // configuration for this palette size (blocks: at least 4 bits; biomes: ceil(log2 n)); a container that
        // grew, shrank or was built another way goes through pack() instead
        int expected = n <= 1 ? 0 : Math.max(strategy == blocksStrategy ? 4 : 1, 32 - Integer.numberOfLeadingZeros(n - 1));
        int have = n == 1 ? 0 : storage.getBits();
        if (have != expected) {
            return false;
        }
        IdMap<T> ids = strategy.globalMap();
        if (ids == null) {
            return false;
        }
        int[] paletteIds = new int[n];
        for (int i = 0; i < n; i++) {
            T value = palette.valueFor(i);
            if (value == null) {
                return false;
            }
            int id = ids.getId(value);
            if (id < 0) {
                return false;
            }
            paletteIds[i] = id;
        }
        long[] raw = n == 1 ? null : storage.getRaw();
        if (n != 1 && (raw == null || have <= 0 || raw.length != (strategy.entryCount() + 64 / have - 1) / (64 / have))) {
            return false;
        }
        w.vi(n);
        for (int id : paletteIds) {
            w.vi(id);
        }
        if (n == 1) {
            w.u8(0);
        } else {
            if (raw == null) {
                throw new IllegalStateException("missing handoff container storage");
            }
            w.u8(have);
            w.vi(raw.length);
            for (long v : raw) {
                w.i64(v);
            }
        }
        return true;
    }

    static <T> void writeContainer(W w, PalettedContainerRO<T> container, Strategy<T> strategy) {
        if (w == null || container == null || strategy == null) {
            throw new IllegalArgumentException("missing handoff container input");
        }
        IdMap<T> ids = strategy.globalMap();
        if (ids == null) {
            throw new IllegalStateException("missing handoff container registry");
        }
        int mark = w.size();
        try {
            if (DIRECT && container instanceof PalettedContainer<T>) {
                if (writeDirect(w, container, strategy)) {
                    fastContainers++;
                    return;
                }
                fastFallbacks++;
                w.truncate(mark);
            }
            PalettedContainerRO.PackedData<T> packed = container.pack(strategy);
            if (packed == null) {
                throw new IllegalStateException("missing packed handoff container");
            }
            List<T> palette = packed.paletteEntries();
            if (palette == null || palette.isEmpty()) {
                throw new IllegalStateException("missing packed handoff palette");
            }
            w.vi(palette.size());
            for (int i = 0; i < palette.size(); i++) {
                T value = palette.get(i);
                if (value == null) {
                    throw new IllegalStateException("missing packed handoff palette value");
                }
                w.vi(ids.getId(value));
            }
            Optional<LongStream> storage = packed.storage();
            if (storage == null) {
                throw new IllegalStateException("missing packed handoff storage");
            }
            if (storage.isPresent()) {
                long[] raw = storage.get().toArray();
                if (raw == null) {
                    throw new IllegalStateException("missing packed handoff storage words");
                }
                w.u8(packed.bitsPerEntry());
                w.vi(raw.length);
                for (long v : raw) {
                    w.i64(v);
                }
            } else {
                w.u8(0);
            }
        } catch (RuntimeException failure) {
            w.truncate(mark);
            throw failure;
        }
    }

    static <T> PalettedContainer<T> readContainer(R r, Strategy<T> strategy) {
        int n = r.vi();
        if (n <= 0 || n > 4096) {
            throw new IllegalStateException("bad palette size " + n);
        }
        IdMap<T> ids = strategy.globalMap();
        List<T> palette = new ArrayList<>(n);
        for (int i = 0; i < n; i++) {
            palette.add(ids.byIdOrThrow(r.vi()));
        }
        int bits = r.u8();
        if (bits > 32) {
            throw new IllegalStateException("bad container bits " + bits);
        }
        Optional<LongStream> storage = Optional.empty();
        if (bits != 0) {
            int count = r.vi();
            if (count <= 0 || count > 4096) {
                throw new IllegalStateException("bad container storage size " + count);
            }
            long[] raw = new long[count];
            for (int i = 0; i < count; i++) {
                raw[i] = r.i64();
            }
            storage = Optional.of(LongStream.of(raw));
        }
        return PalettedContainer.unpack(strategy, new PalettedContainerRO.PackedData<>(palette, storage,
                bits == 0 ? PalettedContainerRO.PackedData.UNKNOWN_BITS_PER_ENTRY : bits))
                .getOrThrow(message -> new IllegalStateException("handoff container: " + message));
    }

    /** Skips one container record; returns the end position. */
    static int skipContainer(R r) {
        int n = r.vi();
        if (n <= 0 || n > 4096) {
            throw new IllegalStateException("bad palette size " + n);
        }
        for (int i = 0; i < n; i++) {
            r.vi();
        }
        int bits = r.u8();
        if (bits > 32) {
            throw new IllegalStateException("bad container bits " + bits);
        }
        if (bits != 0) {
            int count = r.vi();
            if (count <= 0 || count > 4096) {
                throw new IllegalStateException("bad container storage size " + count);
            }
            r.skip(Math.multiplyExact(count, 8));
        }
        return r.pos();
    }

    // ------------------------------------------------------------------ NBT helpers

    static byte[] nbtBytes(CompoundTag tag) {
        try {
            ByteArrayOutputStream out = new ByteArrayOutputStream(256);
            NbtIo.write(tag, new DataOutputStream(out));
            return out.toByteArray();
        } catch (IOException e) {
            throw new IllegalStateException(e);
        }
    }

    static CompoundTag nbtFrom(byte[] bytes) {
        try {
            return NbtIo.read(new DataInputStream(new ByteArrayInputStream(bytes)), NbtAccounter.unlimitedHeap());
        } catch (IOException e) {
            throw new IllegalStateException(e);
        }
    }

    // ------------------------------------------------------------------ scratch world

    /** Worldgen-only chunk that logs the mutations the diff has to carry in call order. */
    public static final class ScratchChunk extends ProtoChunk {
        /** Block entity operation log: {@code {op, x, y, z}} plus the NBT of op 0. */
        final List<Object[]> beOps = new ArrayList<>();
        final List<BlockPos> postMarks = new ArrayList<>();
        int entityAdds;
        boolean armed;

        ScratchChunk(ChunkPos pos, LevelChunkSection[] sections, ProtoChunkTicks<Block> blockTicks,
                ProtoChunkTicks<Fluid> fluidTicks, ServerLevel level) {
            super(pos, UpgradeData.EMPTY, sections, blockTicks, fluidTicks, level, level.palettedContainerFactory(), null);
        }

        @Override
        public void setBlockEntity(BlockEntity entity) {
            super.setBlockEntity(entity);
            if (armed) {
                BlockPos p = entity.getBlockPos();
                beOps.add(new Object[] {1, p.immutable(), null});
            }
        }

        @Override
        public void removeBlockEntity(BlockPos pos) {
            super.removeBlockEntity(pos);
            if (armed) {
                beOps.add(new Object[] {2, pos.immutable(), null});
            }
        }

        @Override
        public void setBlockEntityNbt(CompoundTag tag) {
            super.setBlockEntityNbt(tag);
            if (armed) {
                beOps.add(new Object[] {0, BlockEntity.getPosFromTag(getPos(), tag), tag.copy()});
            }
        }

        @Override
        public void markPosForPostProcessing(BlockPos pos) {
            super.markPosForPostProcessing(pos);
            if (armed) {
                postMarks.add(pos.immutable());
            }
        }

        @Override
        public void addEntity(Entity entity) {
            entityAdds++;
            super.addEntity(entity);
        }

        @Override
        public void addEntity(CompoundTag tag) {
            entityAdds++;
            super.addEntity(tag);
        }
    }

    /**
     * Scratch section: remembers whether anything wrote to it (the dirty bit a Rust kernel keeps per section) and, in trace
     * mode, reports every write; direct section writes (ore: {@code BulkSectionAccess}) land here too.
     */
    public static final class ScratchSection extends LevelChunkSection {
        final FeaturesTrace263 trace;
        final int baseX;
        final int baseY;
        final int baseZ;
        boolean dirty;

        ScratchSection(PalettedContainer<BlockState> states, PalettedContainerRO<Holder<Biome>> biomes,
                FeaturesTrace263 trace, int baseX, int baseY, int baseZ) {
            super(states, biomes);
            this.trace = trace;
            this.baseX = baseX;
            this.baseY = baseY;
            this.baseZ = baseZ;
        }

        @Override
        public BlockState setBlockState(int x, int y, int z, BlockState state, boolean lock) {
            BlockState old = super.setBlockState(x, y, z, state, lock);
            dirty = true;
            if (trace != null) {
                trace.write(baseX + x, baseY + y, baseZ + z, Block.getId(state), 0);
            }
            return old;
        }
    }

    /** Holder whose chunk is a scratch chunk (WorldGenRegion maps every holder through {@code getChunkIfPresentUnchecked}). */
    static final class FakeHolder extends GenerationChunkHolder {
        final ChunkAccess chunk;

        FakeHolder(ChunkAccess chunk) {
            super(chunk.getPos());
            this.chunk = chunk;
        }

        @Override
        protected void addSaveDependency(CompletableFuture<?> future) {
        }

        @Override
        public int getTicketLevel() {
            return 0;
        }

        @Override
        public int getQueueLevel() {
            return 0;
        }

        @Override
        public ChunkAccess getChunkIfPresentUnchecked(ChunkStatus status) {
            return chunk;
        }
    }

    /**
     * Region of the scratch world. Same class as vanilla's, except {@code setBlock}: vanilla calls
     * {@code ServerLevel.updatePOIOnBlockStateChange} (a write into the real world) from there, so the kernel region logs it
     * instead (an op list a kernel can reproduce) and the installer replays it. Otherwise a copy of the 26.3 body
     * (mirror-lock entry: {@code WorldGenRegion.setBlock}).
     */
    public static final class RecordingRegion extends WorldGenRegion {
        final List<Object[]> poi = new ArrayList<>();
        final FeaturesTrace263 trace;
        long writes;
        /** Reads of the light engine (the real one: the one handle of the real world the region still has) and non zero answers. */
        public int lightReads;
        public int lightNonZero;
        boolean useLiveBrightness;
        RandomSource regionRandomContinuation;

        @Override
        public RandomSource getRandom() {
            return regionRandomContinuation == null ? super.getRandom() : regionRandomContinuation;
        }

        RecordingRegion(ServerLevel level, StaticCache2D<GenerationChunkHolder> cache, ChunkStep step, ChunkAccess center,
                FeaturesTrace263 trace) {
            super(level, cache, step, center);
            this.trace = trace;
        }

        /**
         * Light is the one place where the vanilla region reaches into the real world (the level's light engine). Within
         * the 3x3 of a FEATURES job no chunk is lit yet (design 1.1), so the value is 0; the kernel answers 0 and this
         * counts how often the real engine disagrees (must stay 0).
         */
        @Override
        public int getBrightness(LightLayer layer, BlockPos pos) {
            int real = super.getBrightness(layer, pos);
            lightReads++;
            if (real != 0) {
                lightNonZero++;
            }
            return useLiveBrightness ? real : 0;
        }

        /** Histogram of raw-light answers, available only through an explicit diagnostic report. */
        static final long[] RAW_HIST = new long[17];
        public int rawLightReads;

        public static String rawBrightnessReport() {
            return "FEATURES_RAW_BRIGHTNESS hist(0..15,other)=" + java.util.Arrays.toString(RAW_HIST);
        }

        @Override
        public int getRawBrightness(BlockPos pos, int darkening) {
            int real = super.getRawBrightness(pos, darkening);
            rawLightReads++;
            RAW_HIST[real >= 0 && real <= 15 ? real : 16]++;
            return real;
        }

        @Override
        public boolean setBlock(BlockPos pos, BlockState state, int flags, int recursion) {
            if (!ensureCanWrite(pos)) {
                return false;
            }
            ChunkAccess chunk = getChunk(pos);
            BlockState old = chunk.setBlockState(pos, state, flags);
            writes++;
            if (trace != null) {
                trace.write(pos.getX(), pos.getY(), pos.getZ(), Block.getId(state), flags | 0x1000);
            }
            if (old != null && (PoiTypes.hasPoi(old) || PoiTypes.hasPoi(state))) {
                poi.add(new Object[] {pos.immutable(), old, state});
            }
            if (state.hasBlockEntity()) {
                if (chunk.getPersistedStatus().getChunkType() == ChunkType.LEVELCHUNK) {
                    BlockEntity entity = ((EntityBlock) state.getBlock()).newBlockEntity(pos, state);
                    if (entity != null) {
                        chunk.setBlockEntity(entity);
                    } else {
                        chunk.removeBlockEntity(pos);
                    }
                } else {
                    CompoundTag dummy = new CompoundTag();
                    dummy.putInt("x", pos.getX());
                    dummy.putInt("y", pos.getY());
                    dummy.putInt("z", pos.getZ());
                    dummy.putString("id", "DUMMY");
                    chunk.setBlockEntityNbt(dummy);
                }
            } else if (old != null && old.hasBlockEntity()) {
                chunk.removeBlockEntity(pos);
            }
            if ((flags & 16) == 0) {
                BlockPos post = state.getPostProcessPos(this, pos);
                if (post != null) {
                    getChunk(post).markPosForPostProcessing(post);
                }
            }
            return true;
        }
    }

    /** What the kernel works on: the decoded 3x3 world and the bookkeeping the diff encoder needs. */
    public static final class Scratch {
        public ServerLevel level;
        public int cx;
        public int cz;
        public long seed;
        public long gameTime;
        public long subTickCount;
        public int flags;
        int suffixFrom = FeaturesDecorate263.SUFFIX_FROM;
        byte[] structurePhase;
        FeaturesCountingRandom263.State regionRandom;
        public final ScratchChunk[] chunks = new ScratchChunk[9];
        public RecordingRegion region;
        public byte[] snapshot;
        /** Per chunk and section: [start, end) of the block container record in the snapshot. */
        final int[][][] blockSlice = new int[9][][];
        final int[][] heightmapMaskBefore = new int[9][1];
        final long[][][] heightmapBefore = new long[9][][];
        final int[] blockTicksBefore = new int[9];
        final int[] fluidTicksBefore = new int[9];
        public int spuriousSections;
    }

    // ------------------------------------------------------------------ snapshot encode

    static int index(int dx, int dz) {
        return (dz + 1) * 3 + (dx + 1);
    }

    /** Encode time split of the last snapshot (diagnostic): sections, heightmaps, block entities, ticks. */
    public static final long[] ENCODE_SPLIT = new long[4];

    /** Diagnostic histogram: (role, persisted status, heightmap type mask of the snapshot) -> number of chunks. */
    public static final java.util.Map<String, Integer> MASKS = new java.util.TreeMap<>();
    private static final boolean POI_DEBUG = System.getProperty("gaius.features.poidebug") != null;

    /** Flag: the world option "generate structures" (the kernel's StructureManager reports it). */
    public static final int FLAG_GENERATE_STRUCTURES = 1;
    static final int FLAG_LIGHT_REPLAY = 2;
    static final int FLAG_LIGHT_REPLAY_FEATURES = 4;

    /**
     * Encodes the 3x3 around {@code center} out of the real region. {@code chunks} are the nine proto chunks of the
     * region (index {@code (dz+1)*3+(dx+1)}), already known to be eligible.
     */
    public static byte[] encodeSnapshot(ServerLevel level, ChunkAccess[] chunks, long subTickCount, int flags) {
        return encodeSnapshot(level, chunks, subTickCount, flags, mutate("drop-ticks"));
    }

    /** As above; {@code dropTicks} leaves the existing ticks out (the "drop-ticks" mutation and the dedupe statistic). */
    public static byte[] encodeSnapshot(ServerLevel level, ChunkAccess[] chunks, long subTickCount, int flags, boolean dropTicks) {
        return encodeSnapshot(level, chunks, subTickCount, flags, dropTicks, null);
    }

    static byte[] encodeSnapshot(ServerLevel level, ChunkAccess[] chunks, long subTickCount, int flags,
            boolean dropTicks, byte[] structurePhase) {
        return encodeSnapshot(level, chunks, subTickCount, flags, dropTicks, structurePhase, null);
    }

    static byte[] encodeSnapshot(ServerLevel level, ChunkAccess[] chunks, long subTickCount, int flags,
            boolean dropTicks, byte[] structurePhase, FeaturesCountingRandom263.State regionRandom) {
        PalettedContainerFactory factory = level.palettedContainerFactory();
        Strategy<BlockState> blocks = factory.blockStatesStrategy();
        Strategy<Holder<Biome>> biomes = factory.biomeStrategy();
        blocksStrategy = blocks;
        ChunkAccess center = chunks[4];
        W w = new W(200_000);
        w.i32(SNAP_MAGIC);
        w.u8(regionRandom != null ? REGION_RANDOM_VERSION : structurePhase == null ? VERSION : STRUCTURE_PHASE_VERSION);
        w.i32(center.getPos().x());
        w.i32(center.getPos().z());
        w.i32(level.getMinSectionY());
        w.u8(center.getSections().length);
        w.i64(level.getSeed());
        w.i64(level.getGameTime());
        w.i64(subTickCount);
        w.i32(level.getSeaLevel());
        w.u8(flags);
        if (regionRandom != null) {
            w.i64(regionRandom.lo());
            w.i64(regionRandom.hi());
            w.u8(structurePhase == null ? 0 : 1);
        }
        if (structurePhase != null) w.bytes(structurePhase, 0, structurePhase.length);
        for (int k = 0; k < 9; k++) {
            ChunkAccess chunk = chunks[k];
            ProtoChunk proto = (ProtoChunk) chunk;
            int statusIndex = chunk.getPersistedStatus().getIndex();
            if (mutate("neighbour-status")) {
                statusIndex = ChunkStatus.FEATURES.getIndex();
            }
            w.u8(statusIndex);
            int mask = 0;
            long[][] raw = new long[Heightmap.Types.values().length][];
            if (!mutate("heightmap-set")) {
                for (Map.Entry<Heightmap.Types, Heightmap> entry : chunk.getHeightmaps()) {
                    int ordinal = entry.getKey().ordinal();
                    mask |= 1 << ordinal;
                    raw[ordinal] = entry.getValue().getRawData();
                }
            }
            w.u8(mask);
            MASKS.merge((k == 4 ? "center " : "neighbour ") + chunk.getPersistedStatus().getName() + " maps=" + Integer.toBinaryString(mask), 1, Integer::sum);
            for (int t = 0; t < raw.length; t++) {
                if ((mask & (1 << t)) != 0) {
                    w.vi(raw[t].length);
                    for (long v : raw[t]) {
                        w.i64(v);
                    }
                }
            }
            long q0 = System.nanoTime();
            for (LevelChunkSection section : chunk.getSections()) {
                writeContainer(w, section.getStates(), blocks);
                writeContainer(w, section.getBiomes(), biomes);
            }
            long q1 = System.nanoTime();
            ENCODE_SPLIT[0] += q1 - q0;
            // block entities: pending NBT first (dummy markers), then objects
            Map<BlockPos, CompoundTag> pending = proto.getBlockEntityNbts();
            Map<BlockPos, BlockEntity> objects = proto.getBlockEntities();
            w.vi(pending.size() + objects.size());
            for (Map.Entry<BlockPos, CompoundTag> entry : pending.entrySet()) {
                BlockPos p = entry.getKey();
                byte[] bytes = nbtBytes(entry.getValue());
                w.i32(p.getX());
                w.i32(p.getY());
                w.i32(p.getZ());
                w.u8(0);
                w.vi(bytes.length);
                w.bytes(bytes, 0, bytes.length);
            }
            for (Map.Entry<BlockPos, BlockEntity> entry : objects.entrySet()) {
                BlockPos p = entry.getKey();
                byte[] bytes = nbtBytes(entry.getValue().saveWithFullMetadata(level.registryAccess()));
                w.i32(p.getX());
                w.i32(p.getY());
                w.i32(p.getZ());
                w.u8(1);
                w.vi(bytes.length);
                w.bytes(bytes, 0, bytes.length);
            }
            long q2 = System.nanoTime();
            ENCODE_SPLIT[2] += q2 - q1;
            // existing ticks (de-duplication keys and everything else the kernel could need)
            writeTicks(w, dropTicks ? List.of() : ((ProtoChunkTicks<Block>) proto.getBlockTicks()).scheduledTicks(), true);
            writeTicks(w, dropTicks ? List.of() : ((ProtoChunkTicks<Fluid>) proto.getFluidTicks()).scheduledTicks(), false);
            ENCODE_SPLIT[3] += System.nanoTime() - q2;
        }
        if (structurePhase != null || regionRandom != null) w.appendSha256();
        return w.toArray();
    }

    private static <T> void writeTicks(W w, List<SavedTick<T>> ticks, boolean blocks) {
        w.vi(ticks.size());
        for (SavedTick<T> tick : ticks) {
            int id = blocks ? BuiltInRegistries.BLOCK.getId((Block) tick.type()) : BuiltInRegistries.FLUID.getId((Fluid) tick.type());
            w.vi(id);
            BlockPos p = tick.pos();
            w.i32(p.getX());
            w.i32(p.getY());
            w.i32(p.getZ());
            w.i32(tick.delay());
            w.u8(tick.priority().ordinal());
        }
    }

    // ------------------------------------------------------------------ snapshot decode

    /** Builds the scratch world of a snapshot. {@code trace} may be null (no tracing sections, no write trace). */
    public static Scratch decodeSnapshot(ServerLevel level, byte[] snapshot, FeaturesTrace263 trace) {
        if (level == null || snapshot == null) throw new IllegalArgumentException("missing snapshot source");
        PalettedContainerFactory factory = level.palettedContainerFactory();
        if (factory == null) throw new IllegalArgumentException("missing container factory");
        Strategy<BlockState> blocks = factory.blockStatesStrategy();
        Strategy<Holder<Biome>> biomes = factory.biomeStrategy();
        R r = new R(snapshot);
        if (r.i32() != SNAP_MAGIC) {
            throw new IllegalStateException("not a FSN1 frame");
        }
        int version = r.u8();
        if (version != VERSION && version != STRUCTURE_PHASE_VERSION && version != REGION_RANDOM_VERSION) {
            throw new IllegalStateException("FSN1 version");
        }
        if (version != VERSION) {
            int end = snapshot.length - 32;
            if (end < r.pos() || !Arrays.equals(snapshot, end, snapshot.length, FeaturesBuf263.sha256(snapshot, end), 0, 32)) {
                throw new IllegalStateException(version == STRUCTURE_PHASE_VERSION
                        ? "FSN1 structure phase digest" : "FSN1 region random digest");
            }
            r = new R(snapshot, r.pos(), end);
        }
        Scratch s = new Scratch();
        s.level = level;
        s.snapshot = snapshot;
        s.cx = r.i32();
        s.cz = r.i32();
        int minSectionY = r.i32();
        int sectionCount = r.u8();
        if (minSectionY != level.getMinSectionY() || sectionCount != level.getSectionsCount()) {
            throw new IllegalStateException("snapshot level shape differs");
        }
        s.seed = r.i64();
        s.gameTime = r.i64();
        s.subTickCount = r.i64();
        r.i32(); // sea level (the kernel reads it from the level here; a Rust kernel takes it from this field)
        s.flags = r.u8();
        boolean hasStructurePhase = version == STRUCTURE_PHASE_VERSION;
        if (version == REGION_RANDOM_VERSION) {
            s.regionRandom = new FeaturesCountingRandom263.State(r.i64(), r.i64());
            int phase = r.u8();
            if (phase > 1) throw new IllegalStateException("FSN1 region random phase marker");
            hasStructurePhase = phase == 1;
        }
        if (hasStructurePhase) {
            if ((s.flags & FLAG_GENERATE_STRUCTURES) == 0) throw new IllegalStateException("FSN1 structure phase disabled");
            int start = r.pos();
            s.suffixFrom = FeaturesStructurePhase263.decode(r, s.cx, s.cz, level.getMinY(), level.getMaxY());
            s.structurePhase = Arrays.copyOfRange(snapshot, start, r.pos());
        }
        for (int k = 0; k < 9; k++) {
            int dx = k % 3 - 1;
            int dz = k / 3 - 1;
            ChunkPos pos = new ChunkPos(s.cx + dx, s.cz + dz);
            ChunkStatus status = ChunkStatus.getStatusList().get(r.u8());
            int mask = r.u8();
            long[][] hm = new long[Heightmap.Types.values().length][];
            for (int t = 0; t < hm.length; t++) {
                if ((mask & (1 << t)) != 0) {
                    int n = r.vi();
                    hm[t] = new long[n];
                    for (int i = 0; i < n; i++) {
                        hm[t][i] = r.i64();
                    }
                }
            }
            s.heightmapMaskBefore[k][0] = mask;
            s.heightmapBefore[k] = hm;
            LevelChunkSection[] sections = new LevelChunkSection[sectionCount];
            s.blockSlice[k] = new int[sectionCount][2];
            for (int i = 0; i < sectionCount; i++) {
                int from = r.pos();
                PalettedContainer<BlockState> states = readContainer(r, blocks);
                s.blockSlice[k][i][0] = from;
                s.blockSlice[k][i][1] = r.pos();
                PalettedContainer<Holder<Biome>> bio = readContainer(r, biomes);
                sections[i] = new ScratchSection(states, bio, trace, pos.getMinBlockX(), (minSectionY + i) << 4, pos.getMinBlockZ());
            }
            // ticks come after the block entities in the frame: read entities into a list first
            int beCount = r.vi();
            List<Object[]> bes = new ArrayList<>(beCount);
            for (int i = 0; i < beCount; i++) {
                int x = r.i32();
                int y = r.i32();
                int z = r.i32();
                int kind = r.u8();
                int len = r.vi();
                bes.add(new Object[] {new BlockPos(x, y, z), kind, nbtFrom(r.bytes(len))});
            }
            ProtoChunkTicks<Block> blockTicks = ProtoChunkTicks.load(readTicks(r, true));
            ProtoChunkTicks<Fluid> fluidTicks = ProtoChunkTicks.load(readTicks(r, false));
            ScratchChunk chunk = new ScratchChunk(pos, sections, blockTicks, fluidTicks, level);
            chunk.setPersistedStatus(status);
            if (status == ChunkStatus.INITIALIZE_LIGHT && (s.flags & FLAG_LIGHT_REPLAY) != 0) {
                chunk.setLightEngine(net.minecraft.world.level.lighting.LevelLightEngine.EMPTY);
            }
            for (int t = 0; t < hm.length; t++) {
                if (hm[t] != null) {
                    chunk.setHeightmap(Heightmap.Types.values()[t], hm[t]);
                }
            }
            for (Object[] be : bes) {
                BlockPos p = (BlockPos) be[0];
                if ((Integer) be[1] == 0) {
                    chunk.setBlockEntityNbt((CompoundTag) be[2]);
                } else {
                    BlockState state = chunk.getBlockState(p);
                    BlockEntity entity = BlockEntity.loadStatic(p, state, (CompoundTag) be[2], level.registryAccess());
                    if (entity == null) {
                        throw new IllegalStateException("block entity does not load at " + p);
                    }
                    chunk.setBlockEntity(entity);
                }
            }
            s.blockTicksBefore[k] = blockTicks.count();
            s.fluidTicksBefore[k] = fluidTicks.count();
            chunk.armed = true;
            s.chunks[k] = chunk;
        }
        if (r.more()) {
            throw new IllegalStateException("trailing bytes in FSN1 frame");
        }
        ChunkStep step = ChunkPyramid.GENERATION_PYRAMID.getStepTo(ChunkStatus.FEATURES);
        StaticCache2D<GenerationChunkHolder> cache = StaticCache2D.create(s.cx, s.cz, 1,
                (x, z) -> new FakeHolder(s.chunks[index(x - s.cx, z - s.cz)]));
        s.region = new RecordingRegion(level, cache, step, s.chunks[4], trace);
        s.region.useLiveBrightness = (s.flags & FLAG_LIGHT_REPLAY) != 0;
        if (s.regionRandom != null) s.region.regionRandomContinuation = s.regionRandom.restore();
        return s;
    }

    /**
     * Synthetic tree frames carry the saved world's seed, while the one JVM harness level is fixed to its bootstrap
     * seed. Bind the scratch region random to the frame seed so the harness exercises the same FSN1 contract as the
     * native replay. Production handoff regions are constructed from the real level and never call this helper.
     */
    public static void bindSyntheticRegionRandom(Scratch scratch) {
        if (scratch.regionRandom != null) return;
        try {
            java.lang.reflect.Field random = WorldGenRegion.class.getDeclaredField("random");
            random.setAccessible(true);
            RandomSource base = WorldgenRandom.Algorithm.XOROSHIRO.newInstance(scratch.seed);
            PositionalRandomFactory factory = base.forkPositional()
                    .fromHashOf("minecraft:worldgen_region_random")
                    .forkPositional();
            random.set(scratch.region, factory.at(scratch.cx * 16, 0, scratch.cz * 16));
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException("cannot bind synthetic region random", e);
        }
    }

    @SuppressWarnings("unchecked")
    private static <T> List<SavedTick<T>> readTicks(R r, boolean blocks) {
        int n = r.vi();
        List<SavedTick<T>> out = new ArrayList<>(n);
        for (int i = 0; i < n; i++) {
            int id = r.vi();
            int x = r.i32();
            int y = r.i32();
            int z = r.i32();
            int delay = r.i32();
            TickPriority priority = TickPriority.values()[r.u8()];
            Object type = blocks ? BuiltInRegistries.BLOCK.byId(id) : BuiltInRegistries.FLUID.byId(id);
            out.add(new SavedTick<>((T) type, new BlockPos(x, y, z), delay, priority));
        }
        return out;
    }

    // ------------------------------------------------------------------ diff encode

    /** Statistics of one diff encode. */
    public static final class DiffStats {
        public int changedSections;
        public int wholeSections;
        public int voxels;
        public int poi;
        public int beOps;
        public int postMarks;
        public int blockTicks;
        public int fluidTicks;
        public int heightmaps;
        /** Heightmaps that did not exist in the snapshot and were primed by the suffix. */
        public int primed;
        public int lightReads;
        public int lightNonZero;
        boolean useLiveBrightness;
    }

    /** Encodes what the suffix changed in the scratch world. */
    public static byte[] encodeDiff(Scratch s, long rngDraws, DiffStats stats) {
        PalettedContainerFactory factory = s.level.palettedContainerFactory();
        Strategy<BlockState> blocks = factory.blockStatesStrategy();
        blocksStrategy = blocks;
        IdMap<BlockState> ids = blocks.globalMap();
        W w = new W(64_000);
        w.i32(DIFF_MAGIC);
        w.u8(VERSION);
        w.i32(s.cx);
        w.i32(s.cz);
        w.i64(rngDraws);
        W tmp = new W(8192);
        for (int k = 0; k < 9; k++) {
            ScratchChunk chunk = s.chunks[k];
            if (chunk.entityAdds != 0) {
                throw new IllegalStateException("suffix added entities (unsupported by the handoff)");
            }
            LevelChunkSection[] sections = chunk.getSections();
            W secs = new W(1024);
            int changed = 0;
            for (int i = 0; i < sections.length; i++) {
                if (!((ScratchSection) sections[i]).dirty) {
                    continue;
                }
                tmp = new W(8192);
                // find the changed voxels against the snapshot copy
                R br = new R(s.snapshot, s.blockSlice[k][i][0], s.blockSlice[k][i][1]);
                PalettedContainer<BlockState> before = readContainer(br, blocks);
                int[] idx = new int[4096];
                int[] val = new int[4096];
                int n = 0;
                for (int y = 0; y < 16; y++) {
                    for (int z = 0; z < 16; z++) {
                        for (int x = 0; x < 16; x++) {
                            BlockState b = before.get(x, y, z);
                            BlockState a = sections[i].getBlockState(x, y, z);
                            if (a != b) {
                                idx[n] = (y << 8) | (z << 4) | x;
                                val[n] = ids.getId(a);
                                n++;
                            }
                        }
                    }
                }
                if (n == 0) {
                    s.spuriousSections++;
                    continue;
                }
                changed++;
                stats.changedSections++;
                secs.vi(i);
                if (n >= 256) {
                    secs.u8(1);
                    writeContainer(tmp, sections[i].getStates(), blocks);
                    secs.bytes(tmp.toArray(), 0, tmp.size());
                    stats.wholeSections++;
                } else {
                    secs.u8(0);
                    secs.vi(n);
                    for (int j = 0; j < n; j++) {
                        secs.u16(idx[j]);
                        secs.vi(val[j]);
                    }
                }
                stats.voxels += n;
            }
            w.vi(changed);
            w.bytes(secs.toArray(), 0, secs.size());
            // heightmaps: after-state of every map that is new or changed
            int maskBefore = s.heightmapMaskBefore[k][0];
            int mask = 0;
            long[][] raw = new long[Heightmap.Types.values().length][];
            for (Map.Entry<Heightmap.Types, Heightmap> entry : chunk.getHeightmaps()) {
                int ordinal = entry.getKey().ordinal();
                long[] after = entry.getValue().getRawData();
                if ((maskBefore & (1 << ordinal)) == 0) {
                    stats.primed++;
                }
                if ((maskBefore & (1 << ordinal)) == 0 || !sameHeightmap(s, k, ordinal, after)) {
                    mask |= 1 << ordinal;
                    raw[ordinal] = after;
                }
            }
            if (mutate("heightmap-diff")) {
                mask = 0;
            }
            w.u8(mask);
            for (int t = 0; t < raw.length; t++) {
                if ((mask & (1 << t)) != 0) {
                    w.vi(raw[t].length);
                    for (long v : raw[t]) {
                        w.i64(v);
                    }
                    stats.heightmaps++;
                }
            }
            // block entity operations
            List<Object[]> ops = mutate("dummy-be") ? new ArrayList<>() : chunk.beOps;
            w.vi(ops.size());
            for (Object[] op : ops) {
                BlockPos p = (BlockPos) op[1];
                w.u8((Integer) op[0]);
                w.i32(p.getX());
                w.i32(p.getY());
                w.i32(p.getZ());
                byte[] payload = null;
                if ((Integer) op[0] == 0) {
                    payload = nbtBytes((CompoundTag) op[2]);
                } else if ((Integer) op[0] == 1) {
                    BlockEntity entity = chunk.getBlockEntities().get(p);
                    payload = entity == null ? new byte[0] : nbtBytes(entity.saveWithFullMetadata(s.level.registryAccess()));
                }
                if (payload != null) {
                    w.vi(payload.length);
                    w.bytes(payload, 0, payload.length);
                }
                stats.beOps++;
            }
            // post-processing marks
            List<BlockPos> marks = mutate("postprocess") ? List.of() : chunk.postMarks;
            w.vi(marks.size());
            for (BlockPos p : marks) {
                w.i32(p.getX());
                w.i32(p.getY());
                w.i32(p.getZ());
            }
            stats.postMarks += marks.size();
            // new ticks (append-only lists)
            List<SavedTick<Block>> bt = ((ProtoChunkTicks<Block>) chunk.getBlockTicks()).scheduledTicks();
            List<SavedTick<Fluid>> ft = ((ProtoChunkTicks<Fluid>) chunk.getFluidTicks()).scheduledTicks();
            List<SavedTick<Block>> newB = new ArrayList<>(bt.subList(s.blockTicksBefore[k], bt.size()));
            List<SavedTick<Fluid>> newF = new ArrayList<>(ft.subList(s.fluidTicksBefore[k], ft.size()));
            if (mutate("tick-order")) {
                java.util.Collections.reverse(newB);
            }
            writeNewTicks(w, newB, true);
            writeNewTicks(w, newF, false);
            stats.blockTicks += newB.size();
            stats.fluidTicks += newF.size();
        }
        List<Object[]> poi = mutate("poi") ? new ArrayList<>() : s.region.poi;
        w.vi(poi.size());
        for (Object[] e : poi) {
            BlockPos p = (BlockPos) e[0];
            w.i32(p.getX());
            w.i32(p.getY());
            w.i32(p.getZ());
            w.vi(ids.getId((BlockState) e[1]));
            w.vi(ids.getId((BlockState) e[2]));
        }
        stats.poi = poi.size();
        stats.lightReads = s.region.lightReads;
        stats.lightNonZero = s.region.lightNonZero;
        return w.toArray();
    }

    private static boolean sameHeightmap(Scratch s, int k, int ordinal, long[] after) {
        // the snapshot copy of the map: re-read from the frame start is costly; compare with the decoded copy kept in the chunk
        long[] before = s.heightmapBefore[k][ordinal];
        return Arrays.equals(before, after);
    }

    private static <T> void writeNewTicks(W w, List<SavedTick<T>> ticks, boolean blocks) {
        w.vi(ticks.size());
        for (SavedTick<T> tick : ticks) {
            int id = blocks ? BuiltInRegistries.BLOCK.getId((Block) tick.type()) : BuiltInRegistries.FLUID.getId((Fluid) tick.type());
            w.vi(id);
            BlockPos p = tick.pos();
            w.i32(p.getX());
            w.i32(p.getY());
            w.i32(p.getZ());
            w.u8(tick.priority().ordinal());
        }
    }

    // ------------------------------------------------------------------ diff install

    /** Counters of one install. */
    public static final class InstallStats {
        public long rngDraws;
        public int sections;
        public int voxels;
        public int tickRejected;
        public int beOps;
        public int poi;
    }

    /** A frame rejected before any operation touches the destination world. */
    public static final class DiffRejectedException extends RuntimeException {
        private DiffRejectedException(RuntimeException cause) {
            super("FDF1 preparation rejected", cause);
        }
    }

    /** A commit failed and every operation's inverse completed successfully. */
    public static final class InstallRolledBackException extends RuntimeException {
        private final int operationIndex;
        private final String operation;

        private InstallRolledBackException(int operationIndex, String operation, Throwable cause) {
            super("FDF1 commit rolled back at operation " + operationIndex + " (" + operation + ")", cause);
            this.operationIndex = operationIndex;
            this.operation = operation;
        }

        public int operationIndex() { return operationIndex; }
        public String operation() { return operation; }
    }

    /** A rollback inverse failed; the caller must stop rather than generate over uncertain state. */
    public static final class InstallRollbackFailedException extends RuntimeException {
        private InstallRollbackFailedException(int operationIndex, String operation, Throwable cause,
                Throwable rollbackFailure) {
            super("FDF1 rollback failed after operation " + operationIndex + " (" + operation + ")", cause);
            addSuppressed(rollbackFailure);
        }
    }

    private record CommitOperation(String name, CommitApply apply, Supplier<Runnable> undo) {
    }

    @FunctionalInterface
    interface InstallTestHook {
        void afterApplyMutation(int index, String operation) throws Throwable;

        default void beforeUndo(int index, String operation) throws Throwable { }

        default boolean skipUndo(int index, String operation) { return false; }
    }

    @FunctionalInterface
    private interface CommitApply {
        void run(ThrowingAction afterMutation) throws Throwable;
    }

    @FunctionalInterface
    private interface ThrowingAction {
        void run() throws Throwable;
    }

    private static void addCommit(ArrayList<CommitOperation> operations, String name, CommitApply apply,
            Supplier<Runnable> undo) {
        operations.add(new CommitOperation(name, apply, undo));
    }

    /** Predecoded operations for one destination window; its owner must keep that window stable until installation. */
    public static final class PreparedDiff {
        private final ArrayList<CommitOperation> operations;
        private final InstallStats prepared;
        private boolean consumed;
        private InstallTestHook testHook;

        private PreparedDiff(ArrayList<CommitOperation> operations, InstallStats prepared) {
            this.operations = operations;
            this.prepared = prepared;
        }

        void setInstallTestHook(InstallTestHook hook) { testHook = hook; }

        int operationCount() { return operations.size(); }

        String operationName(int index) { return operations.get(index).name(); }

        /** Installs once and reverses every completed or partially completed operation after any commit failure. */
        public void install(InstallStats stats) {
            if (stats == null) {
                throw new IllegalArgumentException("missing FDF1 install stats");
            }
            if (consumed) {
                throw new IllegalStateException("FDF1 prepared diff already consumed");
            }
            consumed = true;
            ArrayList<Runnable> undoLog = new ArrayList<>(operations.size());
            int active = -1;
            try {
                for (int i = 0; i < operations.size(); i++) {
                    active = i;
                    CommitOperation operation = operations.get(i);
                    Runnable undo = operation.undo().get();
                    if (undo == null) throw new IllegalStateException("missing FDF1 undo for " + operation.name());
                    undoLog.add(undo);
                    int index = i;
                    operation.apply().run(() -> {
                        if (testHook != null) testHook.afterApplyMutation(index, operation.name());
                    });
                }
            } catch (Throwable failure) {
                String name = active < 0 ? "unknown" : operations.get(active).name();
                Throwable rollbackFailure = null;
                for (int i = undoLog.size() - 1; i >= 0; i--) {
                    if (testHook != null && testHook.skipUndo(i, operations.get(i).name())) continue;
                    try {
                        if (testHook != null) testHook.beforeUndo(i, operations.get(i).name());
                        undoLog.get(i).run();
                    } catch (Throwable error) {
                        if (rollbackFailure == null) rollbackFailure = error;
                        else rollbackFailure.addSuppressed(error);
                    }
                }
                if (rollbackFailure != null) {
                    InstallRollbackFailedException error = new InstallRollbackFailedException(active, name, failure,
                            rollbackFailure);
                    throw error;
                }
                if (failure instanceof InterruptedException) {
                    Thread.currentThread().interrupt();
                }
                throw new InstallRolledBackException(active, name, failure);
            }
            stats.rngDraws = prepared.rngDraws;
            stats.sections += prepared.sections;
            stats.voxels += prepared.voxels;
            stats.tickRejected += prepared.tickRejected;
            stats.beOps += prepared.beOps;
            stats.poi = prepared.poi;
        }
    }

    /** Compatibility entry point; preparation and fully rolled-back commit failures are safe to recover. */
    public static void installDiff(ServerLevel level, ChunkAccess[] chunks, byte[] diff, InstallStats stats) {
        if (stats == null) {
            throw new IllegalArgumentException("missing FDF1 install stats");
        }
        prepareDiff(level, chunks, diff).install(stats);
    }

    /** Validates and prepares every untrusted field without changing the destination world. */
    public static PreparedDiff prepareDiff(ServerLevel level, ChunkAccess[] chunks, byte[] diff) {
        return prepareDiff(level, chunks, diff, (FeaturesLightReplay263.Result) null);
    }

    static PreparedDiff prepareDiff(ServerLevel level, ChunkAccess[] chunks, byte[] diff, FeaturesLightReplay263.Result lighting) {
        return prepareDiff(level, chunks, diff, lighting, false);
    }

    static PreparedDiff prepareDiff(ServerLevel level, ChunkAccess[] chunks, byte[] diff,
            FeaturesLightReplay263.Result lighting, boolean workerCheckedHeightmaps) {
        return prepareDiff(level, chunks, diff, 0, diff == null ? 0 : diff.length,
                lighting, workerCheckedHeightmaps, false);
    }

    static PreparedDiff prepareDiff(ServerLevel level, ChunkAccess[] chunks, byte[] diff,
            int diffStart, int diffEnd, FeaturesLightReplay263.Result lighting,
            boolean workerCheckedHeightmaps, boolean workerCheckedLightReplay) {
        try {
            if (level == null) throw new IllegalArgumentException("missing FDF1 level");
            return prepareDiffUnchecked(level, chunks, diff, diffStart, diffEnd,
                    level::updatePOIOnBlockStateChange, lighting, workerCheckedHeightmaps, workerCheckedLightReplay);
        } catch (RuntimeException cause) {
            throw new DiffRejectedException(cause);
        }
    }

    @FunctionalInterface
    interface PoiSink {
        void changed(BlockPos pos, BlockState oldState, BlockState newState);
    }

    private static Runnable captureBlockEntityUndo(ProtoChunk chunk, BlockPos pos) {
        BlockEntity beforeEntity = chunk.getBlockEntities().get(pos);
        CompoundTag beforeNbt = chunk.getBlockEntityNbt(pos);
        return () -> {
            chunk.removeBlockEntity(pos);
            if (beforeEntity != null) chunk.setBlockEntity(beforeEntity);
            if (beforeNbt != null) chunk.setBlockEntityNbt(beforeNbt);
        };
    }

    private static Runnable capturePostProcessingUndo(ProtoChunk chunk) {
        ShortList[] target = chunk.getPostProcessing();
        ShortList[] references = target.clone();
        ShortList[] before = new ShortList[target.length];
        for (int i = 0; i < target.length; i++) {
            before[i] = target[i] == null ? null : new ShortArrayList(target[i]);
        }
        return () -> {
            for (int i = 0; i < target.length; i++) {
                if (references[i] == null) {
                    target[i] = null;
                } else {
                    references[i].clear();
                    references[i].addAll(before[i]);
                    target[i] = references[i];
                }
            }
        };
    }

    /** Test-only preparation path that observes POI compensation without mutating the live manager. */
    static PreparedDiff prepareDiff(ServerLevel level, ChunkAccess[] chunks, byte[] diff, PoiSink poiSink) {
        try {
            if (level == null) throw new IllegalArgumentException("missing FDF1 level");
            return prepareDiffUnchecked(level, chunks, diff, 0, diff == null ? 0 : diff.length,
                    poiSink, null, false, false);
        } catch (RuntimeException cause) {
            throw new DiffRejectedException(cause);
        }
    }

    /** Uses the same installer on private chunks, with every POI call isolated from the live level. */
    static PreparedDiff preparePrivateDiff(Scratch copy, byte[] diff) {
        if (copy == null || copy.level == null || copy.chunks == null || copy.region == null) {
            throw new IllegalArgumentException("missing private destination");
        }
        try {
            return prepareDiffUnchecked(copy.level, copy.chunks, diff, 0, diff == null ? 0 : diff.length,
                    (pos, oldState, newState) -> copy.region.poi.add(new Object[] {pos.immutable(), oldState, newState}),
                    null, false, false);
        } catch (RuntimeException cause) {
            throw new DiffRejectedException(cause);
        }
    }

    /**
     * Prepares a diff frame for real chunks (index {@code (dz+1)*3+(dx+1)}): sections first (voxel writes straight into
     * the section, like the feature code of vanilla does for ore; whole sections replace the container), then the
     * heightmaps (after-state, not recomputed: the kernel did the priming), the block entity operations in call order
     * (needs the final block states), post-processing marks, scheduled ticks (the proto chunk list drops delay and
     * sub-tick order, so only type, position, priority and append order matter) and the ordered POI log.
     */
    private static PreparedDiff prepareDiffUnchecked(ServerLevel level, ChunkAccess[] chunks, byte[] diff,
            int diffStart, int diffEnd, PoiSink poiSink, FeaturesLightReplay263.Result lighting,
            boolean workerCheckedHeightmaps, boolean workerCheckedLightReplay) {
        if (level == null || chunks == null || chunks.length != 9 || diff == null || poiSink == null) {
            throw new IllegalArgumentException("invalid FDF1 install arguments");
        }
        for (int k = 0; k < 9; k++) {
            if (!(chunks[k] instanceof ProtoChunk)) {
                throw new IllegalArgumentException("FDF1 requires nine proto chunks");
            }
        }
        int cx = chunks[4].getPos().x();
        int cz = chunks[4].getPos().z();
        int sectionLimit = chunks[4].getSections().length;
        if (sectionLimit <= 0 || sectionLimit > 64) {
            throw new IllegalArgumentException("invalid section limit");
        }
        if (diffStart < 0 || diffEnd < diffStart || diffEnd > diff.length || diffEnd - diffStart < 25) {
            throw new IllegalStateException("truncated FDF1 frame");
        }
        PalettedContainerFactory factory = level.palettedContainerFactory();
        Strategy<BlockState> blocks = factory.blockStatesStrategy();
        IdMap<BlockState> ids = blocks.globalMap();
        ArrayList<CommitOperation> commit = new ArrayList<>();
        InstallStats prepared = new InstallStats();
        R r = new R(diff, diffStart, diffEnd);
        if (r.i32() != DIFF_MAGIC || r.u8() != VERSION) {
            throw new IllegalStateException("bad FDF1 header");
        }
        if (r.i32() != cx || r.i32() != cz) {
            throw new IllegalStateException("FDF1 for another chunk");
        }
        prepared.rngDraws = r.i64();
        Heightmap.Types[] types = Heightmap.Types.values();
        TickPriority[] priorities = TickPriority.values();
        for (int k = 0; k < 9; k++) {
            ProtoChunk chunk = (ProtoChunk) chunks[k];
            if ((long) chunk.getPos().x() != (long) cx + k % 3 - 1
                    || (long) chunk.getPos().z() != (long) cz + k / 3 - 1) {
                throw new IllegalStateException("FDF1 destination window order");
            }
            LevelChunkSection[] sections = chunk.getSections();
            boolean replays = lighting != null && chunk.getPersistedStatus() == ChunkStatus.INITIALIZE_LIGHT;
            boolean skipReplaySections = replays && workerCheckedLightReplay;
            LevelChunkSection[] staged = skipReplaySections ? null : sections.clone();
            boolean[] copied = skipReplaySections ? null : new boolean[sections.length];
            int nSec = r.vi();
            if (nSec > 64) {
                throw new IllegalStateException("bad changed-section count " + nSec);
            }
            for (int j = 0; j < nSec; j++) {
                int si = r.vi();
                if (si >= sectionLimit || si >= sections.length || sections[si] == null) {
                    throw new IllegalStateException("FDF1 destination section");
                }
                int mode = r.u8();
                if (mode == 0) {
                    int n = r.vi();
                    if (n > 4096) {
                        throw new IllegalStateException("bad voxel count " + n);
                    }
                    if (skipReplaySections) {
                        for (int v = 0; v < n; v++) {
                            if (r.u16() >= 4096) {
                                throw new IllegalStateException("bad voxel index");
                            }
                            r.vi();
                        }
                    } else {
                        if (!copied[si]) {
                            staged[si] = sections[si].copy();
                        }
                        for (int v = 0; v < n; v++) {
                            int at = r.u16();
                            if (at >= 4096) {
                                throw new IllegalStateException("bad voxel index");
                            }
                            BlockState state = requireState(ids, r.vi());
                            staged[si].setBlockState(at & 15, at >> 8, (at >> 4) & 15, state, false);
                        }
                    }
                    prepared.voxels += n;
                } else if (mode == 1) {
                    if (skipReplaySections) {
                        skipContainer(r);
                    } else {
                        // Keep the detached biome palette from the original copy path. The
                        // old block palette and counters are discarded by a full replacement.
                        var biomes = copied[si] ? staged[si].getBiomes() : sections[si].getBiomes().copy();
                        staged[si] = new LevelChunkSection(readContainer(r, blocks), biomes);
                    }
                } else {
                    throw new IllegalStateException("bad section mode " + mode);
                }
                if (!skipReplaySections) {
                    copied[si] = true;
                }
                prepared.sections++;
                if (!replays) {
                    int index = si;
                    LevelChunkSection section = staged[si];
                    addCommit(commit, "section", afterMutation -> {
                        sections[index] = section;
                        afterMutation.run();
                    }, () -> {
                        LevelChunkSection before = sections[index];
                        return () -> sections[index] = before;
                    });
                }
            }
            if (replays && !workerCheckedLightReplay) lighting.validate(chunk, sections, staged);
            int mask = r.u8();
            if ((mask & ~0x3f) != 0) {
                throw new IllegalStateException("bad heightmap mask " + mask);
            }
            for (int t = 0; t < types.length; t++) {
                if ((mask & (1 << t)) != 0) {
                    Heightmap.Types type = types[t];
                    int n = r.vi();
                    if (n <= 0 || n > 4096) {
                        throw new IllegalStateException("bad heightmap size " + n);
                    }
                    if (skipReplaySections) {
                        r.skip(Math.multiplyExact(n, 8));
                    } else {
                        long[] raw;
                        if (workerCheckedHeightmaps) {
                            // The worker used the same live height after the header's bounds check.
                            raw = new long[n];
                            for (int i = 0; i < n; i++) raw[i] = r.i64();
                        } else {
                            raw = readAndValidateHeightmap(r, n, chunk, type);
                        }
                        if (!replays) addCommit(commit, "heightmap", afterMutation -> {
                            chunk.setHeightmap(type, raw);
                            afterMutation.run();
                        }, () -> {
                            Heightmap previous = null;
                            for (Map.Entry<Heightmap.Types, Heightmap> entry : chunk.getHeightmaps()) {
                                if (entry.getKey() == type) {
                                    previous = entry.getValue();
                                    break;
                                }
                            }
                            boolean hadMap = previous != null;
                            Heightmap oldHeightmap = previous;
                            long[] oldRaw = previous == null ? null : previous.getRawData().clone();
                            return () -> ((FeaturesRollbackAccess263.HeightmapAccess) chunk)
                                    .gaius$restoreHeightmap(type, oldHeightmap, oldRaw, hadMap);
                        });
                    }
                }
            }
            int nBe = r.vi();
            if (nBe > 4096) {
                throw new IllegalStateException("bad block-entity count " + nBe);
            }
            for (int j = 0; j < nBe; j++) {
                int op = r.u8();
                if (op > 2) {
                    throw new IllegalStateException("bad block-entity op " + op);
                }
                BlockPos p = readPosition(r, chunk);
                if (op == 0) {
                    CompoundTag tag = readDiffNbt(r);
                    requireNbtPosition(tag, p);
                    String name = tag.getString("id").orElseThrow(() -> new IllegalStateException("FDF1 missing block-entity id"));
                    if (!name.equals("DUMMY") && !BuiltInRegistries.BLOCK_ENTITY_TYPE.containsKey(
                            net.minecraft.resources.Identifier.parse(name))) {
                        throw new IllegalStateException("FDF1 unknown block-entity id");
                    }
                    addCommit(commit, "block-entity-nbt", afterMutation -> {
                        chunk.setBlockEntityNbt(tag);
                        afterMutation.run();
                    },
                            () -> captureBlockEntityUndo(chunk, p));
                } else if (op == 1) {
                    if (staged == null) {
                        throw new IllegalStateException("FDF1 block-entity op 1 requires staged section");
                    }
                    CompoundTag tag = readDiffNbt(r);
                    requireNbtPosition(tag, p);
                    int si = chunk.getSectionIndex(p.getY());
                    BlockState state = staged[si].getBlockState(p.getX() & 15, p.getY() & 15, p.getZ() & 15);
                    BlockEntity entity = BlockEntity.loadStatic(p, state, tag, level.registryAccess());
                    if (entity == null || !entity.isValidBlockState(state)) {
                        throw new IllegalStateException("FDF1 block entity does not load");
                    }
                    addCommit(commit, "block-entity", afterMutation -> {
                        chunk.setBlockEntity(entity);
                        afterMutation.run();
                    },
                            () -> captureBlockEntityUndo(chunk, p));
                } else {
                    addCommit(commit, "block-entity-remove", afterMutation -> {
                        chunk.removeBlockEntity(p);
                        afterMutation.run();
                    },
                            () -> captureBlockEntityUndo(chunk, p));
                }
                prepared.beOps++;
            }
            int nPost = r.vi();
            if (nPost > 4096) {
                throw new IllegalStateException("bad post-processing count " + nPost);
            }
            for (int j = 0; j < nPost; j++) {
                BlockPos p = readPosition(r, chunk);
                addCommit(commit, "post-processing", afterMutation -> {
                    chunk.markPosForPostProcessing(p);
                    afterMutation.run();
                },
                        () -> capturePostProcessingUndo(chunk));
            }
            if (!(chunk.getBlockTicks() instanceof ProtoChunkTicks<?>)
                    || !(chunk.getFluidTicks() instanceof ProtoChunkTicks<?>)) {
                throw new IllegalStateException("FDF1 destination tick container");
            }
            @SuppressWarnings("unchecked")
            ProtoChunkTicks<Block> bt = (ProtoChunkTicks<Block>) chunk.getBlockTicks();
            int nb = r.vi();
            if (nb > 4096) {
                throw new IllegalStateException("bad tick count " + nb);
            }
            for (int j = 0; j < nb; j++) {
                int typeId = r.vi();
                if (typeId > 1_000_000) {
                    throw new IllegalStateException("bad tick type");
                }
                Block type = BuiltInRegistries.BLOCK.byId(typeId);
                if (type == null || BuiltInRegistries.BLOCK.getId(type) != typeId) {
                    throw new IllegalStateException("FDF1 unknown block tick id");
                }
                BlockPos p = readPosition(r, chunk);
                int priorityIndex = r.u8();
                if (priorityIndex >= priorities.length) {
                    throw new IllegalStateException("bad tick priority");
                }
                TickPriority priority = priorities[priorityIndex];
                var tick = new net.minecraft.world.ticks.ScheduledTick<>(type, p, 0L, priority, 0L);
                addCommit(commit, "block-tick", afterMutation -> {
                    int before = bt.count();
                    bt.schedule(tick);
                    afterMutation.run();
                    if (bt.count() == before) {
                        prepared.tickRejected++;
                    }
                }, () -> {
                    boolean existed = bt.hasScheduledTick(p, type);
                    return () -> {
                        if (!existed) ((FeaturesRollbackAccess263.TickAccess) bt).gaius$removeScheduledTick(
                                new SavedTick<>(type, p, 0, priority));
                    };
                });
            }
            @SuppressWarnings("unchecked")
            ProtoChunkTicks<Fluid> ft = (ProtoChunkTicks<Fluid>) chunk.getFluidTicks();
            int nf = r.vi();
            if (nf > 4096) {
                throw new IllegalStateException("bad tick count " + nf);
            }
            for (int j = 0; j < nf; j++) {
                int typeId = r.vi();
                if (typeId > 1_000_000) {
                    throw new IllegalStateException("bad tick type");
                }
                Fluid type = BuiltInRegistries.FLUID.byId(typeId);
                if (type == null || BuiltInRegistries.FLUID.getId(type) != typeId) {
                    throw new IllegalStateException("FDF1 unknown fluid tick id");
                }
                BlockPos p = readPosition(r, chunk);
                int priorityIndex = r.u8();
                if (priorityIndex >= priorities.length) {
                    throw new IllegalStateException("bad tick priority");
                }
                TickPriority priority = priorities[priorityIndex];
                var tick = new net.minecraft.world.ticks.ScheduledTick<>(type, p, 0L, priority, 0L);
                addCommit(commit, "fluid-tick", afterMutation -> {
                    int before = ft.count();
                    ft.schedule(tick);
                    afterMutation.run();
                    if (ft.count() == before) {
                        prepared.tickRejected++;
                    }
                }, () -> {
                    boolean existed = ft.hasScheduledTick(p, type);
                    return () -> {
                        if (!existed) ((FeaturesRollbackAccess263.TickAccess) ft).gaius$removeScheduledTick(
                                new SavedTick<>(type, p, 0, priority));
                    };
                });
            }
        }
        int nPoi = r.vi();
        if (nPoi > 4096) {
            throw new IllegalStateException("bad POI count " + nPoi);
        }
        for (int j = 0; j < nPoi; j++) {
            BlockPos p = new BlockPos(r.i32(), r.i32(), r.i32());
            long dx = (long) (p.getX() >> 4) - cx;
            long dz = (long) (p.getZ() >> 4) - cz;
            if (dx < -1 || dx > 1 || dz < -1 || dz > 1 || chunks[4].isOutsideBuildHeight(p)) {
                throw new IllegalStateException("FDF1 POI outside window");
            }
            BlockState old = requireState(ids, r.vi());
            BlockState now = requireState(ids, r.vi());
            addCommit(commit, "poi", afterMutation -> {
                if (POI_DEBUG) {
                    System.out.println("FEATURES_POI " + p + " " + old + " -> " + now);
                }
                poiSink.changed(p, old, now);
                afterMutation.run();
            }, () -> () -> poiSink.changed(p, now, old));
        }
        prepared.poi = nPoi;
        if (r.more()) {
            throw new IllegalStateException("trailing bytes in FDF1 frame");
        }
        return new PreparedDiff(commit, prepared);
    }

    private static BlockState requireState(IdMap<BlockState> ids, int id) {
        BlockState state = ids.byId(id);
        if (state == null || ids.getId(state) != id) {
            throw new IllegalStateException("FDF1 unknown block state " + id);
        }
        return state;
    }

    private static BlockPos readPosition(R r, ChunkAccess chunk) {
        BlockPos p = new BlockPos(r.i32(), r.i32(), r.i32());
        if ((p.getX() >> 4) != chunk.getPos().x() || (p.getZ() >> 4) != chunk.getPos().z()
                || chunk.isOutsideBuildHeight(p)) {
            throw new IllegalStateException("FDF1 position outside destination chunk");
        }
        return p;
    }

    private static CompoundTag readDiffNbt(R r) {
        byte[] payload = r.bytes(r.vi());
        try {
            DataInputStream input = new DataInputStream(new ByteArrayInputStream(payload));
            CompoundTag tag = NbtIo.read(input, NbtAccounter.create(16L * 1024 * 1024));
            if (tag == null || input.available() != 0) {
                throw new IllegalStateException("FDF1 invalid NBT payload");
            }
            return tag;
        } catch (IOException e) {
            throw new IllegalStateException("FDF1 invalid NBT payload", e);
        }
    }

    private static void requireNbtPosition(CompoundTag tag, BlockPos p) {
        if (tag.getInt("x").orElse(Integer.MIN_VALUE) != p.getX()
                || tag.getInt("y").orElse(Integer.MIN_VALUE) != p.getY()
                || tag.getInt("z").orElse(Integer.MIN_VALUE) != p.getZ()) {
            throw new IllegalStateException("FDF1 block-entity NBT position");
        }
    }

    /** Cheap structural check of a diff frame before anything is installed (header, chunk, framing end to end). */
    private static long[] readAndValidateHeightmap(R reader, int words, ProtoChunk chunk, Heightmap.Types type) {
        Heightmap heightmap = new Heightmap(chunk, type);
        if (words != heightmap.getRawData().length) {
            throw new IllegalStateException("FDF1 heightmap length");
        }
        long[] raw = new long[words];
        for (int i = 0; i < words; i++) raw[i] = reader.i64();
        heightmap.setRawData(chunk, type, raw);
        for (int z = 0; z < 16; z++) {
            for (int x = 0; x < 16; x++) {
                int y = heightmap.getFirstAvailable(x, z);
                if (y < chunk.getMinY() || (long) y > (long) chunk.getMinY() + chunk.getHeight()) {
                    throw new IllegalStateException("FDF1 heightmap value");
                }
            }
        }
        return raw;
    }

    public static void validateDiff(byte[] diff, int cx, int cz) {
        validateDiff(diff, cx, cz, 64);
    }

    /** Validates an FDF1 frame with the actual section bound of the destination chunks. */
    public static void validateDiff(byte[] diff, int cx, int cz, int sectionLimit) {
        if (sectionLimit <= 0 || sectionLimit > 64) {
            throw new IllegalArgumentException("invalid section limit");
        }
        if (diff == null || diff.length < 25) {
            throw new IllegalStateException("truncated FDF1 frame");
        }
        R r = new R(diff);
        if (r.i32() != DIFF_MAGIC || r.u8() != VERSION) {
            throw new IllegalStateException("bad FDF1 header");
        }
        if (r.i32() != cx || r.i32() != cz) {
            throw new IllegalStateException("FDF1 for another chunk");
        }
        r.i64();
        for (int k = 0; k < 9; k++) {
            int nSec = r.vi();
            if (nSec > 64) {
                throw new IllegalStateException("bad changed-section count " + nSec);
            }
            for (int j = 0; j < nSec; j++) {
                int section = r.vi();
                if (section >= sectionLimit) {
                    throw new IllegalStateException("bad section index " + section);
                }
                int mode = r.u8();
                if (mode == 0) {
                    int n = r.vi();
                    if (n > 4096) {
                        throw new IllegalStateException("bad voxel count " + n);
                    }
                    for (int v = 0; v < n; v++) {
                        if (r.u16() >= 4096) {
                            throw new IllegalStateException("bad voxel index");
                        }
                        r.vi();
                    }
                } else if (mode == 1) {
                    skipContainer(r);
                } else {
                    throw new IllegalStateException("bad section mode " + mode);
                }
            }
            int mask = r.u8();
            if ((mask & ~0x3f) != 0) {
                throw new IllegalStateException("bad heightmap mask " + mask);
            }
            for (int t = 0; t < 8; t++) {
                if ((mask & (1 << t)) != 0) {
                    int n = r.vi();
                    if (n <= 0 || n > 4096) {
                        throw new IllegalStateException("bad heightmap size " + n);
                    }
                    r.skip(Math.multiplyExact(n, 8));
                }
            }
            int nBe = r.vi();
            if (nBe > 4096) {
                throw new IllegalStateException("bad block-entity count " + nBe);
            }
            for (int j = 0; j < nBe; j++) {
                int op = r.u8();
                if (op > 2) {
                    throw new IllegalStateException("bad block-entity op " + op);
                }
                r.skip(12);
                if (op != 2) {
                    int len = r.vi();
                    if (len > r.remaining()) {
                        throw new IllegalStateException("bad block-entity payload");
                    }
                    r.skip(len);
                }
            }
            int nPost = r.vi();
            if (nPost > 4096) {
                throw new IllegalStateException("bad post-processing count " + nPost);
            }
            r.skip(Math.multiplyExact(nPost, 12));
            for (int pass = 0; pass < 2; pass++) {
                int n = r.vi();
                if (n > 4096) {
                    throw new IllegalStateException("bad tick count " + n);
                }
                for (int j = 0; j < n; j++) {
                    if (r.vi() > 1_000_000) {
                        throw new IllegalStateException("bad tick type");
                    }
                    r.i32();
                    r.i32();
                    r.i32();
                    if (r.u8() >= TickPriority.values().length) {
                        throw new IllegalStateException("bad tick priority");
                    }
                }
            }
        }
        int nPoi = r.vi();
        if (nPoi > 4096) {
            throw new IllegalStateException("bad POI count " + nPoi);
        }
        for (int j = 0; j < nPoi; j++) {
            r.skip(12);
            r.vi();
            r.vi();
        }
        if (r.more()) {
            throw new IllegalStateException("trailing bytes in FDF1 frame");
        }
    }
}
