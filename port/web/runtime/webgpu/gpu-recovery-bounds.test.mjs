import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import vm from "node:vm";

const source = readFileSync(process.env.GPU_GLUE_SOURCE || new URL("gpu-glue.js", import.meta.url), "utf8");

async function fixture({deferRecovery = false, deferDevice = false, deferValidation = false, failRebuild = false, shadowMiB, autoRecover, recoverMode = "replay", canAutoRecover} = {}) {
  const devices = [];
  let resolveAdapter;
  let adapterRequests = 0;
  let resolveDevice, resolveValidation, rejectValidation, deviceRequested, validationRequested;
  const devicePending = new Promise(resolve => { deviceRequested = resolve; });
  const validationPending = new Promise(resolve => { validationRequested = resolve; });
  const makeDevice = () => {
    let resolveLost;
    const listeners = new Map();
    const device = {
      features: new Set(), limits: {}, destroyed: false, uploads: [], copies: [], bufferWrites: [], bufferCopies: [], shaders: [], bindGroups: [],
      lost: new Promise(resolve => { resolveLost = resolve; }),
      queue: {writeBuffer(target, offset, data, sourceOffset = 0, size) {
        device.bufferWrites.push({target, offset, data: Uint8Array.from(ArrayBuffer.isView(data) ? data
          : new Uint8Array(data, sourceOffset, size))});
      }, writeTexture(target, data, layout, extent) {
        device.uploads.push({target, data: Uint8Array.from(data), layout, extent});
      }, submit() {},
        onSubmittedWorkDone: () => Promise.resolve()},
      createBuffer: descriptor => {
        if (failRebuild && devices.length > 1) throw new Error("injected rebuild failure");
        let mapped = descriptor.mappedAtCreation ? new ArrayBuffer(descriptor.size) : null;
        return {descriptor, getMappedRange: () => mapped, unmap() { mapped = null; }, destroy() {},
          mapAsync() { mapped = new ArrayBuffer(descriptor.size); return Promise.resolve(); }};
      },
      createTexture: descriptor => ({descriptor, createView: () => ({}), destroy() {}}),
      createCommandEncoder: () => ({copyBufferToTexture(...args) { device.copies.push(args); },
        copyBufferToBuffer(...args) { device.bufferCopies.push(args); },
        copyTextureToTexture() {}, finish: () => ({})}),
      createSampler: descriptor => ({descriptor}),
      createBindGroup(descriptor) {
        for (const {resource} of descriptor.entries) {
          if (!resource || (Object.hasOwn(resource, "buffer") && !resource.buffer)) {
            throw new TypeError("The provided value is not of type 'GPUBufferBinding'.");
          }
        }
        const group = {descriptor, device};
        device.bindGroups.push(group);
        return group;
      },
      createBindGroupLayout: descriptor => ({descriptor}),
      createPipelineLayout: descriptor => ({descriptor}),
      createShaderModule: descriptor => {
        const module = {descriptor, device};
        device.shaders.push(module);
        return module;
      },
      createRenderPipeline: descriptor => ({descriptor}),
      pushErrorScope() {}, popErrorScope() {
        if (!deferValidation || devices.length === 1) return Promise.resolve(null);
        validationRequested();
        return new Promise((resolve, reject) => { resolveValidation = resolve; rejectValidation = reject; });
      },
      addEventListener(name, listener) { listeners.set(name, listener); },
      emitError() { listeners.get("uncapturederror")?.({error: {type: "internal", message: "test"}}); },
      destroy() { this.destroyed = true; resolveLost({reason: "destroyed", message: "test"}); },
    };
    devices.push(device);
    return device;
  };
  const adapter = {info: {}, features: new Set(), limits: {}, requestDevice: async () => {
    const device = makeDevice();
    if (!deferDevice || devices.length === 1) return device;
    deviceRequested();
    return new Promise(resolve => { resolveDevice = () => resolve(device); });
  }};
  const canvas = {width: 4, height: 4, getContext: () => ({configure() {}, unconfigure() {}})};
  const memoryConfig = {};
  if (shadowMiB !== undefined) memoryConfig.gaiusGpuShadowMiB = shadowMiB;
  if (autoRecover !== undefined) memoryConfig.gaiusAutoRecover = autoRecover;
  if (recoverMode !== null) memoryConfig.gaiusRecoverMode = recoverMode;
  const search = shadowMiB === undefined ? "" : `?gaiusGpuShadowMiB=${shadowMiB}`;
  const context = vm.createContext({console, URL, URLSearchParams, Uint8Array, Int32Array, Set, Map, WeakMap,
    ...(Object.keys(memoryConfig).length ? {__gaiusMemoryConfig: memoryConfig} : {}),
    setTimeout, clearTimeout, performance, __gaiusWasmMemory: {buffer: new ArrayBuffer(4096)}, location: {href: `https://example.test/${search}`, search},
    __gaiusCanvasHost: {current: () => canvas},
    ...(canAutoRecover === undefined ? {} : {__gaiusCanAutoRecover: () => canAutoRecover}),
    navigator: {gpu: {getPreferredCanvasFormat: () => "bgra8unorm", requestAdapter() {
      adapterRequests++;
      if (deferRecovery && adapterRequests > 1) return new Promise(resolve => { resolveAdapter = resolve; });
      return Promise.resolve(adapter);
    }}},
  });
  vm.runInContext(source, context);
  const gpu = context.GaiusWebGpu;
  assert.equal(await gpu.init(canvas), true);
  gpu.ringConfigure(256, 256, 1024);
  assert.equal(gpu.configureSurface(4, 4), true);
  return {context, gpu, devices, releaseAdapter: () => resolveAdapter(adapter),
    devicePending, validationPending, releaseDevice: () => resolveDevice(),
    releaseValidation: error => error === "reject" ? rejectValidation(new Error("late validation rejection")) : resolveValidation(error)};
}

