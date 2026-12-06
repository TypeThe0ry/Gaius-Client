import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import vm from "node:vm";

const java = readFileSync(new URL("../src/main/java/dev/gaius/browser/kernel/worldgen/BrowserFeaturesKernel.java", import.meta.url), "utf8");
const bodies = new Map();
for (const match of java.matchAll(/@JSBody\(([^]*?)\)\s*(?:private|public) static native \w+ (\w+)\(/g)) {
  const annotation = match[1];
  const raw = /script\s*=\s*"""([^]*?)"""/.exec(annotation);
  const script = raw ? raw[1] : JSON.parse(/script\s*=\s*("(?:[^"\\]|\\.)*")/.exec(annotation)[1]);
  const parameters = annotation.slice(0, annotation.indexOf("script"));
  const params = [...parameters.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  bodies.set(match[2], {params, script});
}
assert.equal(bodies.size, 16, "execute every production JSBody");

function bridge(facade, mirror = {enabled: () => true}, globals = {}) {
  const context = vm.createContext({GaiusWorldgenKernel: facade, GaiusKernelMirror: mirror, ...globals});
  return Object.fromEntries([...bodies].map(([name, {params, script}]) =>
    [name, vm.runInContext(`(function(${params.join(",")}) {${script}\n})`, context)]));
}

test("production status publisher reaches bounded browser Worker status JSON and survives measurement reset", () => {
  const worker = readFileSync(new URL("../web/singleplayer/server-worker-bootstrap.js", import.meta.url), "utf8");
  const context = vm.createContext({});
  const publisher = bodies.get("publishStatusNative");
  const publish = vm.runInContext(`(function(${publisher.params.join(",")}) {${publisher.script}\n})`, context);
  const status = {featureGenerators: 3, dispatched: 7, installed: 5, declined: 2, verified: 5,
    verifyMismatches: 0, verifyDeclined: 0, sequenceUnavailableErrors: 1, untaggedDeclineErrors: 0,
    untaggedVerifyErrors: 0, errors: 1, lastDecline: "FEATURE_SEQUENCE_UNAVAILABLE", lastVerify: "VERIFY_REGION_RANDOM_UNCOPIED",
    declinedByReason: {FEATURE_SEQUENCE_UNAVAILABLE: 1, "STRUCTURE_PIECES_UNSUPPORTED:minecraft:ancient_city": 1},
    verifyDeclinedByReason: {VERIFY_REGION_RANDOM_UNCOPIED: 2}};
  publish(JSON.stringify(status));
  const scalarStart = worker.indexOf("function snapshotScalarTelemetry(");
  const scalarEnd = worker.indexOf("\n}", scalarStart) + 2;
  const worldgenStart = worker.indexOf("function snapshotWorldgenTelemetry(");
  const worldgenEnd = worker.indexOf("\n}", worldgenStart) + 2;
  assert.ok(scalarStart > 0 && scalarEnd > scalarStart && worldgenStart > scalarEnd && worldgenEnd > worldgenStart);
  vm.runInContext(worker.slice(scalarStart, scalarEnd) + "\n" + worker.slice(worldgenStart, worldgenEnd), context);
  const sample = () => JSON.parse(vm.runInContext("JSON.stringify(snapshotWorldgenTelemetry(__gaiusWorldgenStats))", context));
  assert.deepEqual(sample(), {features: status});
  const stats = vm.runInContext("__gaiusWorldgenStats", context);
  stats.features.declinedByReason["free-form message"] = 1;
  stats.features.declinedByReason["STRUCTURE_PIECES_UNSUPPORTED:free form"] = 1;
  stats.features.declinedByReason["STRUCTURE_PIECES_UNSUPPORTED:minecraft:" + "a".repeat(128)] = 1;
  stats.features.verifyDeclinedByReason["STRUCTURE_PIECES_UNSUPPORTED:minecraft:ancient_city"] = 1;
  stats.features.declinedByReason.BAD_COUNT = Infinity;
  stats.features.declinedByReason.NEGATIVE = -1;
  stats.features.declinedByReason.NESTED = {};
  stats.features.verifyDeclinedByReason["unbounded arbitrary message"] = 1;
  stats.features.verifyDeclinedByReason.NEGATIVE = -1;
  stats.features.unknownNested = {private: true};
  stats.features.unsafe = Infinity;
  assert.deepEqual(sample(), {features: status}, "invalid counters and nested details do not enter JSON");
  const resetStart = worker.indexOf("  const previousWorldgenStats = root.__gaiusWorldgenStats;");
  const resetEnd = worker.indexOf("  root.__gaiusChunkPriorityStats =", resetStart);
  assert.ok(resetStart > 0 && resetEnd > resetStart);
  vm.runInContext("const root = globalThis;\n" + worker.slice(resetStart, resetEnd), context);
  assert.deepEqual(sample(), {features: status}, "cumulative FEATURES evidence remains after measurement reset");
  status.dispatched = 8;
  publish(JSON.stringify(status));
  assert.equal(sample().features.dispatched, 8, "later status replaces the prior sample");
});

function submit(b, bytes = new Int8Array([70, 83, 78, 49]), mode = 0, limit = 64) {
  const results = [];
  const errors = [];
  const accepted = b.submitNative(0, -2, 7, bytes, mode, limit, limit,
    (result) => results.push([...result]), (error) => errors.push(error));
  return {accepted, results, errors};
}

test("worker heightmap checks are consumed only in the enabled arm", () => {
  for (const value of [undefined, '0', 'verify', '1']) {
    const b = bridge(undefined, undefined, {__gaiusGenOffload: value});
    assert.equal(b.useWorkerHeightmapChecks(), value === '1');
  }
});

test("availability requires mirror, profile opt-in and a usable facade", () => {
  const good = {featuresEnabled: () => true, usable: () => true};
  assert.equal(bridge(good).availableNative(), true);
  assert.equal(bridge(good, {enabled: () => false}).availableNative(), false);
  assert.equal(bridge({...good, featuresEnabled: () => false}).availableNative(), false);
  assert.equal(bridge({...good, usable: () => false}).availableNative(), false);
  assert.equal(bridge(null).availableNative(), false);
  assert.equal(bridge({}).availableNative(), false);
});

test("production approval is separate from diagnostic worldgen availability", () => {
  const facade = {featuresEnabled: () => true, usable: () => true};
  const diagnostic = bridge(facade, {enabled: (kind) => kind === "worldgen"});
  assert.equal(diagnostic.availableNative(), true);
  assert.equal(diagnostic.mirrorApprovedNative(), false);
  const approved = bridge(facade, {enabled: (kind) => kind === "features"});
  assert.equal(approved.availableNative(), false);
  assert.equal(approved.mirrorApprovedNative(), true);
  assert.equal(bridge(facade, null).mirrorApprovedNative(), false);
  assert.equal(bridge(facade, {}).mirrorApprovedNative(), false);
});

test("profile semantics accepts only integer bytes with Worker config taking priority", () => {
  assert.equal(bridge(null).semanticsCodeNative(), -1);
  for (const code of [0, 1, 137, 255]) {
    assert.equal(bridge(null, null, {__gaiusFeatureSemanticsCode: code}).semanticsCodeNative(), code);
    assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig: {featuresSemanticsCode: code},
      __gaiusFeatureSemanticsCode: 42}).semanticsCodeNative(), code);
  }
  for (const code of [-1, 256, 1.5, NaN, Infinity, null, "1", true, {}, []]) {
    assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig: {featuresSemanticsCode: code},
      __gaiusFeatureSemanticsCode: 42}).semanticsCodeNative(), -1);
  }
});

