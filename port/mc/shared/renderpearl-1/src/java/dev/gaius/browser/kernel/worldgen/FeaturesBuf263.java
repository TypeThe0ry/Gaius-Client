package dev.gaius.browser.kernel.worldgen;

import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Arrays;

/**
 * Byte buffer of the FEATURES kernel handoff (snapshot and diff): little-endian fixed fields and LEB128 varints,
 * on a plain {@code byte[]} so that the same code can run in the Wasm server (no ByteBuffer, no streams) and so that a
 * Rust kernel decodes the frames with a dozen lines. {@link W} appends, {@link R} reads.
 */
public final class FeaturesBuf263 {
    private FeaturesBuf263() {
    }

    static byte[] sha256(byte[] data, int size) {
        try {
            var sha = MessageDigest.getInstance("SHA-256");
            sha.update(data, 0, size);
            return sha.digest();
        } catch (NoSuchAlgorithmException error) {
            throw new IllegalStateException("SHA-256 unavailable", error);
        }
    }

    /** Growable writer. */
    public static final class W {
        private byte[] data;
        private int size;

        public W(int capacity) {
            data = new byte[Math.max(capacity, 64)];
        }

        private void ensure(int extra) {
            int need = size + extra;
            if (need > data.length) {
                data = Arrays.copyOf(data, Math.max(need, data.length * 2));
            }
        }

        public int size() {
            return size;
        }

        public void u8(int v) {
            ensure(1);
            data[size++] = (byte) v;
        }

        public void u16(int v) {
            ensure(2);
            data[size++] = (byte) v;
            data[size++] = (byte) (v >>> 8);
        }

        public void i32(int v) {
            ensure(4);
            data[size++] = (byte) v;
            data[size++] = (byte) (v >>> 8);
            data[size++] = (byte) (v >>> 16);
            data[size++] = (byte) (v >>> 24);
        }

        public void i64(long v) {
            ensure(8);
            for (int i = 0; i < 8; i++) {
                data[size++] = (byte) (v >>> (8 * i));
            }
        }

        /** Unsigned LEB128 of a non-negative int. */
        public void vi(int v) {
            if (v < 0) {
                throw new IllegalArgumentException("negative handoff varint");
            }
            ensure(5);
            while ((v & ~0x7f) != 0) {
                data[size++] = (byte) ((v & 0x7f) | 0x80);
                v >>>= 7;
            }
            data[size++] = (byte) v;
        }

        public void bytes(byte[] src, int from, int length) {
            ensure(length);
            System.arraycopy(src, from, data, size, length);
            size += length;
        }

        /** Drops everything written after {@code to}. */
        public void truncate(int to) {
            size = to;
        }

        public byte[] toArray() {
            return Arrays.copyOf(data, size);
        }

        void appendSha256() {
            byte[] digest = sha256(data, size);
            bytes(digest, 0, digest.length);
        }

        /** Overwrites a previously written i32 (length prefixes). */
        public void patchI32(int at, int v) {
            data[at] = (byte) v;
            data[at + 1] = (byte) (v >>> 8);
            data[at + 2] = (byte) (v >>> 16);
            data[at + 3] = (byte) (v >>> 24);
        }
    }

    /** Reader over a byte range. */
    public static final class R {
        private final byte[] data;
        private final int start;
        private int pos;
        private final int end;

        public R(byte[] data) {
            this(data, 0, data == null ? 0 : data.length);
        }

        public R(byte[] data, int from, int to) {
            if (data == null || from < 0 || to < from || to > data.length) {
                throw new IllegalArgumentException("bad handoff buffer range");
            }
            this.data = data;
            this.start = from;
            this.pos = from;
            this.end = to;
        }

        public int pos() {
            return pos;
        }

        public void seek(int to) {
            if (to < start || to > end) {
                throw new IllegalArgumentException("bad handoff buffer position");
            }
            pos = to;
        }

        public boolean more() {
            return pos < end;
        }

        public int remaining() {
            return end - pos;
        }

        private void need(int n) {
            if (n < 0 || n > end - pos) {
                throw new IllegalStateException("handoff buffer underrun at " + pos + " (+" + n + ", end " + end + ")");
            }
        }

        public int u8() {
            need(1);
            return data[pos++] & 0xff;
        }

        public int u16() {
            need(2);
            int v = (data[pos] & 0xff) | ((data[pos + 1] & 0xff) << 8);
            pos += 2;
            return v;
        }

        public int i32() {
            need(4);
            int v = (data[pos] & 0xff) | ((data[pos + 1] & 0xff) << 8) | ((data[pos + 2] & 0xff) << 16)
                    | ((data[pos + 3] & 0xff) << 24);
            pos += 4;
            return v;
        }

        public long i64() {
            need(8);
            long v = 0;
            for (int i = 0; i < 8; i++) {
                v |= (long) (data[pos + i] & 0xff) << (8 * i);
            }
            pos += 8;
            return v;
        }

        public int vi() {
            int v = 0;
            for (int shift = 0; shift <= 28; shift += 7) {
                int b = u8();
                if (shift == 28 && (b & 0xf8) != 0) {
                    throw new IllegalStateException("bad varint at " + pos);
                }
                v |= (b & 0x7f) << shift;
                if ((b & 0x80) == 0) {
                    return v;
                }
            }
            throw new IllegalStateException("bad varint at " + pos);
        }

        public byte[] bytes(int n) {
            need(n);
            byte[] out = Arrays.copyOfRange(data, pos, pos + n);
            pos += n;
            return out;
        }

        boolean consumeEqual(int other, int n) {
            need(n);
            boolean equal = Arrays.equals(data, pos, pos + n, data, other, other + n);
            pos += n;
            return equal;
        }

        public void skip(int n) {
            need(n);
            pos += n;
        }
    }
}
