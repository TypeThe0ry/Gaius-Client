// SPDX-FileCopyrightText: 2026 TypeTheory (Gaius original)
// SPDX-License-Identifier: MIT

package dev.gaius.gpu.webgpu;

/** Soft retention and allocation targets; never a limit on a live allocation. */
public final class GpuPoolSizing {
    public static final int IDLE_FRAMES = 120;
    private static final long MIB = 1024L * 1024L;

    private GpuPoolSizing() {}

    /** TLSF searches by size class, so allow for its alignment and upper bucket boundary. */
    public static long vertexHeap(long request, int alignment, int existing, int rd) {
        long padded = request + alignment + 32L;
        long need = powerOfTwo(padded);
        long target = MIB << Math.min(4, existing);
        long softLimit = MIB << Math.min(4, Math.max(0, 31 - Integer.numberOfLeadingZeros(Math.max(2, rd))));
        return Math.max(need, Math.min(target, softLimit));
    }

    /** A staging pool already recycles only signalled buffers. Reduce padding on small misses. */
    public static int stagedVertexQuantum(int request, int vanilla) {
        return Math.min(vanilla, Integer.highestOneBit(Math.max(16 * 1024, request >>> 3)));
    }

    private static long powerOfTwo(long n) {
        return n <= 1L ? 1L : Long.highestOneBit(n - 1L) << 1;
    }

    public static final class UniformWindow {
        private final int floor;
        private int lowFrames;
        private int windowHigh;
        private long earlierBlocks;
        private long peak;

        public UniformWindow(int floor) {
            this.floor = floor;
        }

        /** A write that grew the slab can leave live draw slices in the previous slab. */
        public void grew(int usedBeforeGrowth) {
            earlierBlocks += usedBeforeGrowth;
            lowFrames = 0;
            windowHigh = 0;
        }

        /** Returns a smaller capacity, or the current one. Sum split slabs before judging load. */
        public int endFrame(int used, int capacity, int rd) {
            long demand = earlierBlocks + used;
            earlierBlocks = 0;
            peak = Math.max(peak, demand);
            // Reduce speculative slack more readily when the world radius has shrunk.
            long softLimit = Math.max(floor, powerOfTwo(32L * Math.max(2, rd) * Math.max(2, rd)));
            if (capacity <= floor || demand * (capacity > softLimit ? 2 : 4) > capacity) {
                lowFrames = 0;
                windowHigh = 0;
                return capacity;
            }
            windowHigh = Math.max(windowHigh, (int) demand);
            if (++lowFrames < IDLE_FRAMES) return capacity;
            int target = (int) Math.max(floor, powerOfTwo(2L * windowHigh));
            lowFrames = 0;
            windowHigh = 0;
            return Math.min(capacity, target);
        }

        public long peakBlocks() {
            return peak;
        }
    }
}
