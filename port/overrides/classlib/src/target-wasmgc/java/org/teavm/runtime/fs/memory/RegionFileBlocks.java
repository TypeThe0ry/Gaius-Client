package org.teavm.runtime.fs.memory;

import java.util.Arrays;
import java.util.Objects;
import org.teavm.interop.PlatformMarker;
import org.teavm.runtime.fs.VirtualFileAccessor;

/** Synchronous backing store for a worker VFS region, including restore-and-adopt temporary files. */
final class RegionFileBlocks {
    static final int SHIFT = 16;
    static final int BLOCK_BYTES = 1 << SHIFT;
    private static final int MASK = BLOCK_BYTES - 1;
    private static final int HOT_BLOCKS = 4;
    private static final ThreadLocal<RegionBlockCodec> CODEC = new ThreadLocal<>();

    // A missing block represents zeros. A cold block has either a packed payload or BLOCK_BYTES
    // of raw bytes. Hot slots are ordered most-recent first and own writable buffers.
    private byte[][] cold = new byte[0][];
    private final int[] hotIndices = {-1, -1, -1, -1};
    private final byte[][] hot = new byte[HOT_BLOCKS][];
    private int size;

    private RegionFileBlocks() {
    }

    static RegionFileBlocks create(String name) {
        return enabled() && name.endsWith(".mca") ? new RegionFileBlocks() : null;
    }

    @PlatformMarker("gaius-role-singleplayer-worker")
    private static boolean enabled() {
        return true;
    }

    int length() {
        return size;
    }

    VirtualFileAccessor open(InMemoryVirtualFile owner, boolean writable, boolean append) {
        return new Accessor(owner, writable, append);
    }

    private byte[] block(int index, boolean forWrite, boolean wholeBlock) {
        int slot = 0;
        while (slot < HOT_BLOCKS && hotIndices[slot] != index) {
            slot++;
        }
        byte[] result;
        if (slot == HOT_BLOCKS) {
            byte[] stored = index < cold.length ? cold[index] : null;
            if (!forWrite && stored == null) {
                return null;
            }
            slot--;
            result = hot[slot];
            int evicted = hotIndices[slot];
            if (evicted >= 0 && cold[evicted] == null) {
                cold[evicted] = codec().pack(result);
                // The incompressible block was transferred to cold storage.
                if (cold[evicted] == result) {
                    result = null;
                }
            }
            if (result == null) {
                result = new byte[BLOCK_BYTES];
            }
            if (!wholeBlock) {
                if (stored == null) {
                    Arrays.fill(result, (byte) 0);
                } else if (stored.length == BLOCK_BYTES) {
                    System.arraycopy(stored, 0, result, 0, BLOCK_BYTES);
                } else {
                    RegionBlockCodec.unpack(stored, result);
                }
            }
        } else {
            result = hot[slot];
        }
        if (forWrite) {
            if (index >= cold.length) {
                cold = Arrays.copyOf(cold, Math.max(index + 1, cold.length + (cold.length >>> 1) + 1));
            }
            cold[index] = null;
        }
        while (slot > 0) {
            hotIndices[slot] = hotIndices[slot - 1];
            hot[slot] = hot[slot - 1];
            slot--;
        }
        hotIndices[0] = index;
        hot[0] = result;
        return result;
    }

    private static RegionBlockCodec codec() {
        RegionBlockCodec codec = CODEC.get();
        if (codec == null) {
            codec = new RegionBlockCodec();
            CODEC.set(codec);
        }
        return codec;
    }

    private final class Accessor implements VirtualFileAccessor {
        private final InMemoryVirtualFile owner;
        private int position;

        Accessor(InMemoryVirtualFile owner, boolean writable, boolean append) {
            this.owner = owner;
            if (append) {
                position = size;
            } else if (writable) {
                size = 0;
            }
        }

        @Override
        public int read(byte[] target, int offset, int count) {
            int available = Math.max(0, Math.min(size - position, count));
            if (available > 0) {
                Objects.checkFromIndexSize(offset, available, target.length);
                Objects.checkIndex(position, size);
            }
            for (int remaining = available; remaining > 0;) {
                int inBlock = position & MASK;
                int copied = Math.min(remaining, BLOCK_BYTES - inBlock);
                byte[] data = block(position >>> SHIFT, false, false);
                if (data == null) {
                    Arrays.fill(target, offset, offset + copied, (byte) 0);
                } else {
                    System.arraycopy(data, inBlock, target, offset, copied);
                }
                position += copied;
                offset += copied;
                remaining -= copied;
            }
            return available;
        }

        @Override
        public void write(byte[] source, int offset, int count) {
            Objects.checkFromIndexSize(offset, count, source.length);
            if (position < 0 || count > Integer.MAX_VALUE - position) {
                throw new IndexOutOfBoundsException();
            }
            for (int remaining = count; remaining > 0;) {
                int inBlock = position & MASK;
                int copied = Math.min(remaining, BLOCK_BYTES - inBlock);
                byte[] data = block(position >>> SHIFT, true, copied == BLOCK_BYTES);
                System.arraycopy(source, offset, data, inBlock, copied);
                position += copied;
                offset += copied;
                remaining -= copied;
            }
            size = Math.max(size, position);
            owner.modify();
        }

        @Override
        public int tell() {
            return position;
        }

        @Override
        public void seek(int position) {
            this.position = position;
        }

        @Override
        public void skip(int amount) {
            position += amount;
        }

        @Override
        public int size() {
            return size;
        }

        @Override
        public void resize(int newSize) {
            // The upstream VFS adjusts only logical EOF and keeps earlier bytes on regrowth.
            size = newSize;
            owner.modify();
        }

        @Override
        public void close() {
        }

        @Override
        public void flush() {
        }
    }
}
