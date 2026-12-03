package dev.gaius.browser.kernel.worldgen;

import dev.gaius.browser.kernel.worldgen.FeaturesBuf263.R;
import java.util.Map;
import java.util.Arrays;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import it.unimi.dsi.fastutil.shorts.ShortArrayList;
import net.minecraft.core.BlockPos;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.storage.SerializableChunkData;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.levelgen.PositionalRandomFactory;
import net.minecraft.world.level.levelgen.WorldOptions;
import net.minecraft.world.level.levelgen.structure.Structure;
import net.minecraft.world.level.levelgen.structure.StructureStart;

/** Optional copied-world diagnostic oracle. Every decline leaves the source window and random untouched. */
public final class FeaturesVerify263 {
    public enum Outcome { MATCHED, MISMATCH, DECLINED }

    public static final class Result {
        public final Outcome outcome;
        public final String reason;
        public final String firstDifference;
        public final int comparedItems;
        public final int comparedChunks;

        private Result(Outcome outcome, String reason, String firstDifference) {
            this.outcome = outcome;
            this.reason = reason;
            this.firstDifference = firstDifference;
            this.comparedItems = outcome == Outcome.MATCHED ? 14 : 0;
            this.comparedChunks = outcome == Outcome.MATCHED ? 9 : 0;
        }
    }

    private FeaturesVerify263() { }

    private static Result declined(String reason) {
        return new Result(Outcome.DECLINED, reason, null);
    }

    /**
     * Call before installing candidate. The snapshot must be the post-prefix state of this exact window.
     * Compares fourteen saved-world views of two private windows and the ordered POI operation log.
     * No lighting is simulated. Initialized windows use live brightness for decoration reads.
     */
    public static Result verify(ServerLevel level, ChunkGenerator generator, FeaturesRangeAccess263 range,
            WorldGenRegion source, ChunkAccess[] chunks, byte[] snapshot, byte[] candidate) {
        return verify(level, generator, range, source, null, null, null, chunks, snapshot, candidate);
    }

    /** Production proves a fresh stream or captures its exact post-prefix engine state. */
    static Result verifyWithRegionRandom(ServerLevel level, ChunkGenerator generator, FeaturesRangeAccess263 range,
            WorldGenRegion source, StructureManager structures, FeaturesStructurePhase263 phase,
            FeaturesCountingRandom263.State regionRandom, ChunkAccess[] chunks, byte[] snapshot, byte[] candidate) {
        return verify(level, generator, range, source, structures, phase, regionRandom, chunks, snapshot, candidate);
    }