test("GFIR registration copies exactly the supplied view and enforces its limit", () => {
  const image = new Int8Array([99, 3, 4, 88]);
  let stored;
  const b = bridge({registerFeatures(key, bytes) { assert.equal(key, 0); stored = bytes; return true; }});
  assert.equal(b.registerNative(0, image.subarray(1, 3), 4), true);
  image[1] = 9;
  assert.deepEqual([...stored], [3, 4]);
  assert.equal(b.registerNative(0, null, 4), false);
  assert.equal(b.registerNative(0, image, 3), false);
  assert.equal(b.registerNative(0, new Int8Array(0), 4), false);
  assert.equal(bridge(null).registerNative(0, image, 4), false);
  assert.equal(bridge({featuresUsable: (key) => key === 0}).usableNative(0), true);
  assert.equal(bridge({featuresUsable: () => false}).usableNative(0), false);
});

test("submission copies input, preserves coordinates and settles a valid result once", () => {
  const input = new Int8Array([9, 70, 83, 78, 49, 8]);
  let seen;
  let resolve;
  let reject;
  const b = bridge({submitFeatures(key, bytes, mode, done, error, cx, cz) {
    assert.equal(key, 0); assert.equal(mode, 0); assert.equal(cx, -2); assert.equal(cz, 7);
    seen = bytes; resolve = done; reject = error;
  }});
  const r = submit(b, input.subarray(1, 5));
  input[1] = 0;
  assert.deepEqual([...seen], [70, 83, 78, 49]);
  assert.equal(r.accepted, true);
  resolve(new Uint8Array([70, 68, 70, 49, 255]).buffer);
  reject("late error"); resolve(new Uint8Array([1]).buffer);
  assert.deepEqual(r.results, [[70, 68, 70, 49, -1]]);
  assert.deepEqual(r.errors, []);
});

