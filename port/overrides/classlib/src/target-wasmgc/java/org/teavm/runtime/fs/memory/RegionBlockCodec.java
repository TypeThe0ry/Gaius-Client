package org.teavm.runtime.fs.memory;

import java.util.Arrays;

/** An internal LZ4-style block format. These buffers never cross the persistence boundary. */
final class RegionBlockCodec {
    private static final int BLOCK_BYTES = RegionFileBlocks.BLOCK_BYTES;
    private static final int HASH_BITS = 12;
    private static final int MIN_MATCH = 4;
    private static final int MIN_SAVING = 64;
    private final int[] matchPositions = new int[1 << HASH_BITS];
    private final byte[] output = new byte[BLOCK_BYTES + BLOCK_BYTES / 255 + 16];

    byte[] pack(byte[] block) {
        Arrays.fill(matchPositions, -1);
        int anchor = 0;
        int input = 0;
        int written = 0;
        while (input <= BLOCK_BYTES - MIN_MATCH) {
            int word = word(block, input);
            int hash = (word * 0x9E3779B1) >>> (32 - HASH_BITS);
            int match = matchPositions[hash];
            matchPositions[hash] = input;
            if (match < 0 || word(block, match) != word) {
                input++;
                continue;
            }
            int distance = input - match;
            int literalLength = input - anchor;
            int matchEnd = input + MIN_MATCH;
            int source = match + MIN_MATCH;
            while (matchEnd <= BLOCK_BYTES - 4 && word(block, source) == word(block, matchEnd)) {
                source += 4;
                matchEnd += 4;
            }
            while (matchEnd < BLOCK_BYTES && block[source] == block[matchEnd]) {
                source++;
                matchEnd++;
            }
            int extraMatch = matchEnd - input - MIN_MATCH;
            output[written++] = (byte) ((Math.min(literalLength, 15) << 4) | Math.min(extraMatch, 15));
            written = writeLength(written, literalLength);
            System.arraycopy(block, anchor, output, written, literalLength);
            written += literalLength;
            output[written++] = (byte) distance;
            output[written++] = (byte) (distance >>> 8);
            written = writeLength(written, extraMatch);
            input = matchEnd;
            anchor = matchEnd;
        }
        int tail = BLOCK_BYTES - anchor;
        output[written++] = (byte) (Math.min(tail, 15) << 4);
        written = writeLength(written, tail);
        if (written + tail > BLOCK_BYTES - MIN_SAVING) {
            return block;
        }
        System.arraycopy(block, anchor, output, written, tail);
        return Arrays.copyOf(output, written + tail);
    }

    private int writeLength(int index, int length) {
        if (length >= 15) {
            int extra = length - 15;
            while (extra >= 255) {
                output[index++] = (byte) 255;
                extra -= 255;
            }
            output[index++] = (byte) extra;
        }
        return index;
    }

    private static int word(byte[] bytes, int i) {
        return (bytes[i] & 255) | (bytes[i + 1] & 255) << 8
                | (bytes[i + 2] & 255) << 16 | bytes[i + 3] << 24;
    }

    static void unpack(byte[] packed, byte[] block) {
        int input = 0;
        int written = 0;
        while (input < packed.length) {
            int token = packed[input++] & 255;
            int literals = token >>> 4;
            if (literals == 15) {
                int extra;
                do {
                    extra = packed[input++] & 255;
                    literals += extra;
                } while (extra == 255);
            }
            System.arraycopy(packed, input, block, written, literals);
            written += literals;
            input += literals;
            if (input == packed.length) {
                break;
            }
            int distance = (packed[input] & 255) | (packed[input + 1] & 255) << 8;
            input += 2;
            int matchLength = token & 15;
            if (matchLength == 15) {
                int extra;
                do {
                    extra = packed[input++] & 255;
                    matchLength += extra;
                } while (extra == 255);
            }
            matchLength += MIN_MATCH;
            int source = written - distance;
            // Copy each available prefix, doubling the repeat span for overlapping matches.
            while (matchLength > 0) {
                int copied = Math.min(matchLength, written - source);
                System.arraycopy(block, source, block, written, copied);
                written += copied;
                matchLength -= copied;
            }
        }
        assert written == BLOCK_BYTES;
    }
}