    /**
     * Background/rate-limited verification on two private snapshot copies without blocking live chunk installation.
     * Compares all 14 saved-world views and the canonical FDF1 diff between the Java suffix oracle and the kernel diff.
     */
    static Result verifyOffline(ServerLevel level, ChunkGenerator generator, FeaturesRangeAccess263 range,
            FeaturesStructurePhase263 productionPhase, FeaturesCountingRandom263.State productionRandom,
            byte[] snapshot, byte[] candidate) {
        if (level == null || generator == null || range == null || snapshot == null || candidate == null) {
            return declined("VERIFY_ARGUMENTS");
        }
        try {
            FeaturesCodec263.Scratch copy = FeaturesCodec263.decodeSnapshot(level, snapshot, null);
            if (!java.util.Objects.equals(productionRandom, copy.regionRandom)) {
                return declined("VERIFY_SNAPSHOT_CHANGED");
            }
            if (productionPhase == null) {
                if (copy.structurePhase != null) return declined("VERIFY_STRUCTURE_STATE_UNAVAILABLE");
            } else if (copy.suffixFrom != productionPhase.suffixFrom()
                    || !Arrays.equals(copy.structurePhase, productionPhase.frame())) {
                return declined("VERIFY_STRUCTURE_STATE_UNAVAILABLE");
            }
            if (!((WorldGenRegion) copy.region instanceof FeaturesRegionAccess263 copiedAccess)) {
                return declined("VERIFY_REGION_ACCESS_UNAVAILABLE");
            }
            if (copy.seed != level.getSeed()) return declined("VERIFY_LEVEL_TIME_CHANGED");
            if (copy.subTickCount < 0) return declined("VERIFY_SUBTICK_CHANGED");
            boolean lightReplay = (copy.flags & FeaturesCodec263.FLAG_LIGHT_REPLAY) != 0;
            FeaturesCodec263.Scratch installed = FeaturesCodec263.decodeSnapshot(level, snapshot, null);
            copiedAccess.gaius$setSubTickCount(copy.subTickCount);
            if (productionRandom != null) copy.region.regionRandomContinuation = productionRandom.restore();
            var structures = new StructureManager(copy.region, new WorldOptions(copy.seed, false, false), null);
            range.gaius$applyBiomeDecorationRange(copy.region, copy.chunks[4], structures, copy.suffixFrom, Integer.MAX_VALUE);
            if (!lightReplay && (copy.region.lightReads != 0 || copy.region.rawLightReads != 0)) {
                return declined("VERIFY_LIGHT_STATE_UNSNAPSHOTTED");
            }
            byte[] expected = FeaturesCodec263.encodeDiff(copy, 0, new FeaturesCodec263.DiffStats());
            FeaturesCodec263.preparePrivateDiff(installed, candidate).install(new FeaturesCodec263.InstallStats());
            net.minecraft.world.level.levelgen.blending.Blender.generateBorderTicks(copy.region, copy.chunks[4]);
            net.minecraft.world.level.levelgen.blending.Blender.generateBorderTicks(installed.region, installed.chunks[4]);
            String worldDifference = difference(views(level, copy.chunks), views(level, installed.chunks));
            if (worldDifference != null) return new Result(Outcome.MISMATCH, "VERIFY_WORLD_MISMATCH", worldDifference);
            String a = canonicalDiff(expected);
            String b = canonicalDiff(candidate);
            if (a.equals(b)) return new Result(Outcome.MATCHED, null, null);
            String[] la = a.split("\n");
            String[] lb = b.split("\n");
            int line = 0;
            while (line < la.length && line < lb.length && la[line].equals(lb[line])) line++;
            return new Result(Outcome.MISMATCH, "VERIFY_DIFF_MISMATCH", "line " + line + " expected="
                    + clip(line < la.length ? la[line] : "<end>") + " actual=" + clip(line < lb.length ? lb[line] : "<end>"));
        } catch (RandomCopyUnavailable error) {
            return declined("VERIFY_REGION_RANDOM_UNCOPIED");
        } catch (RuntimeException error) {
            return declined("VERIFY_ORACLE_ERROR:" + error.getClass().getSimpleName());
        }
    }