test("texture upload accepts a padded row without trailing padding", async () => {
  const {context, gpu} = await fixture();
  try {
    const buffer = gpu.createBuffer(260, 0x0c, "two rows");
    gpu.writeBuffer(buffer, 0, new Uint8Array(260));
    const texture = gpu.createTexture(1, 2, 1, 1, "rgba8unorm", 0x06, "target");
    context.testBuffer = buffer;
    context.testTexture = texture;
    // A 256-byte row pitch needs 256 + 4 source bytes for two RGBA texels.
    vm.runInContext("GaiusWebGpu.copyBufferToTexture(testBuffer, 0, 256, 2, testTexture, 0, 0, 0, 0, 1, 2)",
      context, {timeout: 200});
  } finally { gpu.terminate("test complete"); }
});

test("termination cannot be undone by a pending adapter request", async () => {
  const {gpu, devices, releaseAdapter} = await fixture({deferRecovery: true});
  try {
    gpu.loseDevice();
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(gpu.recovering, true);
    gpu.terminate("document unloaded");
    releaseAdapter();
    await gpu.whenRecovered();
    assert.equal(gpu.device, null, "late recovery must not publish a new device after termination");
    assert.notEqual(gpu.state(), 2, "terminated glue must stay unavailable");
    assert.ok(devices.slice(1).every(device => device.destroyed), "late replacement devices must be destroyed");
  } finally { for (const device of devices) device.destroy(); }
});

test("error recovery releases the replaced live device", async () => {
  const {gpu, devices} = await fixture();
  try {
    devices[0].emitError();
    assert.equal(await gpu.whenRecovered(), true);
    assert.equal(devices[0].destroyed, true, "a replaced device must not remain live");
  } finally { gpu.terminate("test complete"); for (const device of devices) device.destroy(); }
});

