import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(process.env.GAIUS_WEBGPU_GLUE || new URL("gpu-glue.js", import.meta.url), "utf8");
function fixture(mode, robust = true) {
  let rafId = 0;
  let acquisitions = 0;
  let pixels;
  const callbacks = new Map();
  const submissions = [];
  const completions = [];
  const createTexture = ({label}) => {
    const texture = {label, value: 0, createView() { return {texture}; }, destroy() { this.destroyed = true; }};
    return texture;
  };
  const canvas = {width: 2, height: 2, getContext: () => ({configure() {}, getCurrentTexture() {
    acquisitions++;
    return createTexture({label: "canvas"});
  }})};
  const document = {visibilityState: "visible", getElementById: () => canvas};
  const root = vm.createContext({console, performance, URLSearchParams, document,
    __gaiusSgRefreshDefault: robust, location: {search: mode === undefined ? "" : `?pacing=${mode}`}, __gaiusMinecraftState: {level: {}},
    requestAnimationFrame(fn) { callbacks.set(++rafId, fn); return rafId; },
    cancelAnimationFrame(id) { callbacks.delete(id); }});
  vm.runInContext(source, root);
  const gpu = root.GaiusWebGpu;
  gpu.status = 2;
  gpu.device = {
    createTexture, createShaderModule() {}, createSampler() {},
    createRenderPipeline: () => ({getBindGroupLayout() {}}),
    createBindGroup: ({entries}) => entries[0].resource,
    createCommandEncoder({label}) {
      let run;
      return {
        copyTextureToTexture(from, to) { run = () => { to.texture.value = from.texture.value; }; },
        beginRenderPass() {
          return {setPipeline() {}, setBindGroup(_, view) { run = () => { pixels = view.texture.value; }; }, draw() {}, end() {}};
        },
        finish: () => ({label, run})
      };
    }
  };
  gpu.queue = {
    submit(buffers) {
      submissions.push(Array.from(buffers, buffer => buffer.label));
      buffers.forEach(buffer => buffer.run());
    },
    onSubmittedWorkDone: () => new Promise(resolve => completions.push(resolve))
  };
  gpu.configureSurface(2, 2);
  const texture = gpu.createTexture(2, 2, 1, 1, "rgba8unorm", 1 | 4 | 16, "game");
  const view = gpu.createView(texture, 0, 1, false);
  const original = gpu.debugObject(texture);
  return {
    gpu, document, submissions, completions, canvas,
    get acquisitions() { return acquisitions; },
    get pixels() { return pixels; },
    setRenderTarget(value) { original.value = value; },
    frame(value) {
      original.value = value;
      gpu.acquireSurface();
      gpu.blitToSurface(view);
      gpu.submit();
    },
    raf(at = performance.now()) {
      const turn = [...callbacks.values()];
      callbacks.clear();
      for (const callback of turn) callback(at);
    }
  };
}

for (const mode of ["baseline", "0", "", "unknown"]) {
  const fixtureGpu = fixture(mode).gpu;
  assert.equal(fixtureGpu.setUncappedSurfacePacing, undefined, `explicit override: ${mode}`);
  assert.notEqual(fixtureGpu.surfaceGateSnapshot().cap, 1);
}
const expected = fixture("baseline");
expected.frame(1);
expected.frame(2);
expected.frame(3);
assert.deepEqual([expected.acquisitions, expected.pixels], [3, 3]);
console.log("baseline: three completed frames acquire three times, final pixels 3");

if (process.argv.includes("--baseline")) process.exit(0);
const paced = fixture("present");
paced.gpu.setUncappedSurfacePacing(true);
paced.frame(1);
paced.frame(2);
paced.frame(3);
assert.deepEqual(paced.submissions, Array.from({length: 3}, () => ["gaius pacing snapshot"]));
assert.equal(paced.acquisitions, 0);
paced.setRenderTarget(99); // a subsequent render was interrupted, after touching the shared target
paced.raf();
assert.deepEqual([paced.acquisitions, paced.pixels], [1, 3]);
paced.raf();
assert.equal(paced.acquisitions, 1, "no new canvas submit without a new completed frame");
paced.frame(4);
paced.gpu.configureSurface(2, 2); // mode transition or GPU canvas resize
paced.frame(5);
paced.raf();
assert.deepEqual([paced.acquisitions, paced.pixels], [2, 5], "reconfigure cancels stale snapshots");
paced.gpu.setUncappedSurfacePacing(true);
paced.frame(6);
paced.document.visibilityState = "hidden";
paced.raf();
assert.deepEqual([paced.acquisitions, paced.pixels], [2, 5]);
console.log("present: three snapshots, one rAF canvas acquisition, final pixels 3; reconfigure/hidden cancel stale display");