    private static Result verify(ServerLevel level, ChunkGenerator generator, FeaturesRangeAccess263 range,
            WorldGenRegion source, StructureManager productionStructures, FeaturesStructurePhase263 productionPhase,
            FeaturesCountingRandom263.State productionRandom, ChunkAccess[] chunks, byte[] snapshot, byte[] candidate) {
        if (level == null || generator == null || range == null || source == null || chunks == null
                || chunks.length != 9 || snapshot == null || candidate == null) return declined("VERIFY_ARGUMENTS");
        if (!(source instanceof FeaturesRegionAccess263 access) || access.gaius$regionRandom() == null) {
            return declined("VERIFY_REGION_ACCESS_UNAVAILABLE");
        }
        RandomSource sourceRandom = access.gaius$regionRandom();
        long sourceSubTick = access.gaius$subTickCount();
        // The arbitrary-region oracle has no eligibility proof or reproducible region random.
        for (int k = 0; k < chunks.length; k++) {
            if (chunks[k] == null) return declined("VERIFY_WINDOW_UNAVAILABLE");
            Map<Structure, StructureStart> starts = chunks[k].getAllStarts();
            if (starts == null || chunks[k].getAllReferences() == null) return declined("VERIFY_STRUCTURE_STATE_UNAVAILABLE");
            if (productionStructures != null) continue;
            for (StructureStart start : starts.values()) {
                if (start != null && start.isValid()) return declined("VERIFY_STRUCTURE_STATE_UNSNAPSHOTTED");
            }
            for (var references : chunks[k].getAllReferences().values()) {
                if (references == null || !references.isEmpty()) return declined("VERIFY_STRUCTURE_STATE_UNSNAPSHOTTED");
            }
        }
        try {
            FeaturesCodec263.Scratch copy = FeaturesCodec263.decodeSnapshot(level, snapshot, null);
            // Seed the Java oracle from the live stream, not solely from the data sent to the kernel.
            var liveRandom = productionRandom == null ? null : FeaturesCountingRandom263.capture(sourceRandom);
            if (!java.util.Objects.equals(liveRandom, productionRandom)
                    || !java.util.Objects.equals(liveRandom, copy.regionRandom)) {
                return declined("VERIFY_SNAPSHOT_CHANGED");
            }
            if (productionPhase == null) {
                if (copy.structurePhase != null) return declined("VERIFY_STRUCTURE_STATE_UNAVAILABLE");
            } else if (copy.suffixFrom != productionPhase.suffixFrom()
                    || !Arrays.equals(copy.structurePhase, productionPhase.frame())
                    || FeaturesDecorate263.unsupportedStructure(source, productionStructures, chunks[4], copy.suffixFrom) != null) {
                return declined("VERIFY_STRUCTURE_STATE_UNAVAILABLE");
            }
            boolean lightReplay = (copy.flags & FeaturesCodec263.FLAG_LIGHT_REPLAY) != 0;
            for (int k = 0; k < 9; k++) {
                if (!(chunks[k] instanceof ProtoChunk) || !chunks[k].getUpgradeData().isEmpty()
                        || chunks[k].getBlendingData() != null || chunks[k].getBelowZeroRetrogen() != null) {
                    return declined("VERIFY_METADATA_UNSNAPSHOTTED");
                }
                if (!lightReplay && !emptyLight(level, chunks[k])) return declined("VERIFY_LIGHT_BASELINE_UNSUPPORTED");
            }
            WorldView[] before = views(level, chunks);
            if (!((WorldGenRegion) copy.region instanceof FeaturesRegionAccess263 copiedAccess)) return declined("VERIFY_REGION_ACCESS_UNAVAILABLE");
            if (copy.seed != level.getSeed() || copy.gameTime != level.getGameTime()) return declined("VERIFY_LEVEL_TIME_CHANGED");
            if (copy.subTickCount < 0 || copy.subTickCount != access.gaius$subTickCount()) return declined("VERIFY_SUBTICK_CHANGED");
            byte[] current = FeaturesCodec263.encodeSnapshot(level, chunks, copy.subTickCount, copy.flags,
                    FeaturesCodec263.mutate("drop-ticks"), productionPhase == null ? null : productionPhase.frame(), liveRandom);
            if (!java.util.Arrays.equals(snapshot, current)) return declined("VERIFY_SNAPSHOT_CHANGED");
            FeaturesCodec263.Scratch installed = FeaturesCodec263.decodeSnapshot(level, snapshot, null);
            copySidecar(chunks, copy);
            copySidecar(chunks, installed);
            String baselineDifference = baselineDifference(before, views(level, copy.chunks));
            if (baselineDifference == null) baselineDifference = baselineDifference(before, views(level, installed.chunks));
            if (baselineDifference != null) {
                return new Result(Outcome.DECLINED, "VERIFY_BASELINE_COPY_UNAVAILABLE", baselineDifference);
            }
            copiedAccess.gaius$setSubTickCount(copy.subTickCount);
            if (liveRandom != null) copy.region.regionRandomContinuation = liveRandom.restore();
            else if (productionStructures == null) copiedAccess.gaius$setRegionRandom(new UncopiedRandom());
            // Proven inert in the suffix. Avoid resolving out-of-window references in the private world.
            var structures = new StructureManager(copy.region, new WorldOptions(copy.seed, false, false), null);
            range.gaius$applyBiomeDecorationRange(copy.region, copy.chunks[4], structures, copy.suffixFrom, Integer.MAX_VALUE);
            // With replay, the oracle reads the same live brightness used to validate the job's read positions.
            if (!lightReplay && (copy.region.lightReads != 0 || copy.region.rawLightReads != 0)) {
                return declined("VERIFY_LIGHT_STATE_UNSNAPSHOTTED");
            }
            byte[] expected = FeaturesCodec263.encodeDiff(copy, 0, new FeaturesCodec263.DiffStats());
            FeaturesCodec263.preparePrivateDiff(installed, candidate).install(new FeaturesCodec263.InstallStats());
            net.minecraft.world.level.levelgen.blending.Blender.generateBorderTicks(copy.region, copy.chunks[4]);
            net.minecraft.world.level.levelgen.blending.Blender.generateBorderTicks(installed.region, installed.chunks[4]);
            String worldDifference = difference(views(level, copy.chunks), views(level, installed.chunks));
            if (copy.gameTime != level.getGameTime()) return declined("VERIFY_LEVEL_TIME_CHANGED");
            if (difference(before, views(level, chunks)) != null) return declined("VERIFY_SOURCE_CHANGED");
            if (!Arrays.equals(snapshot, FeaturesCodec263.encodeSnapshot(level, chunks, copy.subTickCount, copy.flags,
                    FeaturesCodec263.mutate("drop-ticks"), copy.structurePhase, liveRandom))) {
                return declined("VERIFY_SOURCE_CHANGED");
            }
            if (sourceRandom != access.gaius$regionRandom() || sourceSubTick != access.gaius$subTickCount()
                    || (liveRandom != null && !liveRandom.equals(FeaturesCountingRandom263.capture(sourceRandom)))) {
                return declined("VERIFY_SOURCE_REGION_CHANGED");
            }
            for (int k = 0; k < 9; k++) {
                if (!lightReplay && !emptyLight(level, chunks[k])) return declined("VERIFY_LIGHT_BASELINE_CHANGED");
            }
            if (worldDifference != null) return new Result(Outcome.MISMATCH, "VERIFY_WORLD_MISMATCH", worldDifference);
            String a = canonicalDiff(expected);
            String b = canonicalDiff(candidate);
            if (a.equals(b)) return new Result(Outcome.MATCHED, null, null);
            String[] la = a.split("\n");
            String[] lb = b.split("\n");
            int line = 0;
            while (line < la.length && line < lb.length && la[line].equals(lb[line])) line++;
            return new Result(Outcome.MISMATCH, "VERIFY_DIFF_MISMATCH", "line " + line + " expected="
                    + clip(line < la.length ? la[line] : "<end>") + " actual=" + clip(line < lb.length ? lb[line] : "<end>"));
        } catch (RandomCopyUnavailable error) {
            return declined("VERIFY_REGION_RANDOM_UNCOPIED");
        } catch (RuntimeException error) {
            return declined("VERIFY_ORACLE_ERROR:" + error.getClass().getSimpleName());
        }
    }