for (const [format, texelBytes, width, height, offset] of [
  ["rgba8unorm", 4, 1, 2, 0], ["r8unorm", 1, 3, 3, 4],
  ["rgba16float", 8, 2, 2, 65528], ["rgba8unorm", 4, 1, 1, 0],
]) {
  test(`padded upload replays exact texels: ${format} ${width}x${height} at ${offset}`, async () => {
    const {gpu, devices} = await fixture();
    try {
      const rowBytes = width * texelBytes, pitch = 256;
      const coveredEnd = offset + (height - 1) * pitch + rowBytes;
      const size = Math.ceil(coveredEnd / 4) * 4;
      const bytes = Uint8Array.from({length: size}, (_, i) => (i * 13 + 7) & 255);
      const buffer = gpu.createBuffer(size, 0x0c, "exact upload extent");
      gpu.writeBuffer(buffer, 0, bytes);
      const texture = gpu.createTexture(width, height, 1, 1, format, 0x06, "exact texture");
      gpu.copyBufferToTexture(buffer, offset, pitch, height, texture, 0, 0, 0, 0, width, height);
      assert.equal(devices[0].copies.length, 1, "the native upload must still be encoded");
      gpu.submit();
      gpu.loseDevice();
      await Promise.resolve();
      assert.equal(await gpu.whenRecovered(), true, gpu.failure);
      assert.equal(devices[1].uploads.length, 1);
      const upload = devices[1].uploads[0];
      assert.deepEqual(upload.data, bytes.slice(offset, coveredEnd), "replay retains the exact covered byte range");
      for (let row = 0; row < height; row++) {
        assert.deepEqual(upload.data.slice(row * upload.layout.bytesPerRow, row * upload.layout.bytesPerRow + rowBytes),
          bytes.slice(offset + row * pitch, offset + row * pitch + rowBytes));
      }
    } finally { gpu.terminate("test complete"); }
  });
}

test("out-of-bounds shadow reads fail closed without looping", async () => {
  const {context, gpu, devices} = await fixture();
  try {
    let requested = null;
    context.__gaiusAutoRecover = (reason) => { requested = reason; throw new Error("save blocked"); };
    context.testBuffer = gpu.createBuffer(260, 0x0c, "short buffer");
    gpu.writeBuffer(context.testBuffer, 0, new Uint8Array(260));
    context.testTexture = gpu.createTexture(2, 2, 1, 1, "rgba8unorm", 0x06, "unreplayable texture");
    vm.runInContext("GaiusWebGpu.copyBufferToTexture(testBuffer, 0, 256, 2, testTexture, 0, 0, 0, 0, 2, 2)",
      context, {timeout: 1000});
    gpu.submit();
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), false, "an invalid upload cannot become a partial recovery image");
    assert.equal(devices.length, 1, "invalid uploads skip in-place replay");
    assert.match(requested, /destroyed/);
    assert.match(gpu.failure, /save blocked/);
  } finally { gpu.terminate("test complete"); }
});

test("replay mode retains the default 384 MiB shadow and replays without saving", async () => {
  const {context, gpu, devices} = await fixture({canAutoRecover: true});
  try {
    assert.deepEqual({...gpu.stats.memoryConfig}, {
      gaiusTintDrop: true,
      gaiusPoolGrow: true,
      gaiusAutoRecover: true,
      gaiusRecoverMode: "replay",
      gaiusGpuShadowMiB: 384,
    });
    let autoRecoverCalls = 0;
    context.__gaiusAutoRecover = () => { autoRecoverCalls++; return true; };
    const buffer = gpu.createBuffer(16, 0x0c, "replayable-buffer");
    gpu.writeBuffer(buffer, 0, Uint8Array.from([1, 2, 3, 4]));
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true, gpu.failure);
    assert.equal(autoRecoverCalls, 0, "replayable default shadow=384 must not trigger save-and-reload");
    assert.equal(gpu.waitingForRecoveryReload, false);
    assert.equal(devices.length, 2, "in-place recovery requests a replacement device");
    assert.equal(gpu.stat("deviceRecoveries"), 1);
  } finally { gpu.terminate("test complete"); }
});

test("default reload mode saves an eligible world without requesting a replacement device", async () => {
  const {context, gpu, devices} = await fixture({recoverMode: null, canAutoRecover: true});
  try {
    assert.equal(gpu.stats.memoryConfig.gaiusRecoverMode, "reload");
    assert.equal(gpu.stats.memoryConfig.gaiusGpuShadowMiB, 384);
    const reasons = [];
    context.__gaiusAutoRecover = reason => { reasons.push(reason); return true; };
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true, gpu.failure);
    assert.equal(reasons.length, 1);
    assert.match(reasons[0], /reload mode/);
    assert.equal(gpu.waitingForRecoveryReload, true);
    assert.equal(gpu.stat("deviceRecoveries"), 0);
    assert.equal(devices.length, 1);
  } finally { gpu.terminate("test complete"); }
});

