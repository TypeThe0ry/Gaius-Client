package dev.gaius.browser.kernel.worldgen;

import java.util.Arrays;
import net.minecraft.world.level.chunk.ChunkAccess;

/** Optional header of strict FEATURES results validated by the generation kernel (wire modes 3/4). */
final class FeaturesWorkerHeightmaps263 {
    private static final int MAGIC_V1 = 0x31564748; // HGV1, little endian
    private static final int MAGIC_V2 = 0x32564748; // HGV2, little endian
    private static final int HEADER_V1_BYTES = 12;
    private static final int HEADER_V2_BYTES = 16;
    static final int FLAG_HEIGHTMAPS_CHECKED = 1 << 0;
    static final int FLAG_LIGHT_REPLAY_CHECKED = 1 << 1;

    private FeaturesWorkerHeightmaps263() {}

    record Result(byte[] payload, int diffStart, int diffEnd, boolean matches, boolean lightReplayChecked) {
        byte[] diff() {
            return Arrays.copyOfRange(payload, diffStart, diffEnd);
        }
    }

    static Result unwrap(byte[] diff, ChunkAccess[] chunks) {
        if (diff == null || diff.length < HEADER_V1_BYTES + 25) return null;
        int magic = intAt(diff, 0);
        int headerBytes;
        int flags;
        if (magic == MAGIC_V1) {
            headerBytes = HEADER_V1_BYTES;
            flags = FLAG_HEIGHTMAPS_CHECKED;
        } else if (magic == MAGIC_V2) {
            if (diff.length < HEADER_V2_BYTES + 25) return null;
            headerBytes = HEADER_V2_BYTES;
            flags = intAt(diff, 12);
        } else {
            return null;
        }
        int minimum = intAt(diff, 4);
        int height = intAt(diff, 8);
        boolean boundsMatch = height >= 1 && height <= 1024 && (long) minimum + height <= Integer.MAX_VALUE;
        for (ChunkAccess chunk : chunks) {
            boundsMatch &= chunk.getMinY() == minimum && chunk.getHeight() == height;
        }
        boolean heightmapsChecked = boundsMatch && (flags & FLAG_HEIGHTMAPS_CHECKED) != 0;
        boolean lightReplayChecked = boundsMatch && (flags & FLAG_LIGHT_REPLAY_CHECKED) != 0;
        return new Result(diff, headerBytes, diff.length, heightmapsChecked, lightReplayChecked);
    }

    private static int intAt(byte[] bytes, int offset) {
        return (bytes[offset] & 255) | (bytes[offset + 1] & 255) << 8
                | (bytes[offset + 2] & 255) << 16 | bytes[offset + 3] << 24;
    }
}