    private static final String[] ITEMS = {"blocks(full state)", "blocks(type only)", "biomes", "heightmaps",
            "block_entities", "block_ticks", "fluid_ticks", "PostProcessing", "structures", "NBT key hash (any)",
            "sections states hash", "RAW nbt bytes (no light)", "CAN nbt text (no light)", "LIGHT"};

    private static void copySidecar(ChunkAccess[] source, FeaturesCodec263.Scratch destination) {
        for (int k = 0; k < 9; k++) {
            ProtoChunk original = (ProtoChunk) source[k];
            FeaturesCodec263.ScratchChunk target = destination.chunks[k];
            var post = original.getPostProcessing();
            for (int i = 0; i < post.length; i++) {
                if (post[i] != null) target.addPackedPostProcess(new ShortArrayList(post[i]), i);
            }
            for (CompoundTag entity : original.getEntities()) target.getEntities().add(entity.copy());
            // Map containers are private. The saved view reads the start and reference payloads; the decoration
            // oracle has structures disabled and never resolves or changes those payloads.
            if (!FeaturesMutations263.enabled("drop-structure-sidecar")) {
                target.setAllStarts(original.getAllStarts());
                target.setAllReferences(original.getAllReferences());
            }
            target.setInhabitedTime(original.getInhabitedTime());
            target.setLightCorrect(original.isLightCorrect());
            target.postMarks.clear();
        }
    }

    private static boolean emptyLight(ServerLevel level, ChunkAccess chunk) {
        var engine = level.getChunkSource().getLightEngine();
        for (int sy = engine.getMinLightSection(); sy < engine.getMaxLightSection(); sy++) {
            var pos = net.minecraft.core.SectionPos.of(chunk.getPos(), sy);
            var block = engine.getLayerListener(net.minecraft.world.level.LightLayer.BLOCK).getDataLayerData(pos);
            var sky = engine.getLayerListener(net.minecraft.world.level.LightLayer.SKY).getDataLayerData(pos);
            if (!lightLayersAbsent(block, sky)) return false;
        }
        return true;
    }

    static boolean lightLayersAbsent(net.minecraft.world.level.chunk.DataLayer block,
            net.minecraft.world.level.chunk.DataLayer sky) {
        return block == null && sky == null;
    }