for (const configuration of [{canAutoRecover: false}, {canAutoRecover: true, autoRecover: false}]) {
  test(`reload mode can still replay with ${JSON.stringify(configuration)}`, async () => {
    const {context, gpu, devices} = await fixture({recoverMode: "reload", ...configuration});
    try {
      context.__gaiusAutoRecover = () => { throw new Error("unexpected save request"); };
      gpu.loseDevice();
      await Promise.resolve();
      assert.equal(await gpu.whenRecovered(), true, gpu.failure);
      assert.equal(gpu.stat("deviceRecoveries"), 1);
      assert.equal(devices.length, 2);
    } finally { gpu.terminate("test complete"); }
  });
}

test("shadow-off recovery delegates before requesting an adapter", async () => {
  const {context, gpu, devices} = await fixture({shadowMiB: 0, autoRecover: true});
  try {
    assert.equal(gpu.stats.memoryConfig.gaiusGpuShadowMiB, 0);
    assert.equal(gpu.stats.memoryConfig.gaiusAutoRecover, true);
    let calls = 0;
    context.__gaiusAutoRecover = () => { calls++; return true; };
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true);
    assert.equal(calls, 1);
    assert.equal(gpu.waitingForRecoveryReload, true);
    assert.equal(devices.length, 1);
  } finally { gpu.terminate("test complete"); }
});

test("AutoRecover=0 keeps default shadow cap at 384 MiB and never delegates", async () => {
  const {context, gpu, devices} = await fixture({autoRecover: false});
  try {
    assert.equal(gpu.stats.memoryConfig.gaiusGpuShadowMiB, 384);
    assert.equal(gpu.stats.memoryConfig.gaiusAutoRecover, false);
    let calls = 0;
    context.__gaiusAutoRecover = () => { calls++; return true; };
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true, gpu.failure);
    assert.equal(calls, 0);
    assert.equal(devices.length, 2);
  } finally { gpu.terminate("test complete"); }
});

test("termination destroys a device arriving from a pending requestDevice", async () => {
  const {gpu, devices, devicePending, releaseDevice} = await fixture({deferDevice: true});
  try {
    gpu.loseDevice();
    await devicePending;
    gpu.terminate("document unloaded");
    releaseDevice();
    assert.equal(await gpu.whenRecovered(), false);
    assert.equal(gpu.device, null);
    assert.equal(gpu.recovering, false);
    assert.equal(devices[1].destroyed, true);
    assert.equal(gpu.stat("deviceRecoveryFailures"), 0, "teardown is not a recovery failure");
  } finally { gpu.terminate("test complete"); for (const device of devices) device.destroy(); }
});

for (const rejectValidation of [false, true, "reject"]) {
  test(`termination during pipeline rebuild ignores late validation (error=${rejectValidation})`, async () => {
    const {gpu, devices, validationPending, releaseValidation} = await fixture({deferValidation: true});
    try {
      gpu.pipelineMode = "eager";
      const vs = gpu.createShaderModule("@vertex fn main() -> @builtin(position) vec4f { return vec4f(0.0); }", "vs");
      const fs = gpu.createShaderModule("@fragment fn main() -> @location(0) vec4f { return vec4f(1.0); }", "fs");
      gpu.createPipeline(JSON.stringify({label: "pipeline", vs, fs, vsEntry: "main", fsEntry: "main",
        buffers: [], targets: [{format: "rgba8unorm", mask: 15}], topology: "triangle-list", cull: false,
        depth: null, layout: []}), "");
      gpu.loseDevice();
      await validationPending;
      gpu.terminate("document unloaded");
      releaseValidation(rejectValidation === "reject" ? "reject" : rejectValidation ? {message: "late validation error"} : null);
      assert.equal(await gpu.whenRecovered(), false);
      assert.equal(gpu.device, null);
      assert.notEqual(gpu.state(), 2);
      assert.equal(devices[1].destroyed, true);
      assert.equal(gpu.stat("deviceRecoveries"), 0);
      assert.equal(gpu.stat("deviceRecoveryFailures"), 0);
    } finally { gpu.terminate("test complete"); for (const device of devices) device.destroy(); }
  });
}

