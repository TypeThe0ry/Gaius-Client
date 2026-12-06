import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("gpu-glue-tintdrop.js", import.meta.url), "utf8");

let lostResolve = null;
const asyncDeferreds = [];
const moduleRefs = [];
let deviceCount = 0;

function makeDevice() {
  const id = ++deviceCount;
  const lost = new Promise((res) => { lostResolve = res; });
  return {
    id,
    features: new Set(),
    limits: {},
    lost,
    queue: {submit() {}, onSubmittedWorkDone() { return Promise.resolve(); }, writeBuffer() {}, writeTexture() {}},
    createBuffer(descriptor) { return {descriptor, destroy() {}, bytes: new Uint8Array(descriptor.size)}; },
    createTexture(descriptor) { return {descriptor, destroy() {}, createView() { return {}; }}; },
    createSampler(descriptor) { return {descriptor}; },
    createCommandEncoder() {
      return {beginRenderPass() { return {setPipeline() {}, setScissorRect() {}, setBindGroup() {}, draw() {}, end() {}}; }, finish() { return {}; }};
    },
    createBindGroupLayout(descriptor) { return {descriptor}; },
    createPipelineLayout(descriptor) { return {descriptor}; },
    createShaderModule(descriptor) {
      const mod = {
        label: descriptor.label,
        code: descriptor.code,
        deviceId: id,
        getCompilationInfo() { return Promise.resolve({messages: []}); }
      };
      moduleRefs.push(new WeakRef(mod));
      return mod;
    },
    createRenderPipeline(descriptor) {
      if (descriptor.label === "throw-sync") throw new Error("sync boom");
      // Return a pipeline that does NOT retain the JS descriptor/module (matching Dawn native behavior).
      return {label: descriptor.label, deviceId: id};
    },
    createRenderPipelineAsync(descriptor) {
      const label = descriptor.label;
      return new Promise((resolve, reject) => {
        asyncDeferreds.push({label, resolve: () => resolve({label, deviceId: id}), reject});
      });
    },
    createBindGroup(descriptor) { return {descriptor}; },
    pushErrorScope() {},
    popErrorScope() { return Promise.resolve(null); },
    addEventListener() {},
    destroy() {}
  };
}

let currentDevice = makeDevice();
const context = {
  console: {warn() {}, info() {}, error() {}},
  navigator: {gpu: {
    async requestAdapter() {
      return {info: {}, features: new Set(), limits: {}, async requestDevice() {
        currentDevice = currentDevice.used ? makeDevice() : currentDevice;
        currentDevice.used = true;
        return currentDevice;
      }};
    },
    getPreferredCanvasFormat() { return "rgba8unorm"; }
  }},
  document: {body: {appendChild() {}}, createElement() { return {style: {}, appendChild() {}, setAttribute() {}, addEventListener() {}}; },
    getElementById() { return null; }, exitPointerLock() {}},
  location: {href: "https://example.test/?gpuPipelines=eager", reload() {}},
  URL, setTimeout, clearTimeout, Promise, Set, WeakMap, Map, Uint8Array, Int32Array, Math, Date,
  performance: {now: () => Date.now()}
};
const canvas = {width: 64, height: 64, getContext() { return {configure() {}, getCurrentTexture() { return {}; }}; }};
context.__gaiusCanvasHost = {current: () => canvas};
vm.createContext(context);
vm.runInContext(source, context, {filename: "gpu-glue.js"});
const gpu = context.GaiusWebGpu;
assert.equal(await gpu.init(canvas, {pipelineMode: "eager"}), true);
// Mark deviceInUse = true so idle pipeline creation and device-loss recovery activate.
gpu.ringConfigure(65536, 4096, 65536 * 4);

function makePipeJson(label, vs, fs) {
  return JSON.stringify({
    label, vs, fs, vsEntry: "vs", fsEntry: "fs", topology: "triangle-list", cull: false,
    buffers: [], targets: [{format: "rgba8unorm", mask: 15, blend: null}], depth: null, layout: []
  });
}

// 1) Eager (sync) pipeline creation drops record.module and cache immediately.
const vs1 = gpu.createShaderModule("@vertex fn vs() {}", "sync-vs");
const fs1 = gpu.createShaderModule("@fragment fn fs() {}", "sync-fs");
const p1 = gpu.createPipeline(makePipeJson("sync-pipe", vs1, fs1), "");
assert.ok(p1 > 0);
assert.equal(gpu.debugObject(vs1).module, null, "vs record.module cleared after sync create");
assert.equal(gpu.debugObject(fs1).module, null, "fs record.module cleared after sync create");
assert.equal(gpu.stats.shaderModulesLive, 0, "no live cached shader modules after sync create");
assert.equal(gpu.stats.shaderModulesDropped, 2, "both sync shader modules dropped");