    /** An explicit isolated empty-light view, never a second purported oracle reading of the live light engine. */
    private static CompoundTag savedView(ServerLevel level, ChunkAccess chunk) {
        SerializableChunkData data = SerializableChunkData.copyOf(level, chunk);
        var sections = new java.util.ArrayList<SerializableChunkData.SectionData>();
        for (var section : data.sectionData()) {
            if (section.chunkSection() != null) sections.add(new SerializableChunkData.SectionData(
                    section.y(), section.chunkSection(), null, null));
        }
        return new SerializableChunkData(data.containerFactory(), data.chunkPos(), data.minSectionY(), data.lastUpdateTime(),
                data.inhabitedTime(), data.chunkStatus(), data.blendingData(), data.belowZeroRetrogen(), data.upgradeData(),
                data.heightmaps(), data.packedTicks(), data.postProcessingSections(), data.lightCorrect(), sections,
                data.entities(), data.blockEntities(), data.structureData()).write();
    }

    private static final class WorldView {
        final String[] items = new String[14];
        byte[] raw;
        CompoundTag saved;
    }

    private static WorldView[] views(ServerLevel level, ChunkAccess[] chunks) {
        WorldView[] result = new WorldView[chunks.length];
        for (int k = 0; k < chunks.length; k++) result[k] = view(level, chunks[k]);
        return result;
    }

    private static WorldView view(ServerLevel level, ChunkAccess chunk) {
        WorldView out = new WorldView();
        StringBuilder states = new StringBuilder();
        StringBuilder types = new StringBuilder();
        StringBuilder biomes = new StringBuilder();
        for (var section : chunk.getSections()) {
            for (int y = 0; y < 16; y++) for (int z = 0; z < 16; z++) for (int x = 0; x < 16; x++) {
                var state = section.getBlockState(x, y, z);
                states.append(Block.getId(state)).append(',');
                types.append(net.minecraft.core.registries.BuiltInRegistries.BLOCK.getId(state.getBlock())).append(',');
            }
            for (int y = 0; y < 4; y++) for (int z = 0; z < 4; z++) for (int x = 0; x < 4; x++) {
                biomes.append(section.getNoiseBiome(x, y, z).getRegisteredName()).append('|');
            }
        }
        out.items[0] = states.toString(); out.items[1] = types.toString(); out.items[2] = biomes.toString();
        String[] maps = new String[chunk.getHeightmaps().size()];
        int index = 0;
        for (var entry : chunk.getHeightmaps()) maps[index++] = entry.getKey().name() + Arrays.toString(entry.getValue().getRawData());
        Arrays.sort(maps);
        out.items[3] = Arrays.toString(maps);
        CompoundTag tag = savedView(level, chunk);
        out.saved = tag;
        String[] keys = tag.keySet().toArray(new String[0]);
        Arrays.sort(keys);
        StringBuilder all = new StringBuilder();
        for (String key : keys) all.append(key).append('=').append(tag.get(key)).append('\n');
        out.items[9] = all.toString();
        String[] direct = {"block_entities", "block_ticks", "fluid_ticks", "PostProcessing", "structures"};
        for (int i = 0; i < direct.length; i++) out.items[4 + i] = String.valueOf(tag.get(direct[i]));
        ListTag sectionTags = tag.getListOrEmpty("sections");
        StringBuilder encodedStates = new StringBuilder();
        for (int i = 0; i < sectionTags.size(); i++) {
            CompoundTag section = sectionTags.getCompoundOrEmpty(i);
            encodedStates.append(section.getByteOr("Y", (byte) 0)).append('=').append(section.get("block_states")).append('\n');
        }
        out.items[10] = encodedStates.toString();
        out.items[12] = tag.toString();
        out.items[13] = "EMPTY_PRE_LIGHT_BASELINE";
        out.raw = serialize(tag);
        return out;
    }

    private static byte[] serialize(CompoundTag tag) {
        try {
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            NbtIo.write(tag, new DataOutputStream(bytes));
            return bytes.toByteArray();
        } catch (IOException error) { throw new IllegalStateException("private NBT serialization failed", error); }
    }