test("failed resource replay with default shadows delegates once after releasing the replacement", async () => {
  const {context, gpu, devices} = await fixture({failRebuild: true});
  try {
    const reasons = [];
    context.__gaiusAutoRecover = (reason) => {
      assert.equal(gpu.device, null);
      assert.equal(devices[1].destroyed, true);
      reasons.push(reason);
      return true;
    };
    gpu.createBuffer(4, 0x0c, "rebuild failure");
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true);
    assert.equal(gpu.waitingForRecoveryReload, true);
    assert.equal(reasons.length, 1);
    assert.match(reasons[0], /resource replay failed: injected rebuild failure/);
    assert.equal(gpu.stat("deviceRecoveries"), 0);
  } finally { gpu.terminate("test complete"); for (const device of devices) device.destroy(); }
});

test("AutoRecover=0 destroys a failed replacement without saving or reloading", async () => {
  const {context, gpu, devices} = await fixture({failRebuild: true, autoRecover: false});
  let calls = 0;
  context.__gaiusAutoRecover = () => { calls++; return true; };
  try {
    gpu.createBuffer(4, 0x0c, "rebuild failure");
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), false);
    assert.equal(devices[1].destroyed, true);
    assert.equal(gpu.device, null);
    assert.equal(gpu.stat("deviceRecoveryFailures"), 1);
    assert.equal(calls, 0);
  } finally { gpu.terminate("test complete"); for (const device of devices) device.destroy(); }
});

test("repeated validation recovery releases old devices and ignores their callbacks", async () => {
  const {gpu, devices} = await fixture();
  try {
    for (let i = 0; i < 3; i++) {
      devices[i].emitError();
      assert.equal(await gpu.whenRecovered(), true, gpu.failure);
      assert.equal(devices[i].destroyed, true);
      assert.equal(devices[i + 1].destroyed, false);
      const attempts = gpu.stat("deviceRecoveryAttempts");
      devices[i].emitError();
      devices[i].destroy();
      await Promise.resolve();
      assert.equal(gpu.device, devices[i + 1]);
      assert.equal(gpu.stat("deviceRecoveryAttempts"), attempts);
      assert.equal(gpu.recovering, false);
    }
    assert.equal(gpu.stat("deviceRecoveries"), 3);
  } finally { gpu.terminate("test complete"); }
});

test("failed validation recovery releases both devices", async () => {
  const {gpu, devices} = await fixture({failRebuild: true, autoRecover: false});
  try {
    gpu.createBuffer(4, 0x0c, "rebuild failure");
    devices[0].emitError();
    assert.equal(await gpu.whenRecovered(), false);
    assert.equal(devices.length, 2);
    assert.ok(devices.every(device => device.destroyed));
    assert.equal(gpu.device, null);
  } finally { gpu.terminate("test complete"); }
});

test("gaius transient buffers skip shadow copies and still recover empty", async () => {
  const {gpu, devices} = await fixture();
  try {
    const transient = gpu.createBuffer(64, 0x0c, "gaius transient");
    gpu.writeBuffer(transient, 0, new Uint8Array(64).fill(0x5a));
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true, gpu.failure);
    assert.equal(devices[1].uploads.length, 0, "transient buffer must not replay stale frame data");
  } finally { gpu.terminate("test complete"); }
});

