package dev.gaius.gpu.webgpu;

import dev.gaius.browser.HostLoop;
import dev.gaius.browser.JsArrays;
import dev.gaius.browser.JsBatch;
import dev.gaius.browser.wasm.LinearMemory;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;
import org.teavm.interop.Address;
import org.teavm.interop.Import;
import org.teavm.jso.JSBody;
import org.teavm.jso.JSFunctor;
import org.teavm.jso.JSObject;
import org.teavm.jso.typedarrays.Int8Array;

/**
 * Imports of the WebGPU glue ({@code port/web/runtime/webgpu/gpu-glue.js}, global
 * {@code GaiusWebGpu}).
 *
 * <p>Every GPU object is an integer handle into the glue's table, sizes and offsets are ints
 * (no {@code long} crosses the boundary). WasmGC data uploads use a linear-memory address and
 * length import; non-linear buffers use the JS fallback. When {@code ?jsbatch=1} is active, hot
 * void GPU commands are buffered in a reusable linear-memory Int32 command stream and replayed in
 * exact order via {@code gaiusGpu.execBatch}, direct-buffer addresses use {@code LinearMemory}
 * without creating JS views, and device/fence status is read directly from linear memory.</p>
 */
final class WebGpuGlue {
    private static final int CMD_WORDS = 16384;
    private static final int OP_PASS_COLOR = 1;
    private static final int OP_PASS_DEPTH = 2;
    private static final int OP_PASS_BEGIN = 3;
    private static final int OP_PASS_END = 4;
    private static final int OP_PASS_SUSPEND = 5;
    private static final int OP_PASS_RESUME = 6;
    private static final int OP_SET_PIPELINE = 7;
    private static final int OP_SET_VERTEX_BUFFER = 8;
    private static final int OP_SET_INDEX_BUFFER = 9;
    private static final int OP_SET_BIND_GROUP = 10;
    private static final int OP_STAGE_OFFSET = 11;
    private static final int OP_SET_BIND_GROUP_STAGED = 12;
    private static final int OP_SET_SCISSOR = 13;
    private static final int OP_DRAW = 14;
    private static final int OP_DRAW_INDEXED = 15;
    private static final int OP_DRAW_WITH_OFFSETS = 16;
    private static final int OP_DRAW_INDEXED_WITH_OFFSETS = 17;
    private static final int OP_DRAW_INDEXED_INDIRECT = 18;
    private static final int OP_DRAW_INDEXED_INDIRECT_WITH_OFFSETS = 19;
    private static final int OP_COPY_BUFFER_TO_BUFFER = 20;
    private static final int OP_BIND_BUFFER = 21;
    private static final int OP_BIND_TEXTURE = 22;
    private static final int OP_CLOSE_FENCE = 23;
    private static final int OP_DESTROY_BUFFER = 24;
    private static final int OP_DESTROY_TEXTURE = 25;
    private static final int OP_RELEASE_HANDLE = 26;
    private static final int OP_BLIT_TO_SURFACE = 27;
    private static final int OP_UPLOAD_LINEAR = 28;
    private static final int OP_ARM_FENCE_EPOCH = 29;
    private static final int OP_SUBMIT = 30;

    private static int cmdAddr;
    private static int cmdPos;
    private static int statusAddr;
    private static int gpuIndirectRequestedCache;
    private static int[] validatedPipelineGen = new int[256];

    private WebGpuGlue() {
    }

    @Import(module = "gaiusGpu", name = "execBatch")
    private static native void execBatchImport(int address, int wordCount);

    @Import(module = "gaiusGpu", name = "bindBatchStatus")
    private static native void bindBatchStatusImport(int address);

    private static void ensureBatchInitialized() {
        if (cmdAddr != 0) {
            return;
        }
        JsArrays.installLinearViews();
        cmdAddr = JsArrays.allocAligned8(CMD_WORDS * 4);
        statusAddr = JsArrays.allocAligned8(24);
        Address s = Address.fromInt(statusAddr);
        s.putInt(0);
        s.add(4).putInt(0);
        s.add(8).putInt(0);
        s.add(12).putInt(0);
        s.add(16).putInt(0);
        JsBatch.registerStatusBlock(statusAddr);
        JsBatch.registerGpuFlush(WebGpuGlue::flushBatch);
        bindBatchStatusImport(statusAddr);
    }

    static void flushBatch() {
        int count = cmdPos;
        if (count > 0) {
            cmdPos = 0;
            execBatchImport(cmdAddr, count);
        }
    }

    private static Address reserve(int words) {
        if (cmdAddr == 0) {
            ensureBatchInitialized();
        }
        if (cmdPos + words > CMD_WORDS) {
            flushBatch();
        }
        int offset = cmdPos;
        cmdPos = offset + words;
        return Address.fromInt(cmdAddr + (offset << 2));
    }

    static boolean batchFenceAvailable() {
        if (!JsBatch.enabled()) {
            return false;
        }
        if (statusAddr == 0) {
            ensureBatchInitialized();
        }
        return statusAddr != 0 && JsBatch.gpuGeneration() > 0;
    }

    static int batchGpuGeneration() {
        return JsBatch.gpuGeneration();
    }

    static void armFenceEpoch(int epoch) {
        if (JsBatch.enabled()) {
            Address p = reserve(2);
            p.putInt(OP_ARM_FENCE_EPOCH);
            p.add(4).putInt(epoch);
        }
    }

    /** Returns 1 when complete, 0 when pending, -1 on failure or device generation loss. */
    static int batchFenceStatus(int epoch, int expectedGeneration) {
        if (statusAddr == 0) {
            return -1;
        }
        int gen = JsBatch.gpuGeneration();
        if (gen != expectedGeneration) {
            return -1;
        }
        int failed = JsBatch.failedFenceEpoch();
        if (failed != 0 && failed <= epoch) {
            return -1;
        }
        return JsBatch.completedFenceEpoch() >= epoch ? 1 : 0;
    }