    private static String baselineDifference(WorldView[] expected, WorldView[] actual) {
        for (int k = 0; k < expected.length; k++) {
            WorldView a = expected[k];
            WorldView b = actual[k];
            // Reconstruction may grow the position hash sets in a different order. The baseline uses
            // position-keyed block entities. Keep the private Java-vs-kernel raw comparison unmodified.
            var original = a.saved.getListOrEmpty("block_entities");
            var copied = b.saved.getListOrEmpty("block_entities");
            if (!original.equals(copied)) {
                var entities = new java.util.HashMap<BlockPos, CompoundTag>();
                for (int i = 0; i < copied.size(); i++) {
                    var tag = copied.getCompoundOrEmpty(i);
                    if (entities.put(blockEntityPosition(tag), tag) != null) return "chunk " + k + " duplicate block entity";
                }
                var ordered = new ListTag();
                for (int i = 0; i < original.size(); i++) {
                    var tag = original.getCompoundOrEmpty(i);
                    var match = entities.remove(blockEntityPosition(tag));
                    if (!tag.equals(match)) {
                        return "chunk " + k + " block entity expected=" + clip(tag.toString()) + " actual=" + clip(String.valueOf(match));
                    }
                    ordered.add(match);
                }
                if (!entities.isEmpty()) return "chunk " + k + " extra block entity";
                b.saved.put("block_entities", ordered);
                try {
                    if (!Arrays.equals(a.raw, serialize(b.saved)) && !sameRawWithAlignedReferences(a.raw, a.saved, b.saved)) {
                        return "chunk " + k + " raw NBT after aligning block entity positions";
                    }
                } finally {
                    b.saved.put("block_entities", copied);
                }
            } else {
                for (int item = 0; item < ITEMS.length; item++) {
                    if (!sameItem(a, b, item)
                            && !(item == 11 && sameRawWithAlignedReferences(a.raw, a.saved, b.saved))) {
                        return "chunk " + k + " item=" + ITEMS[item];
                    }
                }
            }
        }
        return null;
    }

    // Copying the vanilla reference map can change its hash-table iteration order. Colliding NBT keys
    // then serialize in a different order. Align only this compound after checking its keys and long arrays.
    // Only the live-to-copy baseline uses this path. The private Java-vs-kernel comparison uses the raw bytes.
    static boolean sameRawWithAlignedReferences(byte[] expectedRaw, CompoundTag expected, CompoundTag actual) {
        if (!(expected.get("structures") instanceof CompoundTag expectedStructures)
                || !(actual.get("structures") instanceof CompoundTag actualStructures)
                || !(expectedStructures.get("References") instanceof CompoundTag expectedReferences)
                || !(actualStructures.get("References") instanceof CompoundTag actualReferences)
                || !expectedReferences.equals(actualReferences)) return false;
        actualStructures.put("References", expectedReferences);
        try {
            return Arrays.equals(expectedRaw, serialize(actual));
        } finally {
            actualStructures.put("References", actualReferences);
        }
    }

    private static BlockPos blockEntityPosition(CompoundTag tag) {
        return new BlockPos(tag.getIntOr("x", 0), tag.getIntOr("y", 0), tag.getIntOr("z", 0));
    }

    private static String difference(WorldView[] expected, WorldView[] actual) {
        for (int k = 0; k < expected.length; k++) {
            for (int item = 0; item < ITEMS.length; item++) {
                boolean equal = sameItem(expected[k], actual[k], item);
                if (!equal) return "chunk " + k + " item=" + ITEMS[item];
            }
        }
        return null;
    }

    private static boolean sameItem(WorldView expected, WorldView actual, int item) {
        return item == 11 ? Arrays.equals(expected.raw, actual.raw) : expected.items[item].equals(actual.items[item]);
    }

    /** Per-item diagnostic coverage of private windows; callers must already establish isolated empty light. */
    static boolean[] comparedWorldItems(ServerLevel level, ChunkAccess[] expected, ChunkAccess[] actual) {
        WorldView[] a = views(level, expected);
        WorldView[] b = views(level, actual);
        boolean[] equal = new boolean[ITEMS.length];
        Arrays.fill(equal, true);
        for (int k = 0; k < a.length; k++) {
            for (int item = 0; item < ITEMS.length; item++) {
                equal[item] &= sameItem(a[k], b[k], item);
            }
        }
        return equal;
    }

    private static String clip(String line) { return line.length() > 400 ? line.substring(0, 400) : line; }
    private static String hex(byte value) {
        String digits = "0123456789abcdef";
        return "" + digits.charAt((value & 255) >>> 4) + digits.charAt(value & 15);
    }

    private static final class RandomCopyUnavailable extends RuntimeException { }