test("narrow-row copyBufferToTexture batches into one aligned copy with exact pixels and recovery", async () => {
  const {gpu, devices} = await fixture();
  try {
    gpu.ringConfigure(4096, 4096, 8192);
    const width = 4, height = 3, bpp = 4, rowBytes = width * bpp; // 16 bytes/row (< 256)
    const bytes = Uint8Array.from({length: rowBytes * height}, (_, i) => (i * 17 + 3) & 255);
    const buffer = gpu.createBuffer(bytes.length, 0x0c, "narrow sprite");
    gpu.writeBuffer(buffer, 0, bytes);
    const texture = gpu.createTexture(width, height, 1, 1, "rgba8unorm", 0x06, "narrow target");
    gpu.copyBufferToTexture(buffer, 0, rowBytes, height, texture, 0, 0, 0, 0, width, height);
    assert.equal(devices[0].copies.length, 1, "narrow-row copy must batch into a single command");
    assert.equal(gpu.stats.textureCopyBatched, 1);
    assert.equal(gpu.stats.textureCopyRows, 0);
    const [layout, dest, extent] = devices[0].copies[0];
    assert.equal(layout.bytesPerRow, 256);
    assert.equal(layout.rowsPerImage, height);
    assert.deepEqual({...extent}, {width, height, depthOrArrayLayers: 1});
    // Check staging buffer bytes for every row
    const stagedView = new Uint8Array(layout.buffer.getMappedRange());
    for (let r = 0; r < height; r++) {
      assert.deepEqual(
        Array.from(stagedView.subarray(layout.offset + r * 256, layout.offset + r * 256 + rowBytes)),
        Array.from(bytes.subarray(r * rowBytes, r * rowBytes + rowBytes)),
        `staged row ${r} must be byte-exact`);
    }
    // Only submitted copies enter the recovery journal.
    gpu.submit();
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true, gpu.failure);
    assert.equal(devices[1].uploads.length, 1);
    assert.deepEqual(Array.from(devices[1].uploads[0].data), Array.from(bytes));
  } finally { gpu.terminate("test complete"); }
});

test("TintDrop rebuilds both released shader modules from WGSL without delegating recovery", async () => {
  const {context, gpu, devices} = await fixture();
  try {
    let delegated = 0;
    context.__gaiusAutoRecover = () => { delegated++; return true; };
    const vsCode = "@vertex fn main() -> @builtin(position) vec4f { return vec4f(0.0); }";
    const fsCode = "@fragment fn main() -> @location(0) vec4f { return vec4f(1.0); }";
    assert.equal(gpu.stats.memoryConfig.gaiusTintDrop, true);
    gpu.pipelineMode = "eager";
    const vs = gpu.createShaderModule(vsCode, "release-vertex");
    const fs = gpu.createShaderModule(fsCode, "release-fragment");
    const pipeline = gpu.createPipeline(JSON.stringify({label: "tintdrop-replay", vs, fs, vsEntry: "main", fsEntry: "main",
      buffers: [], targets: [{format: "rgba8unorm", mask: 15}], topology: "triangle-list", cull: false,
      depth: null, layout: []}), "");
    assert.ok(pipeline > 0);
    assert.equal(gpu.debugObject(vs).module, null);
    assert.equal(gpu.debugObject(fs).module, null);
    assert.equal(gpu.stats.shaderModulesLive, 0);
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true);
    assert.equal(delegated, 0);
    assert.equal(gpu.stat("deviceRecoveries"), 1);
    assert.deepEqual(devices[1].shaders.map(module => module.descriptor.code), [vsCode, fsCode]);
    assert.equal(gpu.debugObject(pipeline).pipeline.descriptor.vertex.module.device, devices[1]);
    assert.equal(gpu.debugObject(vs).module, null);
    assert.equal(gpu.debugObject(fs).module, null);
    assert.equal(gpu.stats.shaderModulesLive, 0);
  } finally { gpu.terminate("test complete"); }
});

test("PoolGrow replays a replacement buffer after copying the old pool across an unwritten page", async () => {
  const {context, gpu, devices} = await fixture();
  try {
    let delegated = 0;
    context.__gaiusAutoRecover = () => { delegated++; return true; };
    assert.equal(gpu.stats.memoryConfig.gaiusPoolGrow, true);
    const page = 65536, usage = 0x4c; // UNIFORM | COPY_SRC | COPY_DST
    const old = gpu.createBuffer(page * 3, usage, "Dynamic Transforms UBO");
    const grown = gpu.createBuffer(page * 4, usage, "Dynamic Transforms UBO grown");
    gpu.writeBuffer(old, 0, Uint8Array.of(1, 2, 3, 4));
    gpu.writeBuffer(old, page * 2, Uint8Array.of(5, 6, 7, 8));
    gpu.writeBuffer(grown, page, Uint8Array.of(0xff, 0xff, 0xff, 0xff));
    gpu.copyBufferToBuffer(old, 0, grown, 0, page * 3);
    assert.equal(devices[0].bufferCopies.length, 1);
    gpu.writeBuffer(grown, page * 3, Uint8Array.of(9, 10, 11, 12));
    gpu.submit();
    gpu.destroyBuffer(old);
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true);
    assert.equal(delegated, 0);
    assert.equal(gpu.stat("deviceRecoveries"), 1);
    const writes = devices[1].bufferWrites;
    const rebuilt = new Uint8Array(page * 4);
    for (const {target, offset, data} of writes) {
      assert.equal(target, gpu.debugObject(grown));
      rebuilt.set(data, offset);
    }
    const expected = new Uint8Array(page * 4);
    expected.set([1, 2, 3, 4]);
    expected.set([5, 6, 7, 8], page * 2);
    expected.set([9, 10, 11, 12], page * 3);
    assert.deepEqual(rebuilt, expected);
  } finally { gpu.terminate("test complete"); }
});


