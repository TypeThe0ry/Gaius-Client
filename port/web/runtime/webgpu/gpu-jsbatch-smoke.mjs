import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const context = vm.createContext({ console, performance });
vm.runInContext(read("gpu-glue.js"), context, { filename: "gpu-glue.js" });

const memory = new WebAssembly.Memory({ initial: 2, maximum: 4 });
context.__gaiusWasmMemory = memory;
context.__gaiusLinear = {
  buffer: memory.buffer,
  i8: new Int8Array(memory.buffer),
  i32: new Int32Array(memory.buffer),
  refresh() {
    if (this.buffer !== memory.buffer) {
      this.buffer = memory.buffer;
      this.i8 = new Int8Array(memory.buffer);
      this.i32 = new Int32Array(memory.buffer);
    }
  }
};

const gpu = context.GaiusWebGpu;
const log = [];
const mockWorkDoneResolvers = [];
gpu.status = 2;
gpu.device = {
  features: new Set(),
  limits: {},
  createBuffer(desc) {
    const bytes = new Uint8Array(desc.size);
    return { bytes, getMappedRange() { return bytes.buffer; }, unmap() {}, destroy() { log.push(["destroyBuffer"]); } };
  },
  createCommandEncoder() {
    return {
      copyBufferToBuffer(s, so, t, to, sz) { log.push(["copyB2B", so, to, sz]); },
      finish() { return { finished: true }; }
    };
  }
};
gpu.queue = {
  writeBuffer(target, offset, data, from, size) { log.push(["writeBuffer", offset, size]); },
  submit(bufs) { log.push(["queueSubmit", bufs.length]); },
  onSubmittedWorkDone() {
    return new Promise((resolve, reject) => mockWorkDoneResolvers.push({ resolve, reject }));
  }
};
gpu.ringConfigure(256, 256, 1024);

// 1. bindBatchStatus & status[0..4]
const statusAddr = 64;
gpu.bindBatchStatus(statusAddr);
let i32 = new Int32Array(memory.buffer);
assert.equal(i32[statusAddr >>> 2], 1, "status[0] deviceUsable=1");
assert.equal(i32[(statusAddr >>> 2) + 1], 1, "status[1] contextAvailable=1 after ringConfigure");
assert.equal(i32[(statusAddr >>> 2) + 2], 1, "status[2] generation starts at 1 (non-zero once bound)");
assert.equal(i32[(statusAddr >>> 2) + 3], 0, "status[3] completedFenceEpoch=0");
assert.equal(i32[(statusAddr >>> 2) + 4], 0, "status[4] failedFenceEpoch=0");

// 2. Wrap G.* methods to record exact order & values replayed by execBatch
const replayed = [];
const spy = (name) => {
  const orig = gpu[name];
  gpu[name] = (...args) => {
    replayed.push([name, ...args]);
    if (name === "submit" || name === "closeFence") return orig.apply(gpu, args);
  };
};
for (const name of [
  "passColor", "passDepth", "passBegin", "passEnd", "passSuspend", "passResume",
  "setPipeline", "setVertexBuffer", "setIndexBuffer", "setBindGroup", "stageOffset",
  "setBindGroupStaged", "setScissor", "draw", "drawIndexed", "drawWithOffsets",
  "drawIndexedWithOffsets", "drawIndexedIndirect", "drawIndexedIndirectWithOffsets",
  "copyBufferToBuffer", "bindBuffer", "bindTexture", "closeFence", "destroyBuffer",
  "destroyTexture", "releaseHandle", "blitToSurface", "uploadLinear", "submit"
]) spy(name);

const f32Bits = (v) => {
  const dv = new DataView(new ArrayBuffer(4));
  dv.setFloat32(0, v, true);
  return dv.getInt32(0, true);
};
const f64Bits = (v) => {
  const dv = new DataView(new ArrayBuffer(8));
  dv.setFloat64(0, v, true);
  return [dv.getInt32(0, true), dv.getInt32(4, true)];
};