for (const [mode, limit] of [["queue1", 1], ["queue2", 2]]) {
  const queue = fixture(mode);
  const stockCap = queue.gpu.surfaceGateSnapshot().cap;
  assert.equal(stockCap, fixture("baseline").gpu.surfaceGateSnapshot().cap, "inert before an uncapped world frame");
  queue.gpu.setUncappedSurfacePacing(true);
  for (let frame = 1; frame <= limit; frame++) {
    assert.equal(queue.gpu.waitForSurfaceBackpressure(), null);
    queue.frame(frame);
  }
  assert.equal(queue.gpu.surfaceGateSnapshot().cap, limit);
  const gate = queue.gpu.waitForSurfaceBackpressure();
  assert.ok(gate, "next frame waits at the selected cap");
  assert.equal(queue.gpu.stats.inFlight, limit);
  queue.completions[0]();
  await gate;
  assert.equal(queue.gpu.stats.inFlight, limit - 1);
  assert.equal(queue.acquisitions, limit);
  queue.gpu.setUncappedSurfacePacing(false);
  assert.equal(queue.gpu.waitForSurfaceBackpressure(), null);
  queue.gpu.surfaceBackpressureCap = 6;
  assert.equal(queue.gpu.surfaceGateSnapshot().cap, 6, "disarming restores the stock cap policy");
}
console.log("explicit queue1/queue2: wait at the selected depth; oldest completion releases the next frame");

function cadence(mode, robust = true) {
  const f = fixture(mode, robust);
  let timestamp = 0;
  f.gpu.setUncappedSurfacePacing?.(true);
  const sample = ms => { timestamp += ms; f.raf(timestamp); };
  return {...f, sample, samples: (n, fn) => {
    for (let i = 0; i < n; ++i) sample(typeof fn === "function" ? fn(i) : fn);
  },
  policy: () => f.gpu.surfaceGateSnapshot().pacing};
}
for (const robust of [true, false]) {
  for (const hz of [60, 120, 144, 160, 240]) {
    const f = cadence(undefined, robust);
    const p = 1000 / hz;
    f.samples(47, i => p + (i % 3 - 1) * 0.14);
    assert.equal(f.policy(), "baseline", `${hz} Hz: do not arm early`);
    f.samples(4, p);
    assert.equal(f.policy(), "queue1", `${hz} Hz: stable display cadence (sgrefresh ${robust})`);
    f.frame(7);
    const gate = f.gpu.waitForSurfaceBackpressure();
    assert.ok(gate, "qualified default waits at depth one");
    f.completions[0]();
    await gate;
    assert.equal(f.gpu.stats.inFlight, 0);
    f.sample(p * 0.55);
    f.sample(p);
    assert.equal(f.policy(), "queue1", "one fast callback does not switch policy");
    f.samples(3, 1.2);
    assert.equal(f.policy(), "baseline", "three fast callbacks remove queue1");
    f.samples(180, i => i % 5 === 0 ? 6.2 : 1.2);
    assert.equal(f.policy(), "baseline");
    f.samples(65, p);
    assert.equal(f.policy(), "queue1", "a full stable reacquisition is required");
    f.document.visibilityState = "hidden";
    f.sample(p);
    assert.equal(f.policy(), "baseline");
    f.document.visibilityState = "visible";
    f.gpu.setUncappedSurfacePacing(false);
    f.gpu.setUncappedSurfacePacing(true);
    f.samples(20, p);
    assert.equal(f.policy(), "baseline", "visibility/eligibility reset does not reuse warm evidence");
  }
}
const fast = cadence();
fast.samples(256, i => 0.8 + (i % 5) * 0.31);
assert.equal(fast.policy(), "baseline", "unlimited from cold start");
const jitter = cadence();
jitter.samples(256, i => [4.2, 6.25, 10.5, 25, 19, 13, 9, 16.7][i % 8]);
assert.equal(jitter.policy(), "baseline", "unstable from cold start");
jitter.samples(50, 6.25);
assert.equal(jitter.policy(), "queue1");
jitter.samples(20, i => [5.0, 14.0, 6.3, 7.6][i % 4]);
assert.equal(jitter.policy(), "queue1", "brief jitter is tolerated");
jitter.samples(70, i => [5.0, 14.0, 6.3, 7.6][i % 4]);
assert.equal(jitter.policy(), "baseline", "persistent ambiguity disarms after hysteresis");
const relative = cadence();
relative.samples(54, 1000 / 60);
assert.equal(relative.policy(), "queue1");
relative.samples(256, 6.25);
assert.equal(relative.policy(), "baseline", "fast relative to known refresh cannot masquerade as stable 160 Hz");
const override = cadence("baseline");
override.samples(100, 6.25);
assert.equal(override.policy(), "baseline");
const forced = cadence("queue1");
forced.samples(100, 1.25);
assert.equal(forced.policy(), "queue1");
console.log("auto: 60/120/144/160/240 Hz (sgrefresh on/off), cold unlimited, relative speed-up, jitter hysteresis, visibility reset, explicit overrides passed");