test("deferred transient uploads replay textures and preserve dependent copy command order", async () => {
  const {context, gpu, devices} = await fixture();
  try {
    let delegated = 0;
    context.__gaiusAutoRecover = () => { delegated++; return true; };
    const staging = gpu.createBuffer(16, 0x1fc, "gaius transient");
    const src = gpu.createTexture(1, 1, 1, 1, "rgba8unorm", 0x07, "transient image");
    const dst = gpu.createTexture(1, 1, 1, 1, "rgba8unorm", 0x07, "image copy");
    gpu.copyBufferToTexture(staging, 4, 4, 1, src, 0, 0, 0, 0, 1, 1);
    gpu.copyTextureToTexture(src, dst, 0, 0, 0, 0, 0, 1, 1);
    // CoreEncoder encodes both copies before TransientArena.flush() uploads their source.
    gpu.upload(staging, 4, Uint8Array.of(1, 2, 3, 4));
    gpu.submit();
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true);
    assert.equal(delegated, 0);
    assert.equal(gpu.stat("deviceRecoveries"), 1);
    assert.deepEqual(devices[1].uploads.map(upload => [upload.target.texture.descriptor.label, [...upload.data]]),
      [["transient image", [1, 2, 3, 4]], ["image copy", [1, 2, 3, 4]]]);
  } finally { gpu.terminate("test complete"); }
});


test("successful in-place replay retires native and batched fences from the discarded queue", async () => {
  const {context, gpu, releaseAdapter} = await fixture({deferRecovery: true});
  try {
    const statusAddr = 64;
    gpu.bindBatchStatus(statusAddr);
    const status = new Int32Array(context.__gaiusWasmMemory.buffer, statusAddr, 5);
    const fence = gpu.createFence();
    // Batch opcode 29 arms the Java encoder fence epoch.
    const streamAddr = 128;
    new Int32Array(context.__gaiusWasmMemory.buffer, streamAddr, 2).set([29, 7]);
    gpu.execBatch(streamAddr, 2);
    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(status[0], 0);
    assert.equal(status[2], 1, "Java fence generation does not change while replay is pending");
    assert.equal(gpu.fenceStatus(fence), 0);
    releaseAdapter();
    assert.equal(await gpu.whenRecovered(), true);
    assert.equal(gpu.fenceStatus(fence), 1);
    assert.deepEqual([...status], [1, 1, 1, 7, 0]);
  } finally { gpu.terminate("test complete"); }
});

function bindGroupTestPipeline(gpu) {
  gpu.pipelineMode = "eager";
  const vs = gpu.createShaderModule("@vertex fn main() -> @builtin(position) vec4f { return vec4f(0.0); }", "v");
  const fs = gpu.createShaderModule("@fragment fn main() -> @location(0) vec4f { return vec4f(1.0); }", "f");
  return gpu.createPipeline(JSON.stringify({label: "bind-group-replay", vs, fs, vsEntry: "main", fsEntry: "main",
    buffers: [], targets: [{format: "rgba8unorm", mask: 15}], topology: "triangle-list", cull: false,
    depth: null, layout: [[0, 0, "ubo"], [1, 0, "texture", "float", "2d"], [1, 1, "sampler", "filtering"]]}), "");
}

