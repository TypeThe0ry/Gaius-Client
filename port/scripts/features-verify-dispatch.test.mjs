import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import vm from "node:vm";

const source = readFileSync(new URL("../web/kernels/worldgen-kernel.js", import.meta.url), "utf8");
const flush = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); };

function facadeFor({enabled = true, verify = true, supported = true, mirror = false} = {}) {
  let clock = 0;
  let nextTimer = 0;
  const timeouts = new Map();
  const errors = [];
  let terrainResult = () => Promise.resolve({sections: [], chunkX: 0, chunkZ: 0, minY: 0, sectionCount: 0});
  let featureResult = () => Promise.resolve(new ArrayBuffer(4));
  let featureCodec = (runner) => runner.submit("features", {});
  const context = vm.createContext({
    URLSearchParams, queueMicrotask,
    performance: {now: () => clock},
    console: {error: (message) => errors.push(message)},
    __gaiusWorldgenKernelConfig: {host: "shared", featuresSupported: supported,
      featuresEnabled: enabled, featuresVerify: verify},
    GaiusKernelMirror: {enabled: (kernel) => kernel !== "features" || mirror},
    __gaiusKernelClient: {
      available: () => true,
      setPrimer: () => true,
      submit: (kind) => kind === "terrain" ? terrainResult() : featureResult(),
    },
    GaiusWorldgenJob: {
      generator: (_key, ir) => ir,
      encodeLoadFeatures: () => new ArrayBuffer(0),
      terrain: (runner) => runner.submit("terrain", {}),
      features: (runner) => featureCodec(runner),
    },
    setTimeout(callback, delay) {
      const id = ++nextTimer;
      timeouts.set(id, {callback, deadline: clock + delay});
      return id;
    },
    clearTimeout(id) { timeouts.delete(id); },
  });
  vm.runInContext(source, context, {filename: "worldgen-kernel.js"});
  const kernel = context.GaiusWorldgenKernel;
  assert.equal(kernel.registerGenerator(0, new Uint8Array([1])), true);
  const initial = kernel.telemetry().featuresVerify;
  return {
    kernel, errors, timeouts,
    threshold: initial.terrainJobThreshold,
    grace: initial.graceMs,
    async terrain(count = 1) {
      await Promise.all(Array.from({length: count}, (_, x) => new Promise((resolve, reject) =>
        kernel.submitTerrain(0, x, 0, 0, null, resolve, reject))));
      await flush();
    },
    async features() {
      assert.equal(kernel.registerFeatures(0, new Uint8Array([2])), true);
      await new Promise((resolve, reject) =>
        kernel.submitFeatures(0, new Uint8Array([3]), 0, resolve, reject));
      await flush();
    },
    setTerrainResult(value) { terrainResult = value; },
    setFeatureResult(value) { featureResult = value; },
    setFeatureCodec(value) { featureCodec = value; },
    async advance(ms) {
      clock += ms;
      const expired = [...timeouts.entries()].filter(([, value]) => value.deadline <= clock);
      for (const [id, value] of expired) {
        if (!timeouts.delete(id)) continue;
        value.callback();
      }
      await flush();
    },
  };
}

test("verify reports a missing FEATURES mirror and zero generators once after the terrain threshold and grace", async () => {
  const f = facadeFor();
  assert.equal(f.threshold, 512);
  assert.equal(f.grace, 10000);
  await f.terrain(f.threshold - 1);
  assert.equal(f.timeouts.size, 0, "initial terrain halo is allowed");
  await f.terrain();
  assert.equal(f.timeouts.size, 1);
  await f.advance(f.grace - 1);
  assert.equal(f.errors.length, 0, "FEATURES may still start during the grace period");
  await f.advance(1);
  assert.equal(f.errors.length, 1);
  assert.match(f.errors[0], /FEATURES_VERIFY_NO_DISPATCH.*512 completed TERRAIN.*featureGenerators==0.*featuresMirror=false/);
  assert.equal(f.kernel.telemetry().featuresVerify.error, f.errors[0]);
  assert.equal(f.kernel.telemetry().failures, 0, "diagnostics preserve the terrain fallback policy");
  await f.terrain(113);
  await f.advance(f.grace * 2);
  assert.equal(f.errors.length, 1, "625 terrain jobs cannot silently pass or spam errors");
});