// 2) Creating a second depth variant later rebuilds from record.code and drops again.
const p1d = gpu.createPipeline(makePipeJson("sync-pipe-depth", vs1, fs1), "depth32float");
assert.ok(p1d > 0);
assert.equal(gpu.debugObject(vs1).module, null, "vs record.module cleared after variant create");
assert.equal(gpu.debugObject(fs1).module, null, "fs record.module cleared after variant create");
assert.equal(gpu.stats.shaderModulesLive, 0, "no live cached shader modules after variant create");

// 3) Sync throw does not leak shader modules.
const pThrow = gpu.createPipeline(makePipeJson("throw-sync", vs1, fs1), "");
assert.equal(pThrow, 0);
assert.equal(gpu.debugObject(vs1).module, null, "vs record.module cleared after sync throw");
assert.equal(gpu.stats.shaderModulesLive, 0, "no live cached shader modules after sync throw");

// 4) Async (idle) pipeline creation holds modules until resolve, shares identical WGSL in-flight, then drops.
gpu.pipelineMode = "lazy";
const vsA1 = gpu.createShaderModule("@vertex fn vs_shared() {}", "async-vs-1");
const fsA1 = gpu.createShaderModule("@fragment fn fs_shared() {}", "async-fs-1");
const vsA2 = gpu.createShaderModule("@vertex fn vs_shared() {}", "async-vs-2");
const fsA2 = gpu.createShaderModule("@fragment fn fs_shared() {}", "async-fs-2");
const pA1 = gpu.createPipeline(makePipeJson("async-1", vsA1, fsA1), "");
const pA2 = gpu.createPipeline(makePipeJson("async-2", vsA2, fsA2), "");
assert.ok(pA1 > 0 && pA2 > 0);

// Wait for idle scheduler (setTimeout 16ms) to launch both async creations.
await new Promise((r) => setTimeout(r, 40));
assert.equal(asyncDeferreds.length, 2, "both async pipelines should be in-flight");
assert.equal(gpu.stats.shaderModulesLive, 2, "identical WGSL shared while both async pipelines in-flight");
assert.ok(gpu.stats.shaderModulesShared >= 2, "second async pipeline shared in-flight modules");
assert.notEqual(gpu.debugObject(vsA1).module, null, "vsA1 module held while in-flight");

// Resolve first async pipeline: shared modules must remain live for the second.
asyncDeferreds[0].resolve();
await new Promise((r) => setTimeout(r, 10));
assert.equal(gpu.stats.shaderModulesLive, 2, "shared modules remain live until second async pipeline resolves");
assert.equal(gpu.debugObject(vsA1).module, null, "settled record vsA1 cleared");

// Reject second async pipeline: modules must be dropped on rejection too.
asyncDeferreds[1].reject(new Error("async compile failed"));
await new Promise((r) => setTimeout(r, 10));
assert.equal(gpu.stats.shaderModulesLive, 0, "all async modules dropped after settle/reject");
assert.equal(gpu.debugObject(vsA2).module, null, "rejected record vsA2 cleared");
assert.equal(gpu.debugObject(fsA2).module, null, "rejected record fsA2 cleared");

// 5) Device-loss recovery rebuilds pipelines from WGSL source even after modules were dropped, then drops again.
const prevModules = gpu.stats.shaderModules;
lostResolve({reason: "destroyed", message: "test device loss"});
await new Promise((r) => setTimeout(r, 30));
assert.equal(await gpu.whenRecovered(), true, "device recovery succeeded");
assert.ok(gpu.stats.shaderModules > prevModules, "recovery recreated shader modules from WGSL source");
assert.equal(gpu.stats.shaderModulesLive, 0, "recovery dropped all recreated shader modules");
assert.equal(gpu.debugObject(vs1).module, null, "vs1.module cleared after recovery");
assert.equal(gpu.debugObject(fs1).module, null, "fs1.module cleared after recovery");
assert.equal(gpu.debugObject(p1).pipeline.deviceId, 2, "p1 rebuilt on recovered device");

// 6) Verify zero strong JS references remain when GC is exposed.
if (typeof globalThis.gc === "function") {
  await new Promise((r) => setTimeout(r, 20));
  globalThis.gc();
  await new Promise((r) => setTimeout(r, 20));
  globalThis.gc();
  const alive = moduleRefs.filter((ref) => ref.deref() !== undefined).length;
  assert.equal(alive, 0, `expected 0 strongly retained shader modules after GC, got ${alive}`);
}

console.log(`WebGPU shader module drop smoke passed (gcChecked=${typeof globalThis.gc === "function"}, totalCreated=${gpu.stats.shaderModules}, dropped=${gpu.stats.shaderModulesDropped})`);