const cmdAddr = 1024;
const [dLo, dHi] = f64Bits(0.75);
const words = [
  1, 0, 11, 1, f32Bits(0.25), f32Bits(0.5), f32Bits(0.75), f32Bits(1.0), // passColor
  2, 12, 1, dLo, dHi, 1, // passDepth
  3, 1, // passBegin
  7, 42, // setPipeline
  8, 0, 5, 16, 128, // setVertexBuffer
  9, 6, 1, 32, // setIndexBuffer
  10, 0, 99, 2, 256, 512, 0, 0, // setBindGroup
  11, 4, 1024, // stageOffset
  12, 0, 99, 5, // setBindGroupStaged
  13, 1, 2, 300, 200, // setScissor
  14, 6, 1, 0, 0, // draw
  15, 36, 2, 0, 4, 1, // drawIndexed
  16, 99, 1, 256, 0, 0, 0, 6, 1, 0, 0, // drawWithOffsets
  17, 99, 1, 512, 0, 0, 0, 36, 1, 0, 0, 2, // drawIndexedWithOffsets
  18, 7, 40, 3, // drawIndexedIndirect
  19, 99, 1, 768, 0, 0, 0, 7, 60, 5, // drawIndexedIndirectWithOffsets
  5, // passSuspend
  20, 1, 4, 2, 8, 64, // copyBufferToBuffer
  6, // passResume
  4, // passEnd
  21, 0, 5, 0, 256, // bindBuffer
  22, 2, 13, 3, 14, // bindTexture
  23, 77, // closeFence
  24, 88, // destroyBuffer
  25, 89, // destroyTexture
  26, 90, // releaseHandle
  27, 91, // blitToSurface
  28, 5, 16, 2048, 64, // uploadLinear
  29, 7, // armFenceEpoch(7)
  30 // submit
];
i32.set(words, cmdAddr >>> 2);
gpu.execBatch(cmdAddr, words.length);

assert.deepEqual(replayed, [
  ["passColor", 0, 11, true, 0.25, 0.5, 0.75, 1.0],
  ["passDepth", 12, true, 0.75, true],
  ["passBegin", 1],
  ["setPipeline", 42],
  ["setVertexBuffer", 0, 5, 16, 128],
  ["setIndexBuffer", 6, true, 32],
  ["setBindGroup", 0, 99, 2, 256, 512, 0, 0],
  ["stageOffset", 4, 1024],
  ["setBindGroupStaged", 0, 99, 5],
  ["setScissor", 1, 2, 300, 200],
  ["draw", 6, 1, 0, 0],
  ["drawIndexed", 36, 2, 0, 4, 1],
  ["drawWithOffsets", 99, 1, 256, 0, 0, 0, 6, 1, 0, 0],
  ["drawIndexedWithOffsets", 99, 1, 512, 0, 0, 0, 36, 1, 0, 0, 2],
  ["drawIndexedIndirect", 7, 40, 3],
  ["drawIndexedIndirectWithOffsets", 99, 1, 768, 0, 0, 0, 7, 60, 5],
  ["passSuspend"],
  ["copyBufferToBuffer", 1, 4, 2, 8, 64],
  ["passResume"],
  ["passEnd"],
  ["bindBuffer", 0, 5, 0, 256],
  ["bindTexture", 2, 13, 3, 14],
  ["closeFence", 77],
  ["destroyBuffer", 88],
  ["destroyTexture", 89],
  ["releaseHandle", 90],
  ["blitToSurface", 91],
  ["uploadLinear", 5, 16, 2048, 64],
  ["submit"]
]);

