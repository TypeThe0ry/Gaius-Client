package dev.gaius.browser.kernel.worldgen;

import dev.gaius.browser.kernel.worldgen.FeaturesBuf263.R;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.WorldGenRegion;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.ProtoChunk;
import net.minecraft.world.level.chunk.status.ChunkStatus;

/** Ordered block writes to initialized neighbours whose live light engine must see the normal chunk calls. */
final class FeaturesLightReplay263 {
    private static final int MAGIC = 0x31524c46; // FLR1

    record Write(ProtoChunk chunk, BlockPos pos, BlockState state, boolean region) {
        void apply() {
            if (region) {
                chunk.setBlockState(pos, state, 0);
            } else {
                chunk.getSection(chunk.getSectionIndex(pos.getY())).setBlockState(
                        pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15, state, false);
            }
        }
    }

    record LightRead(BlockPos pos, boolean blockLight) {
        boolean matches(WorldGenRegion region) {
            return blockLight ? region.getBrightness(LightLayer.BLOCK, pos) < 10
                    : region.getRawBrightness(pos, 0) >= 13;
        }
    }

    record Result(byte[] payload, int diffStart, int diffEnd, List<Write> writes, List<LightRead> brightnessReads) {
        byte[] diff() {
            return Arrays.copyOfRange(payload, diffStart, diffEnd);
        }

        boolean matchesBrightness(WorldGenRegion region) {
            for (LightRead read : brightnessReads) {
                if (!read.matches(region)) return false;
            }
            return true;
        }

        void validate(ProtoChunk chunk, LevelChunkSection[] original, LevelChunkSection[] expected) {
            LevelChunkSection[] replay = original.clone();
            for (Write write : writes) {
                if (write.chunk() != chunk) continue;
                BlockPos pos = write.pos();
                int section = chunk.getSectionIndex(pos.getY());
                if (replay[section] == original[section]) replay[section] = original[section].copy();
                LevelChunkSection target = replay[section];
                if (!write.region() || !target.hasOnlyAir() || !write.state().is(Blocks.AIR)) {
                    target.setBlockState(pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15, write.state(), false);
                }
            }
            for (int i = 0; i < replay.length; i++) {
                if (replay[i] == expected[i]) continue;
                for (int y = 0; y < 16; y++) {
                    for (int z = 0; z < 16; z++) {
                        for (int x = 0; x < 16; x++) {
                            if (replay[i].getBlockState(x, y, z) != expected[i].getBlockState(x, y, z)) {
                                throw new IllegalArgumentException("FLR1 writes do not reproduce FDF1 blocks");
                            }
                        }
                    }
                }
            }
        }

        void apply() {
            for (Write write : writes) write.apply();
        }
    }

    private FeaturesLightReplay263() {}

    static Result decode(byte[] payload, ChunkAccess[] chunks, WorldGenRegion region) {
        return decode(payload, 0, payload == null ? 0 : payload.length, chunks, region);
    }

    static Result decode(byte[] payload, int start, int end, ChunkAccess[] chunks, WorldGenRegion region) {
        return decode(payload, start, end, chunks, region, false);
    }

    static Result decode(byte[] payload, int start, int end, ChunkAccess[] chunks, WorldGenRegion region,
            boolean allowFeaturesNeighbours) {
        if (payload == null || start < 0 || end < start || end > payload.length || end - start < 8) {
            throw new IllegalArgumentException("missing FLR1 footer");
        }
        int length = end - start;
        R footer = new R(payload, end - 8, end);
        int diffLength = footer.i32();
        if (footer.i32() != MAGIC || diffLength < 21 || diffLength >= length - 8) {
            throw new IllegalArgumentException("invalid FLR1 footer");
        }
        int diffEnd = start + diffLength;
        R trailer = new R(payload, diffEnd, end - 8);
        int count = trailer.vi();
        if (count < 0 || count > trailer.remaining() / 14) throw new IllegalArgumentException("invalid FLR1 write count");
        var ids = region.getLevel().palettedContainerFactory().blockStatesStrategy().globalMap();
        List<Write> writes = new ArrayList<>(count);
        int cx = chunks[4].getPos().x();
        int cz = chunks[4].getPos().z();
        for (int i = 0; i < count; i++) {
            BlockPos pos = readPos(trailer);
            int x = (pos.getX() >> 4) - cx;
            int z = (pos.getZ() >> 4) - cz;
            if (x < -1 || x > 1 || z < -1 || z > 1) throw new IllegalArgumentException("FLR1 write outside window");
            ChunkAccess chunk = chunks[(z + 1) * 3 + x + 1];
            int id = trailer.vi();
            BlockState state = ids.byId(id);
            int mode = trailer.u8();
            if (!(chunk instanceof ProtoChunk proto)
                    || chunk.isOutsideBuildHeight(pos.getY()) || state == null || ids.getId(state) != id || mode > 1) {
                throw new IllegalArgumentException("invalid FLR1 write");
            }
            ChunkStatus persisted = chunk.getPersistedStatus();
            if (persisted == ChunkStatus.INITIALIZE_LIGHT) {
                writes.add(new Write(proto, pos, state, mode != 0));
            } else if (!(allowFeaturesNeighbours && chunk != chunks[4] && persisted == ChunkStatus.FEATURES)) {
                throw new IllegalArgumentException("invalid FLR1 write");
            }
        }
        int reads = trailer.vi();
        if (reads < 0 || reads != trailer.remaining() / 13 || trailer.remaining() % 13 != 0) {
            throw new IllegalArgumentException("invalid FLR1 brightness count");
        }
        List<LightRead> positions = new ArrayList<>(reads);
        for (int i = 0; i < reads; i++) {
            BlockPos pos = readPos(trailer);
            int mode = trailer.u8();
            if (mode > 1 || Math.abs((long) (pos.getX() >> 4) - cx) > 1 || Math.abs((long) (pos.getZ() >> 4) - cz) > 1
                    || chunks[4].isOutsideBuildHeight(pos.getY())) {
                throw new IllegalArgumentException("FLR1 brightness read outside window");
            }
            positions.add(new LightRead(pos, mode != 0));
        }
        return new Result(payload, start, diffEnd, writes, positions);
    }

    private static BlockPos readPos(R r) {
        return new BlockPos(r.i32(), r.i32(), r.i32());
    }
}