test("invalid inputs and missing facade fail once without submitting", () => {
  for (const [bytes, mode, limit] of [[null, 0, 64], [new Int8Array(0), 0, 64],
    [new Int8Array(5), 0, 4], [new Int8Array(4), -1, 64], [new Int8Array(4), 3, 64]]) {
    const r = submit(bridge({submitFeatures() { assert.fail("invalid input submitted"); }}), bytes, mode, limit);
    assert.equal(r.accepted, false); assert.equal(r.errors.length, 1); assert.equal(r.results.length, 0);
  }
  const missing = submit(bridge(null));
  assert.equal(missing.accepted, false); assert.match(missing.errors[0], /facade missing/);
});

test("invalid and oversized results fail once before invoking the Java copy callback", () => {
  for (const result of [null, {}, new Uint8Array([1]), new ArrayBuffer(0), new ArrayBuffer(65)]) {
    const r = submit(bridge({submitFeatures(_key, _bytes, _mode, done, error) {
      done(result); error("late"); done(new ArrayBuffer(1));
    }}));
    assert.equal(r.results.length, 0); assert.deepEqual(r.errors, ["transient:features-invalid-result"]);
  }
});

test("synchronous failure and decline preserve exactly one error", () => {
  const thrown = submit(bridge({submitFeatures() { throw new Error("worker failed"); }}));
  assert.equal(thrown.accepted, false); assert.deepEqual(thrown.errors, ["transient:features-bridge-failed"]);
  const declined = submit(bridge({submitFeatures(_key, _bytes, _mode, done, error) {
    error("transient:features-declined:unsupported"); error("late"); done(new ArrayBuffer(1));
  }}));
  assert.deepEqual(declined.errors, ["transient:features-declined:unsupported"]);
  assert.deepEqual(declined.results, []);
});

test("production copy body preserves signed byte values", () => {
  const output = new Int8Array(3);
  bridge(null).copyNative(new Int8Array([-1, 0, 127]), output);
  assert.deepEqual([...output], [-1, 0, 127]);
});

test("the actual facade routes the bridge job and returns bounded bytes asynchronously", async () => {
  const submitted = [];
  const context = vm.createContext({
    ArrayBuffer, DataView, Uint8Array, Int8Array, BigInt, URLSearchParams, queueMicrotask,
    __gaiusWorldgenKernelConfig: {host: "shared", featuresSupported: true, featuresEnabled: true},
    GaiusKernelMirror: {enabled: () => true},
    __gaiusKernelClient: {
      available: () => true,
      submit(kind, input, opts) {
        submitted.push({kind, opts});
        const result = new ArrayBuffer(20);
        const view = new DataView(result);
        view.setUint32(0, 0x53524b47, true);
        view.setUint16(4, 1, true);
        view.setUint32(8, new DataView(input).getUint32(8, true), true);
        view.setUint32(12, 4, true);
        new Uint8Array(result, 16).set([70, 68, 70, 49]);
        return Promise.resolve(result);
      },
    },
  });
  for (const name of ["worldgen-job.js", "worldgen-kernel.js"]) {
    vm.runInContext(readFileSync(new URL("../web/kernels/" + name, import.meta.url), "utf8"), context);
  }
  const b = bridge(context.GaiusWorldgenKernel);
  assert.equal(b.availableNative(), true);
  assert.equal(b.registerNative(0, new Int8Array([1, 2, 3]), 4), true);
  const r = submit(b);
  assert.equal(r.accepted, true);
  for (let i = 0; i < 20; i++) await Promise.resolve();
  assert.deepEqual(r.results, [[70, 68, 70, 49]]);
  assert.deepEqual(r.errors, []);
  const job = submitted.find((entry) => entry.kind === "features");
  assert.equal(job.opts.kernel, "worldgen");
  assert.equal(job.opts.cx, -2);
  assert.equal(job.opts.cz, 7);
  assert.equal(job.opts.retry, false);
  assert.equal(context.GaiusWorldgenKernel.pending(), 0);
});