    private static final class UncopiedRandom implements RandomSource {
        private RandomCopyUnavailable unavailable() { return new RandomCopyUnavailable(); }
        @Override public RandomSource fork() { throw unavailable(); }
        @Override public PositionalRandomFactory forkPositional() { throw unavailable(); }
        @Override public void setSeed(long seed) { throw unavailable(); }
        @Override public int nextInt() { throw unavailable(); }
        @Override public int nextInt(int bound) { throw unavailable(); }
        @Override public long nextLong() { throw unavailable(); }
        @Override public boolean nextBoolean() { throw unavailable(); }
        @Override public float nextFloat() { throw unavailable(); }
        @Override public double nextDouble() { throw unavailable(); }
        @Override public double nextGaussian() { throw unavailable(); }
        @Override public void consumeCount(int count) { if (count > 0) throw unavailable(); }
    }

    /** One line per diff item; the random draw count of the header is left out (it is not part of the world). */
    public static String canonicalDiff(byte[] diff) {
        StringBuilder out = new StringBuilder(1 << 14);
        R r = new R(diff);
        out.append("magic ").append(Integer.toHexString(r.i32())).append(" v").append(r.u8()).append('\n');
        out.append("chunk ").append(r.i32()).append(' ').append(r.i32()).append('\n');
        r.i64();
        for (int k = 0; k < 9; k++) {
            int nSec = r.vi();
            for (int j = 0; j < nSec; j++) {
                int si = r.vi();
                int mode = r.u8();
                out.append("S ").append(k).append(' ').append(si).append(' ').append(mode);
                if (mode == 0) {
                    int n = r.vi();
                    out.append(' ').append(n);
                    for (int v = 0; v < n; v++) {
                        out.append(' ').append(r.u16()).append(':').append(r.vi());
                    }
                } else {
                    int n = r.vi();
                    int[] palette = new int[n];
                    for (int i = 0; i < n; i++) {
                        palette[i] = r.vi();
                    }
                    int bits = r.u8();
                    if (bits == 0) {
                        out.append(" uniform ").append(palette[0]);
                    } else {
                        int count = r.vi();
                        long[] raw = new long[count];
                        for (int i = 0; i < count; i++) {
                            raw[i] = r.i64();
                        }
                        int per = 64 / bits;
                        long mask = (1L << bits) - 1;
                        for (int i = 0; i < 4096; i++) {
                            int idx = (int) ((raw[i / per] >>> ((i % per) * bits)) & mask);
                            out.append(i == 0 ? " " : ",").append(palette[idx]);
                        }
                    }
                }
                out.append('\n');
            }
            int mask = r.u8();
            for (int t = 0; t < 8; t++) {
                if ((mask & (1 << t)) != 0) {
                    int n = r.vi();
                    out.append("H ").append(k).append(' ').append(t).append(' ').append(n);
                    for (int i = 0; i < n; i++) {
                        out.append(' ').append(Long.toHexString(r.i64()));
                    }
                    out.append('\n');
                }
            }
            int nBe = r.vi();
            for (int j = 0; j < nBe; j++) {
                int op = r.u8();
                out.append("B ").append(k).append(' ').append(op).append(' ').append(r.i32()).append(' ').append(r.i32()).append(' ')
                        .append(r.i32());
                if (op != 2) {
                    byte[] payload = r.bytes(r.vi());
                    out.append(' ');
                    for (byte b : payload) {
                        out.append(hex(b));
                    }
                }
                out.append('\n');
            }
            int nPost = r.vi();
            for (int j = 0; j < nPost; j++) {
                out.append("M ").append(k).append(' ').append(r.i32()).append(' ').append(r.i32()).append(' ').append(r.i32()).append('\n');
            }
            for (int pass = 0; pass < 2; pass++) {
                int n = r.vi();
                for (int j = 0; j < n; j++) {
                    out.append("T").append(pass).append(' ').append(k).append(' ').append(r.vi()).append(' ').append(r.i32()).append(' ')
                            .append(r.i32()).append(' ').append(r.i32()).append(' ').append(r.u8()).append('\n');
                }
            }
        }
        int nPoi = r.vi();
        for (int j = 0; j < nPoi; j++) {
            out.append("P ").append(r.i32()).append(' ').append(r.i32()).append(' ').append(r.i32()).append(' ').append(r.vi()).append(' ')
                    .append(r.vi()).append('\n');
        }
        if (r.more()) {
            out.append("TRAILING\n");
        }
        return out.toString();
    }

 }