    private static void markPipelineValidated(int pipeline, int generation) {
        if (pipeline <= 0 || generation <= 0) {
            return;
        }
        if (pipeline >= validatedPipelineGen.length) {
            int next = validatedPipelineGen.length;
            while (next <= pipeline) {
                next <<= 1;
            }
            validatedPipelineGen = Arrays.copyOf(validatedPipelineGen, next);
        }
        validatedPipelineGen[pipeline] = generation;
    }

    // ---- device ------------------------------------------------------------------------------

    @JSBody(script = """
            var g = globalThis.GaiusWebGpu;
            return g && typeof g.state === "function" ? g.state() : 0;
            """)
    static native int state();

    /** Whether the glue still has a live device and queue (false after device.lost resolves). */
    static boolean deviceUsable() {
        if (JsBatch.enabled()) {
            int cached = JsBatch.webGpuDeviceUsable();
            if (cached >= 0) {
                return cached != 0;
            }
        }
        return deviceUsableJs();
    }

    @JSBody(script = "var g = globalThis.GaiusWebGpu; return !!(g && typeof g.deviceUsable === 'function' && g.deviceUsable());")
    private static native boolean deviceUsableJs();

    @JSBody(script = """
            var g = globalThis.GaiusWebGpu;
            return g && g.failure ? String(g.failure) : "WebGPU glue not loaded or not initialised";
            """)
    static native String failure();

    @JSBody(params = "name", script = "return globalThis.GaiusWebGpu.hasFeature(name);")
    static native boolean hasFeature(String name);

    @JSBody(params = "name", script = "return globalThis.GaiusWebGpu.hasCapability(name);")
    static native boolean hasCapability(String name);

    @JSBody(params = "name", script = "return globalThis.GaiusWebGpu.limit(name);")
    static native double limit(String name);

    @JSBody(params = "key", script = "return globalThis.GaiusWebGpu.adapterString(key);")
    static native String adapterString(String key);

    @JSBody(script = "return globalThis.GaiusWebGpu.takeMessage();")
    static native String takeMessage();

    static void releaseHandle(int handle) {
        if (handle > 0 && handle < validatedPipelineGen.length) {
            validatedPipelineGen[handle] = 0;
        }
        if (JsBatch.enabled()) {
            Address p = reserve(2);
            p.putInt(OP_RELEASE_HANDLE);
            p.add(4).putInt(handle);
            return;
        }
        releaseHandleJs(handle);
    }

    @JSBody(params = "handle", script = "globalThis.GaiusWebGpu.releaseHandle(handle);")
    private static native void releaseHandleJs(int handle);

