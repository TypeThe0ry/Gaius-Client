// SPDX-FileCopyrightText: 2026 TypeTheory (Gaius original)
// SPDX-License-Identifier: MIT

package dev.gaius.gpu.webgpu;

public final class GpuPoolSizingTest {
    private static final long MIB = 1_048_576L;

    public static void main(String[] args) {
        check(1 * MIB, GpuPoolSizing.vertexHeap(1, 112, 0, 8));
        check(2 * MIB, GpuPoolSizing.vertexHeap(1, 112, 1, 8));
        check(2 * MIB, GpuPoolSizing.vertexHeap(1, 112, 10, 2));
        check(8 * MIB, GpuPoolSizing.vertexHeap(1, 112, 10, 8));
        check(8 * MIB, GpuPoolSizing.vertexHeap(1, 112, 10, 12));
        check(8 * MIB, GpuPoolSizing.vertexHeap(6 * MIB, 112, 0, 2));
        check(32 * MIB, GpuPoolSizing.vertexHeap(16 * MIB, 112, 0, 2));
        check(16 * 1024, GpuPoolSizing.stagedVertexQuantum(20_000, 262_144));
        check(131_072, GpuPoolSizing.stagedVertexQuantum(1_100_000, 262_144));
        check(262_144, GpuPoolSizing.stagedVertexQuantum(8_000_000, 262_144));

        var window = new GpuPoolSizing.UniformWindow(64);
        for (int i = 1; i < GpuPoolSizing.IDLE_FRAMES; i++) {
            check(1024, window.endFrame(10, 1024, 8));
        }
        check(128, window.endFrame(40, 1024, 8));
        for (int i = 1; i < GpuPoolSizing.IDLE_FRAMES; i++) {
            check(128, window.endFrame(0, 128, 2));
        }
        window.grew(105);
        check(128, window.endFrame(10, 128, 2));
        check(115, window.peakBlocks());
        for (int i = 1; i < GpuPoolSizing.IDLE_FRAMES; i++) {
            check(128, window.endFrame(0, 128, 2));
        }
        check(64, window.endFrame(0, 128, 2));
        for (int i = 0; i < 2 * GpuPoolSizing.IDLE_FRAMES; i++) {
            check(64, window.endFrame(0, 64, 2));
        }
        var shortRd = new GpuPoolSizing.UniformWindow(64);
        var longRd = new GpuPoolSizing.UniformWindow(64);
        for (int i = 1; i < GpuPoolSizing.IDLE_FRAMES; i++) {
            check(8192, shortRd.endFrame(3000, 8192, 2));
            check(8192, longRd.endFrame(3000, 8192, 12));
        }
        // A resize to the same power of two is not useful; a smaller load can release one tier.
        check(8192, shortRd.endFrame(1000, 8192, 2));
        check(8192, longRd.endFrame(1000, 8192, 12));
        System.out.println("GPU_POOL_SIZING_OK");
    }

    private static void check(long expected, long actual) {
        if (actual != expected) throw new AssertionError(actual + " != " + expected);
    }
}