test("a registered generator without any FEATURES dispatch is also diagnosed", async () => {
  const f = facadeFor({mirror: true});
  assert.equal(f.kernel.registerFeatures(0, new Uint8Array([2])), true);
  await f.terrain(f.threshold);
  await f.advance(f.grace);
  assert.match(f.kernel.telemetry().featuresVerify.error, /featureGenerators==1; featuresMirror=true/);
});

test("FEATURES dispatch during the grace period cancels the missing-dispatch error", async () => {
  const f = facadeFor({mirror: true});
  await f.terrain(f.threshold);
  await f.features();
  assert.equal(f.timeouts.size, 0);
  await f.advance(f.grace * 2);
  assert.equal(f.errors.length, 0);
  assert.equal(f.kernel.telemetry().featuresVerify.dispatched, 1);
});

test("a FEATURES dispatch before the terrain threshold prevents the check", async () => {
  const f = facadeFor({mirror: true});
  await f.features();
  await f.terrain(f.threshold + 1);
  assert.equal(f.timeouts.size, 0);
  assert.equal(f.errors.length, 0);
});

for (const gate of ["codec", "transport"]) {
  test(`a registered generator refused by the ${gate} mirror gate still reports zero dispatch`, async () => {
    const f = facadeFor({mirror: false});
    const decline = () => Promise.reject(Object.assign(new Error("NEEDS_VANILLA: FEATURES mirror is disabled"),
      {code: "needs-vanilla"}));
    if (gate === "codec") f.setFeatureCodec(decline);
    else f.setFeatureResult(decline);
    await assert.rejects(f.features(), /transient:NEEDS_VANILLA/);
    await f.terrain(f.threshold);
    await f.advance(f.grace);
    const stats = f.kernel.telemetry();
    assert.equal(stats.featureGenerators, 1);
    assert.equal(stats.kinds.FEATURES.submitted, 1, "admitted status jobs are distinct from worker dispatch evidence");
    assert.equal(stats.featuresVerify.dispatched, 0);
    assert.match(stats.featuresVerify.error, /featureGenerators==1; featuresMirror=false/);
    assert.equal(f.errors.length, 1);
  });
}

test("a runtime-disabled transport refusal is not FEATURES dispatch evidence", async () => {
  const f = facadeFor({mirror: true});
  f.setFeatureResult(() => Promise.reject(Object.assign(new Error("kernel runtime is disabled"), {code: "runtime-disabled"})));
  await assert.rejects(f.features(), /transient:kernel runtime is disabled/);
  await f.terrain(f.threshold);
  await f.advance(f.grace);
  assert.equal(f.kernel.telemetry().featuresVerify.dispatched, 0);
  assert.equal(f.errors.length, 1);
});

for (const [code, message] of [["kernel-error", "kernel execution failed"], ["kernel-trap", "kernel trapped"],
  ["kernel-error", "features-declined:unsupported configured feature"]]) {
  test(`a worker ${code} response '${message}' confirms FEATURES dispatch`, async () => {
    const f = facadeFor({mirror: true});
    f.setFeatureResult(() => Promise.reject(Object.assign(new Error(message), {code})));
    await assert.rejects(f.features());
    await f.terrain(f.threshold);
    await f.advance(f.grace);
    assert.equal(f.kernel.telemetry().featuresVerify.dispatched, 1);
    assert.equal(f.kernel.telemetry().featuresVerify.error, "");
    assert.equal(f.errors.length, 0);
  });
}