    static double stat(String key) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return statJs(key);
    }

    @JSBody(params = "key", script = "return globalThis.GaiusWebGpu.stat(key);")
    private static native double statJs(String key);

    @Import(module = "gaiusGpu", name = "regionArenaEnabled")
    static native boolean regionArenaEnabled();

    @Import(module = "gaiusGpu", name = "regionArenaNextRetireEpoch")
    static native int regionArenaNextRetireEpoch();

    @Import(module = "gaiusGpu", name = "regionArenaCompletedEpoch")
    static native int regionArenaCompletedEpoch();

    @Import(module = "gaiusGpu", name = "regionArenaGeneration")
    static native int regionArenaGeneration();

    /** Adds {@code delta} to the glue's counter {@code key} (telemetry of the core's downgrades). */
    @JSBody(params = { "key", "delta" }, script = "globalThis.GaiusWebGpu.count(key, delta);")
    static native void count(String key, int delta);

    // ---- buffers -----------------------------------------------------------------------------

    static int createBuffer(int size, int usage, String label) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return createBufferJs(size, usage, label);
    }

    @JSBody(params = { "size", "usage", "label" },
            script = "return globalThis.GaiusWebGpu.createBuffer(size, usage, label);")
    private static native int createBufferJs(int size, int usage, String label);

    static void destroyBuffer(int handle) {
        if (JsBatch.enabled()) {
            Address p = reserve(2);
            p.putInt(OP_DESTROY_BUFFER);
            p.add(4).putInt(handle);
            return;
        }
        destroyBufferJs(handle);
    }

    @JSBody(params = "handle", script = "globalThis.GaiusWebGpu.destroyBuffer(handle);")
    private static native void destroyBufferJs(int handle);

    @Import(module = "gaiusGpu", name = "writeBuffer")
    private static native void writeBufferImport(int handle, int offset, int address, int size);

    @JSBody(params = { "handle", "offset", "data" },
            script = "globalThis.GaiusWebGpu.writeBuffer(handle, offset, data);")
    private static native void writeBufferFallback(int handle, int offset, Int8Array data);

    /**
     * Queues a write of {@code data} from its position to its limit. The length must be a
     * multiple of four.
     */
    static void writeBuffer(int handle, int offset, ByteBuffer data) {
        if (cmdPos > 0) {
            flushBatch();
        }
        int remaining = data.remaining();
        if (JsBatch.enabled()) {
            if (remaining > 0) {
                int base = LinearMemory.address(data);
                if (base != 0) {
                    writeBufferImport(handle, offset, base + data.position(), remaining);
                    return;
                }
            }
            writeBufferFallback(handle, offset, view(data));
            return;
        }
        Int8Array bytes = view(data);
        int address = linearAddress(bytes, data);
        if (address != 0) {
            writeBufferImport(handle, offset, address, remaining);
        } else {
            writeBufferFallback(handle, offset, bytes);
        }
    }

    @Import(module = "gaiusGpu", name = "upload")
    private static native void uploadImport(int handle, int offset, int address, int size);

    @JSBody(params = { "handle", "offset", "data" },
            script = "globalThis.GaiusWebGpu.upload(handle, offset, data);")
    private static native void uploadFallback(int handle, int offset, Int8Array data);

    /**
     * Uploads {@code data} (position to limit, a multiple of four bytes) ahead of the commands of
     * the next submit, through the glue's mapped staging ring (or {@code queue.writeBuffer} when
     * the ring is full).
     */
    static void upload(int handle, int offset, ByteBuffer data) {
        if (cmdPos > 0) {
            flushBatch();
        }
        int remaining = data.remaining();
        if (JsBatch.enabled()) {
            if (remaining > 0) {
                int base = LinearMemory.address(data);
                if (base != 0) {
                    uploadImport(handle, offset, base + data.position(), remaining);
                    return;
                }
            }
            uploadFallback(handle, offset, view(data));
            return;
        }
        Int8Array bytes = view(data);
        int address = linearAddress(bytes, data);
        if (address != 0) {
            uploadImport(handle, offset, address, remaining);
        } else {
            uploadFallback(handle, offset, bytes);
        }
    }

    /**
     * Queued upload for buffers whose linear-memory bytes remain immutable until the enclosing
     * {@link #submit()} completes (used by {@link TransientArena#flush()}).
     */
    static void uploadQueued(int handle, int offset, ByteBuffer data) {
        if (JsBatch.enabled()) {
            int remaining = data.remaining();
            if (remaining > 0) {
                int base = LinearMemory.address(data);
                if (base != 0) {
                    Address p = reserve(5);
                    p.putInt(OP_UPLOAD_LINEAR);
                    p.add(4).putInt(handle);
                    p.add(8).putInt(offset);
                    p.add(12).putInt(base + data.position());
                    p.add(16).putInt(remaining);
                    return;
                }
            }
        }
        upload(handle, offset, data);
    }

    static void ringConfigure(int blockSize, int dedicatedMax, int cap) {
        ringConfigureJs(blockSize, dedicatedMax, cap);
        if (JsBatch.enabled()) {
            ensureBatchInitialized();
            bindBatchStatusImport(statusAddr);
        }
    }

    @JSBody(params = { "blockSize", "dedicatedMax", "cap" },
            script = "globalThis.GaiusWebGpu.ringConfigure(blockSize, dedicatedMax, cap);")
    private static native void ringConfigureJs(int blockSize, int dedicatedMax, int cap);

    @Import(module = "gaiusGpu", name = "writeOrdered")
    private static native int writeOrderedImport(int handle, int offset, int address, int dataLength, int size);

    @JSBody(params = { "handle", "offset", "data", "size" },
            script = "return globalThis.GaiusWebGpu.writeOrdered(handle, offset, data, size);")
    private static native int writeOrderedFallback(int handle, int offset, Int8Array data, int size);

    /**
     * Copies {@code data} (position to limit) into the staging ring and encodes its copy into
     * {@code [offset, offset + size)} of the buffer on the frame's encoder; {@code size} is the
     * length rounded up to four. Returns {@code false} when the ring refuses the write.
     */
    static boolean writeOrdered(int handle, int offset, ByteBuffer data, int size) {
        if (cmdPos > 0) {
            flushBatch();
        }
        int remaining = data.remaining();
        if (JsBatch.enabled()) {
            if (remaining > 0) {
                int base = LinearMemory.address(data);
                if (base != 0) {
                    return writeOrderedImport(handle, offset, base + data.position(), remaining, size) != 0;
                }
            }
            return writeOrderedFallback(handle, offset, view(data), size) != 0;
        }
        Int8Array bytes = view(data);
        int address = linearAddress(bytes, data);
        return (address != 0
                ? writeOrderedImport(handle, offset, address, remaining, size)
                : writeOrderedFallback(handle, offset, bytes, size)) != 0;
    }

    @Import(module = "gaiusGpu", name = "copyBufferToBuffer")
    private static native void copyBufferToBufferImport(int source, int sourceOffset, int target, int targetOffset, int size);

    static void copyBufferToBuffer(int source, int sourceOffset, int target, int targetOffset, int size) {
        if (JsBatch.enabled()) {
            Address p = reserve(6);
            p.putInt(OP_COPY_BUFFER_TO_BUFFER);
            p.add(4).putInt(source);
            p.add(8).putInt(sourceOffset);
            p.add(12).putInt(target);
            p.add(16).putInt(targetOffset);
            p.add(20).putInt(size);
            return;
        }
        copyBufferToBufferImport(source, sourceOffset, target, targetOffset, size);
    }

    // ---- textures and samplers ---------------------------------------------------------------

    static int createTexture(int width, int height, int layers, int mips, String format, int usage, String label) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return createTextureJs(width, height, layers, mips, format, usage, label);
    }

    @JSBody(params = { "width", "height", "layers", "mips", "format", "usage", "label" },
            script = "return globalThis.GaiusWebGpu.createTexture(width, height, layers, mips, format, usage, label);")
    private static native int createTextureJs(int width, int height, int layers, int mips, String format, int usage, String label);

    static void destroyTexture(int handle) {
        if (JsBatch.enabled()) {
            Address p = reserve(2);
            p.putInt(OP_DESTROY_TEXTURE);
            p.add(4).putInt(handle);
            return;
        }
        destroyTextureJs(handle);
    }

    @JSBody(params = "handle", script = "globalThis.GaiusWebGpu.destroyTexture(handle);")
    private static native void destroyTextureJs(int handle);

    static int createView(int texture, int baseMip, int mipCount, boolean cube) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return createViewJs(texture, baseMip, mipCount, cube);
    }

    @JSBody(params = { "texture", "baseMip", "mipCount", "cube" },
            script = "return globalThis.GaiusWebGpu.createView(texture, baseMip, mipCount, cube);")
    private static native int createViewJs(int texture, int baseMip, int mipCount, boolean cube);

    @JSBody(params = { "texture", "mip", "layer", "x", "y", "width", "height", "bytesPerRow", "data" },
            script = "globalThis.GaiusWebGpu.writeTexture(texture, mip, layer, x, y, width, height, bytesPerRow, data);")
    private static native void writeTexture(int texture, int mip, int layer, int x, int y, int width, int height,
            int bytesPerRow, Int8Array data);

    static void writeTexture(int texture, int mip, int layer, int x, int y, int width, int height, int bytesPerRow,
            ByteBuffer data) {
        if (cmdPos > 0) {
            flushBatch();
        }
        writeTexture(texture, mip, layer, x, y, width, height, bytesPerRow, view(data));
    }

    static void copyTextureToTexture(int source, int target, int mip, int destX, int destY, int sourceX,
            int sourceY, int width, int height) {
        if (cmdPos > 0) {
            flushBatch();
        }
        copyTextureToTextureJs(source, target, mip, destX, destY, sourceX, sourceY, width, height);
    }

    @JSBody(params = { "source", "target", "mip", "destX", "destY", "sourceX", "sourceY", "width", "height" },
            script = "globalThis.GaiusWebGpu.copyTextureToTexture(source, target, mip, destX, destY, sourceX, sourceY, width, height);")
    private static native void copyTextureToTextureJs(int source, int target, int mip, int destX, int destY, int sourceX,
            int sourceY, int width, int height);

    static void copyBufferToTexture(int buffer, int offset, int bytesPerRow, int rowsPerImage, int texture,
            int mip, int layer, int x, int y, int width, int height) {
        if (cmdPos > 0) {
            flushBatch();
        }
        copyBufferToTextureJs(buffer, offset, bytesPerRow, rowsPerImage, texture, mip, layer, x, y, width, height);
    }

    @JSBody(params = { "buffer", "offset", "bytesPerRow", "rowsPerImage", "texture", "mip", "layer", "x", "y",
        "width", "height" },
            script = "globalThis.GaiusWebGpu.copyBufferToTexture(buffer, offset, bytesPerRow, rowsPerImage, texture, mip, layer, x, y, width, height);")
    private static native void copyBufferToTextureJs(int buffer, int offset, int bytesPerRow, int rowsPerImage, int texture,
            int mip, int layer, int x, int y, int width, int height);

    // ---- readback and partial clears --------------------------------------------------------

    static int readbackTexture(int texture, int mip, int layer, int x, int y, int width, int height,
            int texelBytes) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return readbackTextureJs(texture, mip, layer, x, y, width, height, texelBytes);
    }

    @JSBody(params = { "texture", "mip", "layer", "x", "y", "width", "height", "texelBytes" },
            script = "return globalThis.GaiusWebGpu.readbackTexture(texture, mip, layer, x, y, width, height, texelBytes);")
    private static native int readbackTextureJs(int texture, int mip, int layer, int x, int y, int width, int height,
            int texelBytes);

    static int readbackPoll() {
        if (cmdPos > 0) {
            flushBatch();
        }
        return readbackPollJs();
    }

    @JSBody(script = "return globalThis.GaiusWebGpu.readbackPoll();")
    private static native int readbackPollJs();

    @JSBody(params = { "id", "target" }, script = "return globalThis.GaiusWebGpu.readbackFetch(id, target);")
    private static native int readbackFetch(int id, Int8Array target);

    /**
     * Copies a completed readback into {@code target} (position to limit); returns the bytes
     * copied or -1 when the readback failed.
     */
    static int readbackFetch(int id, ByteBuffer target) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return readbackFetch(id, view(target));
    }

    static void copyTextureToBufferRows(int texture, int mip, int layer, int x, int y, int width, int height, int texelBytes,
            int buffer, int offset) {
        if (cmdPos > 0) {
            flushBatch();
        }
        copyTextureToBufferRowsJs(texture, mip, layer, x, y, width, height, texelBytes, buffer, offset);
    }

    @JSBody(params = { "texture", "mip", "layer", "x", "y", "width", "height", "texelBytes", "buffer", "offset" },
            script = "globalThis.GaiusWebGpu.copyTextureToBufferRows(texture, mip, layer, x, y, width, height, texelBytes, "
                    + "buffer, offset);")
    private static native void copyTextureToBufferRowsJs(int texture, int mip, int layer, int x, int y, int width, int height, int texelBytes,
            int buffer, int offset);

    static void clearRegion(int colorView, String colorFormat, int depthView, String depthFormat,
            boolean hasStencil, float r, float g, float b, float a, double depth, int x, int y, int width, int height) {
        if (cmdPos > 0) {
            flushBatch();
        }
        clearRegionJs(colorView, colorFormat, depthView, depthFormat, hasStencil, r, g, b, a, depth, x, y, width, height);
    }

    @JSBody(params = { "colorView", "colorFormat", "depthView", "depthFormat", "hasStencil", "r", "g", "b", "a",
        "depth", "x", "y", "width", "height" },
            script = "globalThis.GaiusWebGpu.clearRegion(colorView, colorFormat, depthView, depthFormat, hasStencil, "
                    + "r, g, b, a, depth, x, y, width, height);")
    private static native void clearRegionJs(int colorView, String colorFormat, int depthView, String depthFormat,
            boolean hasStencil, float r, float g, float b, float a, double depth, int x, int y, int width, int height);

    @JSBody(params = { "addressU", "addressV", "minFilter", "magFilter", "mipmapFilter", "anisotropy", "maxLod" },
            script = "return globalThis.GaiusWebGpu.createSampler(addressU, addressV, minFilter, magFilter, mipmapFilter, anisotropy, maxLod);")
    static native int createSampler(String addressU, String addressV, String minFilter, String magFilter,
            String mipmapFilter, int anisotropy, double maxLod);

    // ---- shaders, pipelines, bind groups -----------------------------------------------------

    @JSBody(params = { "code", "label" },
            script = "return globalThis.GaiusWebGpu.createShaderModule(code, label);")
    static native int createShaderModule(String code, String label);

    static int createPipeline(String json, String depthFormat) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return createPipelineJs(json, depthFormat);
    }

    @JSBody(params = { "json", "depthFormat" },
            script = "return globalThis.GaiusWebGpu.createPipeline(json, depthFormat);")
    private static native int createPipelineJs(String json, String depthFormat);

    @Import(module = "gaiusGpu", name = "bindBuffer")
    private static native void bindBufferImport(int binding, int buffer, int offset, int size);

    static void bindBuffer(int binding, int buffer, int offset, int size) {
        if (JsBatch.enabled()) {
            Address p = reserve(5);
            p.putInt(OP_BIND_BUFFER);
            p.add(4).putInt(binding);
            p.add(8).putInt(buffer);
            p.add(12).putInt(offset);
            p.add(16).putInt(size);
            return;
        }
        bindBufferImport(binding, buffer, offset, size);
    }

    /** {@code samplerBinding} -1: the layout has no sampler for this texture. */
    @Import(module = "gaiusGpu", name = "bindTexture")
    private static native void bindTextureImport(int binding, int view, int samplerBinding, int sampler);

    static void bindTexture(int binding, int view, int samplerBinding, int sampler) {
        if (JsBatch.enabled()) {
            Address p = reserve(5);
            p.putInt(OP_BIND_TEXTURE);
            p.add(4).putInt(binding);
            p.add(8).putInt(view);
            p.add(12).putInt(samplerBinding);
            p.add(16).putInt(sampler);
            return;
        }
        bindTextureImport(binding, view, samplerBinding, sampler);
    }

    @Import(module = "gaiusGpu", name = "createBindGroup")
    private static native int createBindGroupImport(int pipeline, int group);

    static int createBindGroup(int pipeline, int group) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return createBindGroupImport(pipeline, group);
    }

    // ---- render passes (hot path) ------------------------------------------------------------

    @Import(module = "gaiusGpu", name = "passColor")
    private static native void passColorImport(int index, int view, int clear, float r, float g, float b, float a);

    static void passColor(int index, int view, boolean clear, float r, float g, float b, float a) {
        if (JsBatch.enabled()) {
            Address p = reserve(8);
            p.putInt(OP_PASS_COLOR);
            p.add(4).putInt(index);
            p.add(8).putInt(view);
            p.add(12).putInt(clear ? 1 : 0);
            p.add(16).putInt(Float.floatToRawIntBits(r));
            p.add(20).putInt(Float.floatToRawIntBits(g));
            p.add(24).putInt(Float.floatToRawIntBits(b));
            p.add(28).putInt(Float.floatToRawIntBits(a));
            return;
        }
        passColorImport(index, view, clear ? 1 : 0, r, g, b, a);
    }

    @Import(module = "gaiusGpu", name = "passDepth")
    private static native void passDepthImport(int view, int clear, double depth, int hasStencil);

    static void passDepth(int view, boolean clear, double depth, boolean hasStencil) {
        if (JsBatch.enabled()) {
            long bits = Double.doubleToRawLongBits(depth);
            Address p = reserve(6);
            p.putInt(OP_PASS_DEPTH);
            p.add(4).putInt(view);
            p.add(8).putInt(clear ? 1 : 0);
            p.add(12).putInt((int) bits);
            p.add(16).putInt((int) (bits >>> 32));
            p.add(20).putInt(hasStencil ? 1 : 0);
            return;
        }
        passDepthImport(view, clear ? 1 : 0, depth, hasStencil ? 1 : 0);
    }

    @Import(module = "gaiusGpu", name = "passBegin")
    private static native void passBeginImport(int colorCount);

    static void passBegin(int colorCount) {
        if (JsBatch.enabled()) {
            Address p = reserve(2);
            p.putInt(OP_PASS_BEGIN);
            p.add(4).putInt(colorCount);
            return;
        }
        passBeginImport(colorCount);
    }

    @Import(module = "gaiusGpu", name = "passEnd")
    private static native void passEndImport();

    static void passEnd() {
        if (JsBatch.enabled()) {
            Address p = reserve(1);
            p.putInt(OP_PASS_END);
            return;
        }
        passEndImport();
    }

    @Import(module = "gaiusGpu", name = "passSuspend")
    private static native void passSuspendImport();

    static void passSuspend() {
        if (JsBatch.enabled()) {
            Address p = reserve(1);
            p.putInt(OP_PASS_SUSPEND);
            return;
        }
        passSuspendImport();
    }

    @Import(module = "gaiusGpu", name = "passResume")
    private static native void passResumeImport();

    static void passResume() {
        if (JsBatch.enabled()) {
            Address p = reserve(1);
            p.putInt(OP_PASS_RESUME);
            return;
        }
        passResumeImport();
    }

    static void setPipeline(int pipeline) {
        if (JsBatch.enabled()) {
            int gen = JsBatch.gpuGeneration();
            if (gen > 0 && pipeline > 0 && pipeline < validatedPipelineGen.length
                    && validatedPipelineGen[pipeline] == gen) {
                Address p = reserve(2);
                p.putInt(OP_SET_PIPELINE);
                p.add(4).putInt(pipeline);
                return;
            }
            if (cmdPos > 0) {
                flushBatch();
            }
            boolean pending = bindPipeline(pipeline);
            if (pending && HostLoop.jspi() && HostLoop.canSuspend()) {
                HostLoop.awaitHost(resume -> onPipelineValidated(pipeline, resume::run));
                pending = bindPipeline(pipeline);
            }
            if (!pending) {
                markPipelineValidated(pipeline, JsBatch.gpuGeneration());
            }
            return;
        }
        // Variants created by a pass may not have been validated during reload. Suspend the
        // render activation on first use so its draws follow validation in the same pass.
        if (bindPipeline(pipeline) && HostLoop.jspi() && HostLoop.canSuspend()) {
            HostLoop.awaitHost(resume -> onPipelineValidated(pipeline, resume::run));
            bindPipeline(pipeline);
        }
    }

    /** Returns true only when native validation is still pending. */
    @Import(module = "gaiusGpu", name = "setPipeline")
    private static native boolean bindPipeline(int pipeline);

    @JSFunctor
    private interface PipelineReady extends JSObject {
        void run();
    }

    @JSBody(params = { "pipeline", "ready" }, script =
            "globalThis.GaiusWebGpu.awaitPipelineValidation(pipeline, ready);")
    private static native void onPipelineValidated(int pipeline, PipelineReady ready);

    @Import(module = "gaiusGpu", name = "setVertexBuffer")
    private static native void setVertexBufferImport(int slot, int buffer, int offset, int size);

    static void setVertexBuffer(int slot, int buffer, int offset, int size) {
        if (JsBatch.enabled()) {
            Address p = reserve(5);
            p.putInt(OP_SET_VERTEX_BUFFER);
            p.add(4).putInt(slot);
            p.add(8).putInt(buffer);
            p.add(12).putInt(offset);
            p.add(16).putInt(size);
            return;
        }
        setVertexBufferImport(slot, buffer, offset, size);
    }

    @Import(module = "gaiusGpu", name = "setIndexBuffer")
    private static native void setIndexBufferImport(int buffer, int wide, int offset);

    static void setIndexBuffer(int buffer, boolean wide, int offset) {
        if (JsBatch.enabled()) {
            Address p = reserve(4);
            p.putInt(OP_SET_INDEX_BUFFER);
            p.add(4).putInt(buffer);
            p.add(8).putInt(wide ? 1 : 0);
            p.add(12).putInt(offset);
            return;
        }
        setIndexBufferImport(buffer, wide ? 1 : 0, offset);
    }

    @Import(module = "gaiusGpu", name = "setBindGroup")
    private static native void setBindGroupImport(int group, int bindGroup, int count, int o0, int o1, int o2, int o3);

    static void setBindGroup(int group, int bindGroup, int count, int o0, int o1, int o2, int o3) {
        if (JsBatch.enabled()) {
            Address p = reserve(8);
            p.putInt(OP_SET_BIND_GROUP);
            p.add(4).putInt(group);
            p.add(8).putInt(bindGroup);
            p.add(12).putInt(count);
            p.add(16).putInt(o0);
            p.add(20).putInt(o1);
            p.add(24).putInt(o2);
            p.add(28).putInt(o3);
            return;
        }
        setBindGroupImport(group, bindGroup, count, o0, o1, o2, o3);
    }

    @Import(module = "gaiusGpu", name = "stageOffset")
    private static native void stageOffsetImport(int index, int value);

    static void stageOffset(int index, int value) {
        if (JsBatch.enabled()) {
            Address p = reserve(3);
            p.putInt(OP_STAGE_OFFSET);
            p.add(4).putInt(index);
            p.add(8).putInt(value);
            return;
        }
        stageOffsetImport(index, value);
    }

    @Import(module = "gaiusGpu", name = "setBindGroupStaged")
    private static native void setBindGroupStagedImport(int group, int bindGroup, int count);

    static void setBindGroupStaged(int group, int bindGroup, int count) {
        if (JsBatch.enabled()) {
            Address p = reserve(4);
            p.putInt(OP_SET_BIND_GROUP_STAGED);
            p.add(4).putInt(group);
            p.add(8).putInt(bindGroup);
            p.add(12).putInt(count);
            return;
        }
        setBindGroupStagedImport(group, bindGroup, count);
    }

    @Import(module = "gaiusGpu", name = "setScissor")
    private static native void setScissorImport(int x, int y, int width, int height);

    static void setScissor(int x, int y, int width, int height) {
        if (JsBatch.enabled()) {
            Address p = reserve(5);
            p.putInt(OP_SET_SCISSOR);
            p.add(4).putInt(x);
            p.add(8).putInt(y);
            p.add(12).putInt(width);
            p.add(16).putInt(height);
            return;
        }
        setScissorImport(x, y, width, height);
    }

    @Import(module = "gaiusGpu", name = "draw")
    private static native void drawImport(int vertexCount, int instanceCount, int firstVertex, int firstInstance);

    static void draw(int vertexCount, int instanceCount, int firstVertex, int firstInstance) {
        if (JsBatch.enabled()) {
            Address p = reserve(5);
            p.putInt(OP_DRAW);
            p.add(4).putInt(vertexCount);
            p.add(8).putInt(instanceCount);
            p.add(12).putInt(firstVertex);
            p.add(16).putInt(firstInstance);
            return;
        }
        drawImport(vertexCount, instanceCount, firstVertex, firstInstance);
    }

    @Import(module = "gaiusGpu", name = "drawIndexed")
    private static native void drawIndexedImport(int indexCount, int instanceCount, int firstIndex, int baseVertex, int firstInstance);

    static void drawIndexed(int indexCount, int instanceCount, int firstIndex, int baseVertex, int firstInstance) {
        if (JsBatch.enabled()) {
            Address p = reserve(6);
            p.putInt(OP_DRAW_INDEXED);
            p.add(4).putInt(indexCount);
            p.add(8).putInt(instanceCount);
            p.add(12).putInt(firstIndex);
            p.add(16).putInt(baseVertex);
            p.add(20).putInt(firstInstance);
            return;
        }
        drawIndexedImport(indexCount, instanceCount, firstIndex, baseVertex, firstInstance);
    }

    @Import(module = "gaiusGpu", name = "drawIndexedWithOffsets")
    private static native void drawIndexedWithOffsetsImport(int bindGroup, int count, int o0, int o1, int o2, int o3, int indexCount,
            int instanceCount, int firstIndex, int baseVertex, int firstInstance);

    static void drawIndexedWithOffsets(int bindGroup, int count, int o0, int o1, int o2, int o3, int indexCount,
            int instanceCount, int firstIndex, int baseVertex, int firstInstance) {
        if (JsBatch.enabled()) {
            Address p = reserve(12);
            p.putInt(OP_DRAW_INDEXED_WITH_OFFSETS);
            p.add(4).putInt(bindGroup);
            p.add(8).putInt(count);
            p.add(12).putInt(o0);
            p.add(16).putInt(o1);
            p.add(20).putInt(o2);
            p.add(24).putInt(o3);
            p.add(28).putInt(indexCount);
            p.add(32).putInt(instanceCount);
            p.add(36).putInt(firstIndex);
            p.add(40).putInt(baseVertex);
            p.add(44).putInt(firstInstance);
            return;
        }
        drawIndexedWithOffsetsImport(bindGroup, count, o0, o1, o2, o3, indexCount, instanceCount, firstIndex, baseVertex, firstInstance);
    }

    @Import(module = "gaiusGpu", name = "drawIndexedIndirect")
    private static native void drawIndexedIndirectImport(int buffer, int offset, int drawCount);

    static void drawIndexedIndirect(int buffer, int offset, int drawCount) {
        if (JsBatch.enabled()) {
            Address p = reserve(4);
            p.putInt(OP_DRAW_INDEXED_INDIRECT);
            p.add(4).putInt(buffer);
            p.add(8).putInt(offset);
            p.add(12).putInt(drawCount);
            return;
        }
        drawIndexedIndirectImport(buffer, offset, drawCount);
    }

    @Import(module = "gaiusGpu", name = "gpuIndirectDrawIndexed")
    private static native void gpuIndirectDrawIndexedImport(int generated, int fallback, int offset, int drawCount);

    static void gpuIndirectDrawIndexed(int generated, int fallback, int offset, int drawCount) {
        if (cmdPos > 0) {
            flushBatch();
        }
        gpuIndirectDrawIndexedImport(generated, fallback, offset, drawCount);
    }

    @Import(module = "gaiusGpu", name = "gpuIndirectDrawIndexedRanges")
    private static native void gpuIndirectDrawIndexedRangesImport(int generated, int fallback, int generatedOffset,
            int fallbackOffset, int drawCount);

    static void gpuIndirectDrawIndexedRanges(int generated, int fallback, int generatedOffset,
            int fallbackOffset, int drawCount) {
        if (cmdPos > 0) {
            flushBatch();
        }
        gpuIndirectDrawIndexedRangesImport(generated, fallback, generatedOffset, fallbackOffset, drawCount);
    }

    @Import(module = "gaiusGpu", name = "gpuIndirectParityReadbackLive")
    private static native void gpuIndirectParityReadbackLiveImport(int generated, int fallback, int offset, int drawCount);

    static void gpuIndirectParityReadbackLive(int generated, int fallback, int offset, int drawCount) {
        if (cmdPos > 0) {
            flushBatch();
        }
        gpuIndirectParityReadbackLiveImport(generated, fallback, offset, drawCount);
    }

    @Import(module = "gaiusGpu", name = "gpuIndirectDrawIndexedSource")
    private static native void gpuIndirectDrawIndexedSourceImport(int buffer, int offset, int drawCount);

    static void gpuIndirectDrawIndexedSource(int buffer, int offset, int drawCount) {
        if (cmdPos > 0) {
            flushBatch();
        }
        gpuIndirectDrawIndexedSourceImport(buffer, offset, drawCount);
    }

    @Import(module = "gaiusGpu", name = "gpuIndirectRequested")
    private static native boolean gpuIndirectRequestedImport();

    static boolean gpuIndirectRequested() {
        if (JsBatch.enabled()) {
            int state = gpuIndirectRequestedCache;
            if (state == 0) {
                state = gpuIndirectRequestedImport() ? 1 : -1;
                gpuIndirectRequestedCache = state;
            }
            return state > 0;
        }
        return gpuIndirectRequestedImport();
    }

    @Import(module = "gaiusGpu", name = "gpuIndirectHiZRequested")
    static native boolean gpuIndirectHiZRequested();

    @Import(module = "gaiusGpu", name = "gpuIndirectEncodeFrustum")
    private static native boolean gpuIndirectEncodeFrustumImport(int input, int bounds, int planes, int output, int count);

    static boolean gpuIndirectEncodeFrustum(int input, int bounds, int planes, int output, int count) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return gpuIndirectEncodeFrustumImport(input, bounds, planes, output, count);
    }

    @Import(module = "gaiusGpu", name = "gpuIndirectEncodeHiZ")
    private static native boolean gpuIndirectEncodeHiZImport(int input, int projected, int hiz, int sampler, int config,
            int output, int count);

    static boolean gpuIndirectEncodeHiZ(int input, int projected, int hiz, int sampler, int config,
            int output, int count) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return gpuIndirectEncodeHiZImport(input, projected, hiz, sampler, config, output, count);
    }

    @Import(module = "gaiusGpu", name = "gpuIndirectEncodeHiZLive")
    private static native boolean gpuIndirectEncodeHiZLiveImport(int input, int projected, int output, int count);

    static boolean gpuIndirectEncodeHiZLive(int input, int projected, int output, int count) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return gpuIndirectEncodeHiZLiveImport(input, projected, output, count);
    }

    @Import(module = "gaiusGpu", name = "drawIndexedIndirectWithOffsets")
    private static native void drawIndexedIndirectWithOffsetsImport(int bindGroup, int count, int o0, int o1, int o2, int o3,
            int buffer, int offset, int drawCount);

    static void drawIndexedIndirectWithOffsets(int bindGroup, int count, int o0, int o1, int o2, int o3,
            int buffer, int offset, int drawCount) {
        if (JsBatch.enabled()) {
            Address p = reserve(10);
            p.putInt(OP_DRAW_INDEXED_INDIRECT_WITH_OFFSETS);
            p.add(4).putInt(bindGroup);
            p.add(8).putInt(count);
            p.add(12).putInt(o0);
            p.add(16).putInt(o1);
            p.add(20).putInt(o2);
            p.add(24).putInt(o3);
            p.add(28).putInt(buffer);
            p.add(32).putInt(offset);
            p.add(36).putInt(drawCount);
            return;
        }
        drawIndexedIndirectWithOffsetsImport(bindGroup, count, o0, o1, o2, o3, buffer, offset, drawCount);
    }

    @Import(module = "gaiusGpu", name = "drawWithOffsets")
    private static native void drawWithOffsetsImport(int bindGroup, int count, int o0, int o1, int o2, int o3, int vertexCount,
            int instanceCount, int firstVertex, int firstInstance);

    static void drawWithOffsets(int bindGroup, int count, int o0, int o1, int o2, int o3, int vertexCount,
            int instanceCount, int firstVertex, int firstInstance) {
        if (JsBatch.enabled()) {
            Address p = reserve(11);
            p.putInt(OP_DRAW_WITH_OFFSETS);
            p.add(4).putInt(bindGroup);
            p.add(8).putInt(count);
            p.add(12).putInt(o0);
            p.add(16).putInt(o1);
            p.add(20).putInt(o2);
            p.add(24).putInt(o3);
            p.add(28).putInt(vertexCount);
            p.add(32).putInt(instanceCount);
            p.add(36).putInt(firstVertex);
            p.add(40).putInt(firstInstance);
            return;
        }
        drawWithOffsetsImport(bindGroup, count, o0, o1, o2, o3, vertexCount, instanceCount, firstVertex, firstInstance);
    }

    @Import(module = "gaiusGpu", name = "submit")
    private static native void submitImport();

    static void submit() {
        if (JsBatch.enabled()) {
            Address p = reserve(1);
            p.putInt(OP_SUBMIT);
            flushBatch();
            return;
        }
        submitImport();
    }

    @Import(module = "gaiusGpu", name = "createFence")
    private static native int createFenceImport();

    static int createFence() {
        if (cmdPos > 0) {
            flushBatch();
        }
        return createFenceImport();
    }

    @Import(module = "gaiusGpu", name = "fenceStatus")
    static native int fenceStatus(int id);

    @Import(module = "gaiusGpu", name = "closeFence")
    private static native void closeFenceImport(int id);

    static void closeFence(int id) {
        if (JsBatch.enabled()) {
            Address p = reserve(2);
            p.putInt(OP_CLOSE_FENCE);
            p.add(4).putInt(id);
            return;
        }
        closeFenceImport(id);
    }

    // ---- surface -----------------------------------------------------------------------------

    @Import(module = "gaiusGpu", name = "configureSurface")
    private static native int configureSurfaceImport(int width, int height);

    static boolean configureSurface(int width, int height) {
        if (cmdPos > 0) {
            flushBatch();
        }
        return configureSurfaceImport(width, height) != 0;
    }

    @Import(module = "gaiusGpu", name = "acquireSurface")
    private static native int acquireSurfaceImport();

    static boolean acquireSurface() {
        if (cmdPos > 0) {
            flushBatch();
        }
        return acquireSurfaceImport() != 0;
    }

    @Import(module = "gaiusGpu", name = "blitToSurface")
    private static native void blitToSurfaceImport(int view);

    static void blitToSurface(int view) {
        if (JsBatch.enabled()) {
            Address p = reserve(2);
            p.putInt(OP_BLIT_TO_SURFACE);
            p.add(4).putInt(view);
            return;
        }
        blitToSurfaceImport(view);
    }

    @Import(module = "gaiusGpu", name = "present")
    private static native void presentImport();

    static void present() {
        if (cmdPos > 0) {
            flushBatch();
        }
        presentImport();
        if (JsBatch.enabled()) {
            JsBatch.flushFrameEnd();
        }
    }

    // ---- shader translation (D11) ------------------------------------------------------------

    @JSBody(script = "var g = globalThis.GaiusWebGpu; return !!(g && g.hasTranslator());")
    static native boolean hasTranslator();

    @JSBody(params = { "spirv", "texelBuffers", "flags" },
            script = "return globalThis.GaiusWebGpu.translateSpirv(spirv, texelBuffers, flags);")
    private static native int translateSpirv(Int8Array spirv, String texelBuffers, int flags);

    /**
     * Translates the SPIR-V module in {@code spirv} (position to limit) synchronously. Returns the
     * number of binding records, or -1 ({@link #translateError()}).
     */
    static int translateSpirv(ByteBuffer spirv, String texelBuffers, int flags) {
        return translateSpirv(view(spirv), texelBuffers, flags);
    }

    @JSBody(script = "return globalThis.GaiusWebGpu.translatedWgsl();")
    static native String translatedWgsl();

    @JSBody(script = "return globalThis.GaiusWebGpu.translatedStage();")
    static native int translatedStage();

    @JSBody(params = "index", script = "return globalThis.GaiusWebGpu.translatedWord(index);")
    static native int translatedWord(int index);

    @JSBody(script = "return String(globalThis.GaiusWebGpu.translateError);")
    static native String translateError();

    @JSBody(params = { "spirv", "texelBuffers", "flags" },
            script = "return globalThis.GaiusWebGpu.prefetchSpirv(spirv, texelBuffers, flags);")
    private static native boolean prefetchSpirv(Int8Array spirv, String texelBuffers, int flags);

    /** Hands a module to the glue's translator Worker (copied there); false without a Worker. */
    static boolean prefetchSpirv(ByteBuffer spirv, String texelBuffers, int flags) {
        ByteBuffer source = spirv;
        if (!source.isDirect()) {
            source = ByteBuffer.allocateDirect(spirv.remaining()).order(ByteOrder.nativeOrder());
            source.put(spirv.duplicate()).flip();
        }
        return prefetchSpirv(view(source), texelBuffers, flags);
    }

    // ---- byte views --------------------------------------------------------------------------

    @JSBody(params = { "target", "offset", "source" }, script = "target.set(source, offset);")
    private static native void copyBytes(Int8Array target, int offset, Int8Array source);

    /**
     * Copies {@code source} (position to limit) into {@code target} at an absolute offset of its
     * backing view (position and limit of {@code target} are ignored).
     */
    static void copyBytes(ByteBuffer target, int offset, ByteBuffer source) {
        if (JsBatch.enabled()) {
            int length = source.remaining();
            if (length == 0) {
                return;
            }
            int dstBase = LinearMemory.address(target);
            int srcBase = LinearMemory.address(source);
            if (dstBase != 0 && srcBase != 0) {
                Address.moveMemoryBlock(
                        Address.fromInt(srcBase + source.position()),
                        Address.fromInt(dstBase + offset),
                        length);
                return;
            }
        }
        copyBytes(Int8Array.fromJavaBuffer(target), offset, view(source));
    }

    /**
     * A view of {@code data} from its position to its limit. TeaVM exports a buffer's whole
     * backing view and ignores position and limit, so a non-trivial window is sliced first.
     */
    static Int8Array view(ByteBuffer data) {
        if (data.position() == 0 && data.limit() == data.capacity()) {
            return Int8Array.fromJavaBuffer(data);
        }
        return Int8Array.fromJavaBuffer(data.slice());
    }

    /**
     * The linear-memory byte address of {@code bytes} (the {@link #view} of {@code data}), or zero
     * when the buffer does not live in the module's linear memory (a heap buffer) or is empty.
     * {@code Int8Array.fromJavaBuffer} is TeaVM's Java-side conversion, not a JavaScript
     * function, so the view is made here and only the view crosses into the script.
     */
    private static int linearAddress(Int8Array bytes, ByteBuffer data) {
        if (data.remaining() == 0) {
            return 0;
        }
        return linearAddressJs(bytes);
    }

    @JSBody(params = "view", script = "var m = globalThis.__gaiusWasmMemory;"
            + "return view && m && view.buffer === m.buffer ? (view.byteOffset | 0) : 0;")
    private static native int linearAddressJs(Int8Array view);
}
