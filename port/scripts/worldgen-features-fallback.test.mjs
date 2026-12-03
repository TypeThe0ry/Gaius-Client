import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import vm from "node:vm";

const kernels = new URL("../web/kernels/", import.meta.url);
const sources = ["worldgen-job.js", "worldgen-kernel.js"].map((name) =>
  readFileSync(new URL(name, kernels), "utf8"));
const flush = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); };

function facadeFor(error, featuresEnabled = true) {
  const timers = new Map();
  let nextTimer = 0;
  const submitted = [];
  const context = vm.createContext({
    ArrayBuffer, DataView, Uint8Array, BigInt, URLSearchParams, queueMicrotask,
    __gaiusWorldgenKernelConfig: {host: "shared", featuresSupported: true, featuresEnabled},
    GaiusKernelMirror: {enabled: () => true},
    performance: {now: () => 0},
    setInterval(callback) { const id = ++nextTimer; timers.set(id, callback); return id; },
    clearInterval(id) { timers.delete(id); },
    __gaiusKernelClient: {
      available: () => true,
      submit(kind, payload) {
        submitted.push(kind);
        if (kind !== "load_features") return Promise.reject(error);
        const result = new ArrayBuffer(16);
        const view = new DataView(result);
        view.setUint32(0, 0x53524b47, true);
        view.setUint16(4, 1, true);
        view.setUint32(8, new DataView(payload).getUint32(8, true), true);
        return Promise.resolve(result);
      },
    },
  });
  for (const source of sources) vm.runInContext(source, context);
  const kernel = context.GaiusWorldgenKernel;
  assert.equal(kernel.registerGenerator(0, new Uint8Array([1, 2])), true);
  assert.equal(kernel.registerFeatures(0, new Uint8Array([3, 4])), featuresEnabled);
  return {kernel, submitted};
}

async function rejectChunk(kernel, kind) {
  const events = [];
  const done = (value) => events.push({ok: true, value});
  const failed = (reason) => events.push({ok: false, reason});
  if (kind === "features") kernel.submitFeatures(0, new Uint8Array([70, 83, 78, 49]), 0, done, failed);
  else kernel.submitTerrain(0, 1, 2, 0, null, done, failed);
  await flush();
  assert.equal(events.length, 1, "the chunk settles exactly once");
  assert.equal(events[0].ok, false);
  assert.equal(kernel.pending(), 0);
  return events[0].reason;
}

test("three feature declines preserve both generators sharing dimension key zero", async () => {
  const {kernel} = facadeFor(Object.assign(new Error("features-declined:unsupported configured feature"),
    {code: "kernel-error"}));
  for (let i = 0; i < 3; i++) {
    assert.match(await rejectChunk(kernel, "features"), /^transient:features-declined:/);
    assert.equal(kernel.generatorUsable(0), true);
    assert.equal(kernel.featuresUsable(0), true);
    assert.equal(kernel.usable(), true);
  }
  const stats = kernel.telemetry();
  assert.equal(stats.failures, 0);
  assert.equal(stats.transient, 3);
  assert.equal(stats.kinds.FEATURES.fallback, 3);
  assert.equal(stats.ringFallbacks, 0, "feature declines do not count as biome-ring failures");
});

test("a fatal feature failure disables only the feature generator", async () => {
  const {kernel, submitted} = facadeFor(new Error("kernel execution failed"));
  assert.equal(await rejectChunk(kernel, "features"), "kernel execution failed");
  assert.equal(kernel.generatorUsable(0), true);
  assert.equal(kernel.featuresUsable(0), false);
  assert.equal(kernel.telemetry().failures, 1);
  const calls = submitted.length;
  assert.match(await rejectChunk(kernel, "features"), /^transient:features generator unavailable/);
  assert.equal(submitted.length, calls, "a failed feature generator does not submit again");
});

test("a fatal terrain failure preserves the feature generator with the same key", async () => {
  const {kernel} = facadeFor(new Error("terrain execution failed"));
  assert.equal(await rejectChunk(kernel, "terrain"), "terrain execution failed");
  assert.equal(kernel.generatorUsable(0), false);
  assert.equal(kernel.featuresUsable(0), true);
  assert.equal(kernel.telemetry().failures, 1);
});

test("the feature decline prefix does not soften a terrain failure", async () => {
  const {kernel} = facadeFor(new Error("features-declined:unexpected terrain response"));
  assert.equal(await rejectChunk(kernel, "terrain"), "features-declined:unexpected terrain response");
  assert.equal(kernel.generatorUsable(0), false);
  assert.equal(kernel.featuresUsable(0), true);
  assert.equal(kernel.telemetry().transient, 0);
});

test("terrain ring refusals retain their existing transient counters", async () => {
  const {kernel} = facadeFor(new Error("worldgen-fallback:unknown neighbour biome"));
  assert.match(await rejectChunk(kernel, "terrain"), /^transient:worldgen-fallback:/);
  const stats = kernel.telemetry();
  assert.equal(stats.failures, 0);
  assert.equal(stats.ringFallbacks, 1);
  assert.equal(stats.kinds.TERRAIN.fallback, 1);
  assert.equal(kernel.generatorUsable(0), true);
});

test("features remain disabled without the opt-in configuration", async () => {
  const {kernel, submitted} = facadeFor(new Error("must not submit"), false);
  assert.match(await rejectChunk(kernel, "features"), /^transient:needs-vanilla:features kernel is disabled/);
  assert.equal(submitted.length, 0);
  assert.equal(kernel.generatorUsable(0), true);
});