test("bind-group replay drops cached groups with released dependencies and rebuilds live groups", async () => {
  const {context, gpu, devices} = await fixture();
  try {
    let delegated = 0;
    context.__gaiusAutoRecover = () => { delegated++; return true; };
    const pipeline = bindGroupTestPipeline(gpu);
    const buffer = gpu.createBuffer(256, 0x48, "retired pool buffer");
    const liveBuffer = gpu.createBuffer(256, 0x48, "live pool buffer");
    const texture = gpu.createTexture(4, 4, 1, 1, "rgba8unorm", 0x06, "atlas");
    const view = gpu.createView(texture, 0, 1, false);
    const retiredView = gpu.createView(texture, 0, 1, false);
    const sampler = gpu.createSampler("clamp-to-edge", "clamp-to-edge", "nearest", "nearest", "nearest", 1, 0);
    const retiredSampler = gpu.createSampler("clamp-to-edge", "clamp-to-edge", "nearest", "nearest", "nearest", 1, 0);
    const retiredPipeline = bindGroupTestPipeline(gpu);
    gpu.bindTexture(0, retiredView, 1, sampler);
    const staleView = gpu.createBindGroup(pipeline, 1);
    gpu.bindBuffer(0, buffer, 0, 256);
    const staleBuffer = gpu.createBindGroup(pipeline, 0);
    gpu.bindTexture(0, view, 1, retiredSampler);
    const staleSampler = gpu.createBindGroup(pipeline, 1);
    gpu.bindBuffer(0, liveBuffer, 0, 256);
    const stalePipeline = gpu.createBindGroup(retiredPipeline, 0);
    gpu.bindTexture(0, view, 1, sampler);
    const liveTextureGroup = gpu.createBindGroup(pipeline, 1);
    gpu.bindBuffer(0, liveBuffer, 0, 256);
    const liveBufferGroup = gpu.createBindGroup(pipeline, 0);
    gpu.releaseHandle(retiredView);
    gpu.destroyBuffer(buffer);
    gpu.releaseHandle(retiredSampler);
    gpu.releaseHandle(retiredPipeline);

    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true, gpu.messages.at(-1));
    assert.equal(delegated, 0, gpu.messages.at(-1));
    assert.equal(gpu.stat("deviceRecoveries"), 1);
    assert.equal(devices[1].bindGroups.length, 2);
    for (const handle of [staleView, staleBuffer, staleSampler, stalePipeline]) {
      assert.equal(gpu.debugObject(handle), null);
      gpu.releaseHandle(handle); // Java can still evict the already-retired cache entry.
    }
    const textures = gpu.debugObject(liveTextureGroup).descriptor.entries;
    assert.equal(textures[0].resource, gpu.debugObject(view));
    assert.equal(textures[1].resource, gpu.debugObject(sampler));
    const buffers = gpu.debugObject(liveBufferGroup).descriptor.entries;
    assert.equal(buffers[0].resource.buffer, gpu.debugObject(liveBuffer));
  } finally { gpu.terminate("test complete"); }
});

test("bind-group replay retires a cached view whose parent texture was destroyed", async () => {
  const {context, gpu, devices} = await fixture();
  try {
    let delegated = 0;
    context.__gaiusAutoRecover = () => { delegated++; return true; };
    const pipeline = bindGroupTestPipeline(gpu);
    const texture = gpu.createTexture(4, 4, 1, 1, "rgba8unorm", 0x06, "retired target");
    const view = gpu.createView(texture, 0, 1, false);
    const sampler = gpu.createSampler("clamp-to-edge", "clamp-to-edge", "nearest", "nearest", "nearest", 1, 0);
    gpu.bindTexture(0, view, 1, sampler);
    const group = gpu.createBindGroup(pipeline, 1);
    gpu.destroyTexture(texture);

    gpu.loseDevice();
    await Promise.resolve();
    assert.equal(await gpu.whenRecovered(), true, gpu.messages.at(-1));
    assert.equal(delegated, 0, gpu.messages.at(-1));
    assert.equal(gpu.stat("deviceRecoveries"), 1);
    assert.equal(devices[1].bindGroups.length, 0);
    assert.equal(gpu.debugObject(view), null);
    assert.equal(gpu.debugObject(group), null);
  } finally { gpu.terminate("test complete"); }
});
