package dev.gaius.gpu.webgpu;

public final class CoreFence implements AutoCloseable {
    private final int handle;
    private final int generation;
    private final boolean batched;
    private boolean closed;

    CoreFence(int handle) {
        this.handle = handle;
        this.generation = 0;
        this.batched = false;
    }

    CoreFence(int epoch, int generation, boolean batched) {
        this.handle = epoch;
        this.generation = generation;
        this.batched = batched;
    }

    public boolean isComplete() {
        if (this.closed) {
            throw new IllegalStateException("Fence already closed");
        }
        int status = this.batched
                ? WebGpuGlue.batchFenceStatus(this.handle, this.generation)
                : WebGpuGlue.fenceStatus(this.handle);
        if (status < 0) {
            throw new IllegalStateException("WebGPU fence completion failed");
        }
        return status > 0;
    }

    @Override
    public void close() {
        if (!this.closed) {
            this.closed = true;
            if (!this.batched) {
                WebGpuGlue.closeFence(this.handle);
            }
        }
    }
}