test("an unresolved FEATURES attempt waits for execution evidence before confirming dispatch", async () => {
  const f = facadeFor({mirror: true});
  await f.terrain(f.threshold);
  let rejectFeature;
  f.setFeatureResult(() => new Promise((_resolve, reject) => { rejectFeature = reject; }));
  const pending = assert.rejects(f.features(), /transient:NEEDS_VANILLA/);
  await flush();
  assert.equal(f.kernel.telemetry().featuresVerify.dispatched, 0);
  await f.advance(f.grace);
  assert.equal(f.errors.length, 0, "the first FEATURES response is still in flight");
  rejectFeature(Object.assign(new Error("NEEDS_VANILLA: late mirror refusal"), {code: "needs-vanilla"}));
  await pending;
  await f.advance(f.grace);
  assert.equal(f.kernel.telemetry().featuresVerify.dispatched, 0);
  assert.equal(f.errors.length, 1);
});

for (const [name, options] of [["default off", {enabled: false}], ["verify off", {verify: false}],
  ["unsupported profile", {supported: false}]]) {
  test(`${name} preserves terrain behavior without the verify check`, async () => {
    const f = facadeFor(options);
    await f.terrain(f.threshold + 1);
    await f.advance(f.grace * 2);
    const stats = f.kernel.telemetry();
    assert.equal(stats.kinds.TERRAIN.completed, f.threshold + 1);
    assert.equal(stats.featuresVerify.terrainCompleted, 0);
    assert.equal(f.timeouts.size, 0);
    assert.equal(f.errors.length, 0);
  });
}

test("a terrain batch still running at the threshold keeps its grace period", async () => {
  const f = facadeFor();
  await f.terrain(f.threshold);
  let finish;
  f.setTerrainResult(() => new Promise((resolve) => { finish = resolve; }));
  const pending = f.terrain();
  await flush();
  await f.advance(f.grace);
  assert.equal(f.errors.length, 0);
  assert.equal(f.timeouts.size, 1, "the active terrain batch postpones the diagnostic");
  finish({sections: [], chunkX: 0, chunkZ: 0, minY: 0, sectionCount: 0});
  await pending;
  await f.advance(f.grace);
  assert.equal(f.errors.length, 1);
});

test("only drain followed by resume resets verify counters, error and grace timer", async () => {
  const f = facadeFor();
  await f.terrain(f.threshold);
  f.kernel.resume();
  assert.equal(f.kernel.telemetry().featuresVerify.terrainCompleted, f.threshold,
    "redundant resume calls must not hide missing FEATURES dispatch");
  assert.equal(f.timeouts.size, 1);
  await f.advance(f.grace);
  assert.equal(f.errors.length, 1);
  await f.kernel.drain(0);
  f.kernel.resume();
  assert.equal(f.kernel.telemetry().featuresVerify.terrainCompleted, 0);
  assert.equal(f.kernel.telemetry().featuresVerify.error, "");
  await f.terrain(f.threshold);
  await f.kernel.drain(0);
  f.kernel.resume();
  assert.equal(f.timeouts.size, 0, "the previous world's timer must be cancelled");
  await f.advance(f.grace);
  assert.equal(f.errors.length, 1);
  await f.terrain(f.threshold);
  await f.advance(f.grace);
  assert.equal(f.errors.length, 2, "a new world must establish its own FEATURES dispatch");
});

test("terrain refusals do not count as completed jobs for the threshold", async () => {
  const f = facadeFor();
  f.setTerrainResult(() => Promise.reject(Object.assign(new Error("worldgen-fallback:unsupported"), {code: "needs-vanilla"})));
  await assert.rejects(f.terrain(f.threshold), /transient:worldgen-fallback/);
  await flush();
  assert.equal(f.kernel.telemetry().featuresVerify.terrainCompleted, 0);
  assert.equal(f.timeouts.size, 0);
  assert.equal(f.errors.length, 0);
});