// 3. Test fence epoch completion across memory.grow()
assert.equal(mockWorkDoneResolvers.length, 1, "armFenceEpoch + submit scheduled onSubmittedWorkDone");
memory.grow(1);
mockWorkDoneResolvers[0].resolve();
await Promise.resolve();
await Promise.resolve();
i32 = new Int32Array(memory.buffer);
assert.equal(i32[(statusAddr >>> 2) + 3], 7, "completedFenceEpoch updated to 7 after memory.grow()");
assert.equal(i32[(statusAddr >>> 2) + 4], 0, "failedFenceEpoch remains 0");

// 4. Test terminate updates status[0] and status[1] to 0
gpu.terminate("test-done");
assert.equal(i32[statusAddr >>> 2], 0, "status[0] deviceUsable=0 after terminate");
assert.equal(i32[(statusAddr >>> 2) + 1], 0, "status[1] contextAvailable=0 after terminate");

// 5. Verify JsBatch.readEnabledJs() semantics and version profile defaults
const readJson = (relative) => JSON.parse(read(relative));
const profile263 = readJson("../../../versions/26.3.json");
const profile262 = readJson("../../../versions/26.2.json");
const profile12111 = readJson("../../../versions/1.21.11.json");
assert.equal(profile263.jsBatchDefault, true, "26.3 enables jsBatchDefault");
assert.notEqual(profile262.jsBatchDefault, true, "26.2 keeps jsBatchDefault off");
assert.notEqual(profile12111.jsBatchDefault, true, "1.21.11 keeps jsBatchDefault off");

for (const rel of [
  "../../../overrides/classlib/src/target-wasmgc/java/dev/gaius/browser/JsBatch.java",
  "../../../overrides/classlib/src/main/java/dev/gaius/browser/JsBatch.java"
]) {
  const javaSrc = read(rel);
  const match = javaSrc.match(/@JSBody\(script = """\n([\s\S]*?)\n\s*"""\)\s*private static native boolean readEnabledJs\(\);/);
  assert.ok(match, `readEnabledJs JSBody present in ${rel}`);
  const evalSwitch = (globals) => {
    const ctx = vm.createContext({ ...globals });
    ctx.globalThis = ctx;
    return vm.runInContext(`(function() {\n${match[1]}\n})()`, ctx);
  };
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, location: { search: "" } }), true, "default on when profile default is true");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, location: { search: "?jsbatch=0" } }), false, "?jsbatch=0 disables even when default is true");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, location: { search: "?gpu=webgpu&jsbatch=false" } }), false, "?jsbatch=false disables");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, location: { search: "?jsbatch=off" } }), false, "?jsbatch=off disables");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, location: { search: "?jsbatch=1" } }), true, "?jsbatch=1 stays on");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, location: { search: "?jsbatch=1&jsbatch=0" } }), false, "last ?jsbatch=0 wins");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, location: { search: "?jsbatch=0&jsbatch=1" } }), true, "last ?jsbatch=1 wins");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: false, location: { search: "" } }), false, "default off when profile default is false");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: false, location: { search: "?jsbatch=1" } }), true, "?jsbatch=1 enables when default is false");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: false, location: { search: "?jsbatch=0" } }), false, "?jsbatch=0 keeps off");
  assert.equal(evalSwitch({ location: { search: "" } }), false, "absent default stays off (e.g. Worker)");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, __gaiusJsBatch: false, location: { search: "?jsbatch=1" } }), false, "__gaiusJsBatch=false overrides");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: false, __gaiusJsBatch: true, location: { search: "?jsbatch=0" } }), true, "__gaiusJsBatch=true overrides");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: true, __gaiusSwitches: { jsbatch: false }, location: { search: "" } }), false, "__gaiusSwitches.jsbatch=false overrides");
  assert.equal(evalSwitch({ __gaiusJsBatchDefault: false, __gaiusSwitches: { jsbatch: true }, location: { search: "" } }), true, "__gaiusSwitches.jsbatch=true overrides");
}

console.log("gpu jsbatch smoke passed: all 30 opcodes + status block + fence epoch + memory.grow + switch defaults");