test("direct counter publisher updates __gaiusWorldgenStats.features without JSON.parse", () => {
  const ctx = vm.createContext({});
  const body = bodies.get("publishCountersNative");
  const publishCounters = vm.runInContext(`(function(${body.params.join(",")}) {${body.script}\n})`, ctx);
  assert.equal(publishCounters(1, 10, 6, 4, 2, 0, 1, 0, 0, 0, 0, "NEIGHBOUR_STATUS_OR_BLENDER", 4, "VERIFY_SUBTICK_CHANGED", 1), true);
  assert.deepEqual(JSON.parse(JSON.stringify(ctx.__gaiusWorldgenStats.features)), {
    featureGenerators: 1,
    dispatched: 10,
    installed: 6,
    declined: 4,
    verified: 2,
    verifyMismatches: 0,
    verifyDeclined: 1,
    reentrant: 0,
    sequenceUnavailableErrors: 0,
    untaggedDeclineErrors: 0,
    untaggedVerifyErrors: 0,
    errors: 0,
    lastDecline: "NEIGHBOUR_STATUS_OR_BLENDER",
    declinedByReason: {NEIGHBOUR_STATUS_OR_BLENDER: 4},
    lastVerify: "VERIFY_SUBTICK_CHANGED",
    verifyDeclinedByReason: {VERIFY_SUBTICK_CHANGED: 1},
  });
});

test("verify is an explicit enabled-Worker diagnostic switch", () => {
  for (const config of [undefined, null, {}, {featuresVerify: true},
    {featuresEnabled: true}, {featuresEnabled: true, featuresVerify: 1},
    {featuresEnabled: false, featuresVerify: true}]) {
    assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig: config}).verifyEnabledNative(), false);
  }
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true, featuresVerify: true}}).verifyEnabledNative(), true);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true, featuresVerify: true}}).verifyBackgroundNative(), true);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true, featuresVerify: true, featuresVerifySync: true}}).verifyBackgroundNative(), false);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true}}).deferUntilWorldEnteredNative(), true);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true, featuresEagerInit: true}}).deferUntilWorldEnteredNative(), false);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true}}).deferTicksAfterPlayerJoinNative(), 20);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true, featuresDeferTicks: 35}}).deferTicksAfterPlayerJoinNative(), 35);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true, featuresEagerInit: true, featuresDeferTicks: 35}}).deferTicksAfterPlayerJoinNative(), 0);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: false}}).prewarmEnabledNative(), false);
  assert.equal(bridge(null, null, {__gaiusFeaturesPrewarm: true}).prewarmEnabledNative(), true);
  assert.equal(bridge(null, null, {__gaiusWorldgenKernelConfig:
    {featuresEnabled: true}}).prewarmEnabledNative(), true);
  const reentrantCtx = vm.createContext({});
  const recBody = bodies.get("recordReentrantNative");
  const rec = vm.runInContext(`(function(${recBody.params.join(",")}) {${recBody.script}\n})`, reentrantCtx);
  rec("poll");
  rec("drain");
  assert.equal(reentrantCtx.__gaiusFeaturesReentrantCount, 2);
});


test("FEATURES watchdog retries failed Java dispatch without running the task on the host stack", () => {
  const source = readFileSync(new URL("../src/main/java/dev/gaius/browser/kernel/worldgen/BrowserWorldgenKernel.java", import.meta.url), "utf8");
  const match = /@JSBody\(params = \{"attempt", "delay"\}, script = """([^]*?)"""\)\s*private static native boolean scheduleReliableTimeoutNative/.exec(source);
  assert.ok(match);
  const timers = [];
  const context = vm.createContext({setTimeout: (callback, delay) => timers.push({callback, delay})});
  const schedule = vm.runInContext(`(function(attempt, delay) {${match[1]}\n})`, context);
  let attempts = 0;
  assert.equal(schedule(() => ++attempts >= 3, 7), true);
  assert.equal(attempts, 0);
  for (const delay of [7, 16, 16]) {
    assert.equal(timers.length, 1);
    const timer = timers.shift();
    assert.equal(timer.delay, delay);
    timer.callback();
  }
  assert.equal(attempts, 3);
  assert.equal(timers.length, 0);
  assert.equal(vm.runInNewContext(`(function(attempt, delay) {${match[1]}\n})`)(() => true, 1), false);
});
