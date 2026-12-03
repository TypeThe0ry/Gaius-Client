import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import {fileURLToPath} from "node:url";

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (rel) => fs.readFileSync(path.join(rootDir, rel), "utf8");

// 1. KernelRuntime.setMaxSize / setIdleUnloadMs dynamic capping and restoration
{
  const terminated = [];
  class FakeWorker {
    constructor() {
      this.messages = [];
      this.onmessage = null;
    }
    postMessage(msg) { this.messages.push(msg); }
    terminate() { terminated.push(this); }
  }
  const sandbox = {
    URL,
    URLSearchParams,
    Blob,
    MessageChannel,
    performance,
    console,
    setTimeout,
    clearTimeout,
    setInterval: () => 1,
    clearInterval: () => {},
    navigator: {hardwareConcurrency: 20, deviceMemory: 8, userAgent: "Chrome"},
    WebAssembly,
    Worker: FakeWorker,
    location: {href: "https://example.test/index.html", search: ""},
  };
  sandbox.globalThis = sandbox;
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(read("port/web/kernels/kernel-policy.js"), sandbox);
  vm.runInContext(read("port/web/kernels/kernel-runtime.js"), sandbox);
  sandbox.GaiusKernelMirror = {enabled: () => true};

  const rt = sandbox.GaiusKernelRuntime.create({
    workerUrl: "https://example.test/kernel-worker.js",
    kernels: {mesher: {kinds: ["mesh_section"], variants: {}}},
  });
  assert.equal(rt.plan.initial, 6, "20-core 8GB desktop starts with 6 kernel workers");
  assert.equal(rt.plan.ceiling, 8, "20-core 8GB desktop ceiling is 8");
  assert.equal(rt.slots.length, 6);

  // Dynamically cap to 4 (RD >= 20) and verify trimNow does not shrink pool below 4
  assert.equal(rt.setMaxSize(4), 4);
  assert.equal(rt.slots.length, 4, "surplus idle workers retired immediately");
  assert.equal(terminated.length, 2, "two surplus workers terminated");
  assert.equal(rt.setIdleUnloadMs(10000), 10000);
  rt.trimNow();
  assert.equal(rt.sizer.size, 4, "trimNow must not shrink pool below capped size");
  assert.equal(rt.externalPressure, 0, "trimNow must not raise externalPressure");

  // Restore when distance drops below threshold
  assert.equal(rt.setMaxSize(null), 8);
  assert.equal(rt.setIdleUnloadMs(null), 60000);
  rt.terminate();
  console.log("ok   KernelRuntime dynamic setMaxSize & setIdleUnloadMs");
}

// 2. gaius-boot.js rd32memcap auto threshold (RD >= 20), =0 off, =1 forced on, and RD8 untouched
function runBootCase(search) {
  const posted = [];
  const runtimeCalls = {maxSizes: [], idleUnloads: [], pressures: []};
  let createdOptions = null;
  class FakeWorker {
    postMessage(msg) { posted.push(msg); }
    addEventListener() {}
  }
  const fakeRuntime = {
    terminated: false,
    available: () => true,
    attachPort: () => {},
    detachPort: () => {},
    setViewer: () => {},
    setMaxSize(n) { runtimeCalls.maxSizes.push(n); return n; },
    setIdleUnloadMs(ms) { runtimeCalls.idleUnloads.push(ms); return ms; },
    reportPressure(p) { runtimeCalls.pressures.push(p); },
    terminate() { this.terminated = true; },
  };
  const timers = [];
  const intervalCalls = [];
  const timeoutCalls = [];
  const tpGuardBudgets = [];
  const head = {attributes: {}, dataset: {}, setAttribute() {}, appendChild(n) { return n; }};
  const sandbox = {
    URL,
    URLSearchParams,
    MessageChannel,
    ArrayBuffer,
    Uint8Array,
    Blob,
    JSON,
    Promise,
    Object,
    Array,
    Map,
    TextDecoder,
    DataView,
    isSecureContext: true,
    performance: {
      now: () => 1000,
      mark() {},
      memory: {usedJSHeapSize: 100 * 1048576, jsHeapSizeLimit: 4096 * 1048576},
      getEntriesByType: () => [],
    },
    console: {log() {}, warn() {}, error() {}},
    setTimeout: (fn, ms) => { const id = timers.push(fn); timeoutCalls.push({fn, ms}); return {unref() {}, id, ms}; },
    clearTimeout: () => {},
    setInterval: (fn, ms) => { intervalCalls.push({fn, ms}); return intervalCalls.length; },
    clearInterval: () => {},
    navigator: {hardwareConcurrency: 20, deviceMemory: 8, userAgent: "Chrome"},
    location: {protocol: "https:", href: "https://example.test/index.html" + search, search},
    document: {
      readyState: "loading",
      visibilityState: "visible",
      head,
      documentElement: head,
      createElement: () => ({attributes: {}, setAttribute() {}}),
      getElementById: () => null,
      querySelector: () => null,
    },
    localStorage: {getItem: () => null, setItem() {}},
    Worker: FakeWorker,
    WebAssembly: {validate: () => true, Suspending() {}, promising() {}},
    addEventListener: () => {},
    fetch: async () => { throw new Error("no network"); },
    DecompressionStream,
    __gaiusSite: {
      profile: "26.3",
      assets: {
        "classes.wasm": "classes.aaaaaaaaaaaaaaaa.wasm",
        "singleplayer-server.wasm": "singleplayer-server.bbbbbbbbbbbbbbbb.wasm",
        "gaius-wasm-gc-runtime.js": "gaius-wasm-gc-runtime.cccccccccccccccc.js",
        "gaius-jspi.js": "gaius-jspi.dddddddddddddddd.js",
        "gaius-wasm-boot.js": "gaius-wasm-boot.eeeeeeeeeeeeeeee.js",
        "gaius-wasm-worker.js": "gaius-wasm-worker.ffffffffffffffff.js",
      },
    },
    __gaiusWasm: {exports: {BrowserRenderScheduler: {setTpGuardBudget(v) { tpGuardBudgets.push(v); }}}},
    GaiusKernelPolicy: {},
    GaiusKernelRuntime: {
      create(opts) { createdOptions = opts; return fakeRuntime; },
    },
  };
  sandbox.globalThis = sandbox;
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(read("port/web/boot/gaius-boot.js"), sandbox);
  // Publish fake runtime as if runtime() resolved
  return {sandbox, posted, runtimeCalls, fakeRuntime, intervalCalls, timeoutCalls, tpGuardBudgets,
    getCreatedOptions: () => createdOptions};
}

{
  // Auto mode: RD8 keeps rd32MemCap off and leaves start message unmodified
  const c = runBootCase("");
  assert.equal(c.sandbox.__gaiusRd32MemCap.mode, "auto");
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, false);
  const w = new c.sandbox.Worker();
  w.postMessage({type: "start", renderDistance: 8, simulationDistance: 6});
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, false);
  assert.equal(Object.hasOwn(c.posted[0], "rd32MemCap"), false, "RD8 start message untouched");

  // Switching to RD19 stays off
  w.postMessage({type: "distances", renderDistance: 19, simulationDistance: 6});
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, false);
  assert.equal(Object.hasOwn(c.posted[1], "rd32MemCap"), false, "RD19 distances untouched");

  // Switching to RD20 activates automatically
  w.postMessage({type: "distances", renderDistance: 20, simulationDistance: 6});
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, true);
  assert.equal(c.posted[2].rd32MemCap, true);

  // Switching back to RD8 deactivates and notifies server worker
  w.postMessage({type: "distances", renderDistance: 8, simulationDistance: 6});
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, false);
  assert.equal(c.posted[3].rd32MemCap, false);

  // Starting directly at RD32 activates immediately
  w.postMessage({type: "start", renderDistance: 32, simulationDistance: 6});
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, true);
  assert.equal(c.posted[4].rd32MemCap, true);
  assert.equal(c.sandbox.__gaiusRd32MemCap.kernelMaxSize, 4);

  // Page emergency GC sends rd32-gc-hint to active server worker
  c.sandbox.__gaiusHeapGuard.collect("emergency");
  assert.equal(c.posted.some((m) => m.type === "rd32-gc-hint" && m.reason === "emergency"), true);
  console.log("ok   gaius-boot.js auto RD>=20 threshold, RD8 untouched, and server GC hint");
}

{
  // Explicit ?rd32memcap=0 disables even at RD32
  const c = runBootCase("?rd32memcap=0");
  assert.equal(c.sandbox.__gaiusRd32MemCap.mode, "off");
  const w = new c.sandbox.Worker();
  w.postMessage({type: "start", renderDistance: 32, simulationDistance: 6});
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, false);
  assert.equal(Object.hasOwn(c.posted[0], "rd32MemCap"), false);
  console.log("ok   gaius-boot.js ?rd32memcap=0 forces off at RD32");
}

{
  // Explicit ?rd32memcap=1 forces on even at RD8
  const c = runBootCase("?rd32memcap=1");
  assert.equal(c.sandbox.__gaiusRd32MemCap.mode, "on");
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, true);
  const w = new c.sandbox.Worker();
  w.postMessage({type: "start", renderDistance: 8, simulationDistance: 6});
  assert.equal(c.sandbox.__gaiusRd32MemCap.active, true);
  assert.equal(c.posted[0].rd32MemCap, true);
  console.log("ok   gaius-boot.js ?rd32memcap=1 forces on at RD8");
}

// 3. worldgen-kernel.js compact indices gated on FLAG_COMPACT_INDICES & __gaiusRd32MemCap
{
  let lastResult = null;
  const fakeChunk = {
    chunkX: 1, chunkZ: -2, minY: -64, sectionCount: 4,
    sections: [
      {palette: new Uint32Array([0]), bits: 0, indices: null},
      {palette: new Uint32Array([1, 2]), bits: 8, indices: new Uint8Array(4096).fill(1)},
      {palette: new Uint32Array([0]), bits: 0, indices: null},
      {palette: new Uint32Array([3, 4]), bits: 16, indices: new Uint16Array(4096).fill(1)},
    ],
    worldSurface: new Int32Array(256),
    oceanFloor: new Int32Array(256),
    postProcessing: new Int32Array(0),
    biomes: null,
  };
  const sandbox = {
    Int8Array, Int32Array, Uint8Array, Uint16Array, Uint32Array, ArrayBuffer, DataView,
    performance, console, setTimeout, clearTimeout, setInterval: () => 1, clearInterval: () => {},
    queueMicrotask,
    GaiusKernelMirror: {enabled: () => true},
    GaiusWorldgenJob: {
      FLAG_SURFACE: 1, FLAG_BIOMES: 2,
      generator: (key, ir) => ({key, ir}),
      terrain: async () => fakeChunk,
    },
    __gaiusKernelClient: {available: () => true, submit: async () => new ArrayBuffer(0)},
    __gaiusRd32MemCap: false,
  };
  sandbox.globalThis = sandbox;
  sandbox.self = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(read("port/web/kernels/worldgen-kernel.js"), sandbox);
  const wg = sandbox.GaiusWorldgenKernel;
  assert.equal(wg.FLAG_COMPACT_INDICES, 1 << 9);
  wg.registerGenerator(1, new Uint8Array([1, 2, 3]));

  // Off: dense layout (4 * 4096)
  await new Promise((resolve, reject) => {
    wg.submitTerrain(1, 1, -2, 1 | wg.FLAG_COMPACT_INDICES, new Int32Array(9), (res) => {
      lastResult = res; resolve();
    }, reject, null);
  });
  assert.equal(lastResult.compactIndices, 0);
  assert.equal(lastResult.indices.length, 4 * 4096);

  // On: compact layout (only 2 non-uniform sections * 4096)
  sandbox.__gaiusRd32MemCap = true;
  await new Promise((resolve, reject) => {
    wg.submitTerrain(1, 1, -2, 1 | wg.FLAG_COMPACT_INDICES, new Int32Array(9), (res) => {
      lastResult = res; resolve();
    }, reject, null);
  });
  assert.equal(lastResult.compactIndices, 1);
  assert.equal(lastResult.indices.length, 2 * 4096, "uniform sections omitted from indices");
  assert.equal(lastResult.uniform[0], 1);
  assert.equal(lastResult.uniform[1], 0);
  assert.equal(lastResult.uniform[2], 1);
  assert.equal(lastResult.uniform[3], 0);
  assert.equal(lastResult.indices[0], 1);
  assert.equal(lastResult.indices[4096], 1);
  console.log("ok   worldgen-kernel.js compactIndices gated by __gaiusRd32MemCap");
}

// 4. server-worker-bootstrap.js serverHeapGuard static/behavioral verification
{
  const src = read("port/web/singleplayer/server-worker-bootstrap.js");
  assert.match(src, /const serverHeapGuard = \(\(\) => \{/);
  assert.match(src, /new ArrayBuffer\(Math\.pow\(2, 34\)\)/);
  assert.match(src, /if \(message\.type === "rd32-gc-hint"\)/);
  assert.match(src, /serverHeapGuard\.setEnabled\(message\.rd32MemCap === true\)/);
  assert.match(src, /serverHeapGuard\.stop\(\)/);
  // Extract and unit-test serverHeapGuard state machine with fake clock & ArrayBuffer collector
  const startIdx = src.indexOf("const serverHeapGuard = (() => {");
  const endIdx = src.indexOf("const gaiusPostMessage = root.postMessage.bind(root);", startIdx);
  assert.ok(startIdx > 0 && endIdx > startIdx);
  const block = src.slice(startIdx, endIdx);
  let clockMs = 1000;
  let intervalFn = null;
  const timeoutFns = [];
  let gcCalls = 0;
  const storageStats = {opfsFullWrites: 0, opfsPatchWrites: 0, cacheMisses: 0, cacheHits: 0};
  const sandbox = {
    root: {},
    Date,
    Math,
    Number,
    String,
    storageStats,
    runtimeStarted: true,
    stopRequested: false,
    stopping: false,
    monotonicMillis: () => clockMs,
    setInterval: (fn) => { intervalFn = fn; return 42; },
    clearInterval: () => { intervalFn = null; },
    setTimeout: (fn) => { timeoutFns.push(fn); return timeoutFns.length; },
    clearTimeout: () => { timeoutFns.length = 0; },
    ArrayBuffer: class {
      constructor(size) {
        if (size === Math.pow(2, 34)) {
          gcCalls++;
          throw new RangeError("simulated OOM trigger");
        }
      }
    },
  };
  sandbox.root.__gaiusNetworkStats = {localFlushBytes: 0};
  sandbox.root.GaiusWorldgenKernel = {telemetry: () => ({completed: sandbox._wg || 0})};
  sandbox._wg = 0;
  vm.createContext(sandbox);
  vm.runInContext(block + "\nglobalThis._guard = serverHeapGuard;", sandbox);
  const guard = sandbox._guard;

  // Disabled by default (RD8): no timer, hint ignored
  assert.equal(sandbox.root.__gaiusServerHeapGuard.enabled, false);
  assert.equal(intervalFn, null);
  assert.equal(guard.hint("emergency"), false);

  // Enable (RD >= 20)
  guard.setEnabled(true);
  assert.equal(sandbox.root.__gaiusServerHeapGuard.enabled, true);
  assert.equal(typeof intervalFn, "function");

  // Startup sweep at +14s with >=2 MiB flushed
  clockMs += 15000;
  sandbox.root.__gaiusNetworkStats.localFlushBytes = 3 * 1048576;
  intervalFn();
  assert.equal(timeoutFns.length, 1);
  timeoutFns.shift()();
  assert.equal(gcCalls, 1);
  assert.equal(sandbox.root.__gaiusServerHeapGuard.lastReason, "startup-sweep");

  // Burst sweep at +15s with >=12 MiB flushed
  clockMs += 16000;
  sandbox.root.__gaiusNetworkStats.localFlushBytes += 14 * 1048576;
  intervalFn();
  assert.equal(timeoutFns.length, 1);
  timeoutFns.shift()();
  assert.equal(gcCalls, 2);
  assert.equal(sandbox.root.__gaiusServerHeapGuard.lastReason, "burst-sweep");

  // Post-burst settle sweep: accumulate 5 MiB then 2 quiet ticks after 8s cooldown
  clockMs += 2000;
  sandbox.root.__gaiusNetworkStats.localFlushBytes += 5 * 1048576;
  intervalFn();
  assert.equal(timeoutFns.length, 0);
  clockMs += 4000;
  intervalFn(); // quiet tick 1
  assert.equal(timeoutFns.length, 0);
  clockMs += 4000;
  intervalFn(); // quiet tick 2, >=8s since last GC
  assert.equal(timeoutFns.length, 1);
  timeoutFns.shift()();
  assert.equal(gcCalls, 3);
  assert.equal(sandbox.root.__gaiusServerHeapGuard.lastReason, "post-burst-settle");

  // Page hint after 10s cooldown with activity
  clockMs += 11000;
  sandbox._wg += 10;
  assert.equal(guard.hint("emergency"), true);
  timeoutFns.shift()();
  assert.equal(gcCalls, 4);
  assert.equal(sandbox.root.__gaiusServerHeapGuard.lastReason, "page-hint:emergency");

  // Stop cleans up timer
  guard.stop();
  assert.equal(intervalFn, null);
  assert.equal(sandbox.root.__gaiusServerHeapGuard.enabled, false);
  console.log("ok   server-worker-bootstrap.js serverHeapGuard burst/settle/hint/stop");
}

// 5. tpguard default = auto (RD>=20 installed, RD<20 fully detached), overrides, armed window
{
  const rd8Sampler = (c) => c.intervalCalls.some((i) => i.ms === 100);
  // Default auto: nothing exists before the render distance is known.
  const auto = runBootCase("");
  assert.equal(auto.sandbox.__gaiusTpGuard, undefined, "no state before RD is known");
  assert.equal(auto.sandbox.__gaiusTpGuardNow, undefined, "no manual hook before RD is known");
  assert.equal(rd8Sampler(auto), false, "no sampling timer before RD is known");
  const aw = new auto.sandbox.Worker();
  aw.postMessage({type: "start", renderDistance: 8, simulationDistance: 6});
  assert.equal(auto.sandbox.__gaiusTpGuard, undefined, "RD8 keeps no guard state object");
  assert.equal(auto.sandbox.__gaiusTpGuardNow, undefined, "RD8 keeps no manual-arm hook");
  assert.equal(rd8Sampler(auto), false, "RD8 installs no sampling timer");
  assert.equal(auto.intervalCalls.filter((i) => i.ms === 100).length, 0, "RD8 has zero 100 ms timers");
  assert.equal(auto.tpGuardBudgets.length, 0, "RD8 never swaps the scheduler budget");
  aw.postMessage({type: "distances", renderDistance: 19, simulationDistance: 6});
  assert.equal(auto.sandbox.__gaiusTpGuard, undefined, "RD19 stays fully detached");
  assert.equal(auto.sandbox.__gaiusTpGuardNow, undefined, "RD19 keeps no manual-arm hook");
  assert.equal(auto.intervalCalls.filter((i) => i.ms === 100).length, 0, "RD19 has zero 100 ms timers");
  assert.equal(auto.tpGuardBudgets.length, 0, "RD19 never swaps the scheduler budget");

  // RD20 installs exactly one sampler and exposes the manual hook.
  aw.postMessage({type: "distances", renderDistance: 20, simulationDistance: 6});
  assert.equal(auto.sandbox.__gaiusTpGuard.enabled, true, "RD20 default enables the guard");
  assert.notEqual(auto.sandbox.__gaiusTpGuard.timer, null, "RD20 installs the sampler");
  assert.equal(auto.intervalCalls.filter((i) => i.ms === 100).length, 1, "RD20 installs one 100 ms timer");
  assert.equal(typeof auto.sandbox.__gaiusTpGuardNow, "function", "RD20 exposes the manual hook");

  // Dropping to RD8 uninstalls and restores the stock scheduler budget.
  auto.sandbox.__gaiusMinecraftState = {level: {}, player: {x: 0, y: 64, z: 0}};
  assert.equal(auto.sandbox.__gaiusTpGuardNow("arm-before-drop"), true);
  assert.deepEqual(auto.tpGuardBudgets, [true], "arming swaps in the guarded budget once");
  aw.postMessage({type: "distances", renderDistance: 8, simulationDistance: 6});
  assert.equal(auto.sandbox.__gaiusTpGuard, undefined, "dropping to RD8 removes the state object");
  assert.equal(auto.sandbox.__gaiusTpGuardNow, undefined, "dropping to RD8 removes the manual hook");
  assert.deepEqual(auto.tpGuardBudgets, [true, false], "dropping to RD8 restores the stock budget");

  // RD32 default installs again.
  aw.postMessage({type: "start", renderDistance: 32, simulationDistance: 6});
  assert.equal(auto.sandbox.__gaiusTpGuard.enabled, true, "RD32 default is on");

  // ?tpguard=0 forces off even at RD32 and keeps zero state.
  const off = runBootCase("?tpguard=0");
  const ow = new off.sandbox.Worker();
  ow.postMessage({type: "start", renderDistance: 32, simulationDistance: 6});
  assert.equal(off.sandbox.__gaiusTpGuard, undefined, "?tpguard=0 keeps no state at RD32");
  assert.equal(off.sandbox.__gaiusTpGuardNow, undefined, "?tpguard=0 keeps no manual hook");
  assert.equal(off.intervalCalls.filter((i) => i.ms === 100).length, 0, "?tpguard=0 installs no timer");
  assert.equal(off.tpGuardBudgets.length, 0, "?tpguard=0 never swaps the scheduler budget");

  // ?tpguard=1 forces on even below RD20 (used by the A/B verification).
  const forced = runBootCase("?tpguard=1");
  assert.equal(forced.sandbox.__gaiusTpGuard.mode, "on");
  assert.equal(forced.sandbox.__gaiusTpGuard.enabled, true, "?tpguard=1 enables the guard at boot");
  assert.notEqual(forced.sandbox.__gaiusTpGuard.timer, null, "?tpguard=1 installs the sampler at boot");
  const fw = new forced.sandbox.Worker();
  fw.postMessage({type: "start", renderDistance: 8, simulationDistance: 6});
  assert.equal(forced.sandbox.__gaiusTpGuard.enabled, true, "?tpguard=1 stays forced on at RD8");

  // Default (auto) at RD32: arming collects the page heap once, asks the server Worker to
  // collect, swaps the scheduler budget, and opens one 30 s window that then restores it.
  const c = runBootCase("");
  const w = new c.sandbox.Worker();
  w.postMessage({type: "start", renderDistance: 32, simulationDistance: 6});
  assert.equal(c.sandbox.__gaiusTpGuard.enabled, true, "default on at RD32");
  const collections = c.sandbox.__gaiusHeapGuard.collections;
  c.sandbox.__gaiusMinecraftState = {level: {}, player: {x: 0, y: 64, z: 0}};
  assert.equal(c.sandbox.__gaiusTpGuardNow("pre-tp"), true);
  assert.equal(c.sandbox.__gaiusTpGuard.activations, 1, "arming activates one window");
  assert.equal(c.sandbox.__gaiusTpGuard.triggers.length, 1);
  assert.equal(c.sandbox.__gaiusTpGuard.triggers[0].source, "pre-tp");
  assert.equal(c.sandbox.__gaiusTpGuard.activeUntil, 1000 + 30000, "30 s window");
  assert.equal(c.sandbox.__gaiusHeapGuard.collections, collections + 1, "page heap collected once");
  assert.equal(c.sandbox.__gaiusHeapGuard.lastReason, "tpguard");
  assert.equal(c.posted.some((m) => m.type === "rd32-gc-hint" && m.reason === "emergency"), true,
    "server Worker asked to collect before the destination finishes loading");
  assert.deepEqual(c.tpGuardBudgets, [true], "arming swaps in the guarded scheduler budget");
  const restore = c.timeoutCalls.filter((t) => t.ms === 30000).pop();
  assert.notEqual(restore, undefined, "arming schedules one 30 s restore");
  restore.fn();
  assert.equal(c.sandbox.__gaiusTpGuard.active, false, "restore closes the window");
  assert.equal(c.sandbox.__gaiusTpGuard.activeUntil, 0, "restore clears activeUntil");
  assert.equal(c.sandbox.__gaiusTpGuard.restoreTimer, null, "restore clears its timer handle");
  assert.deepEqual(c.tpGuardBudgets, [true, false], "restore returns the stock scheduler budget");
  console.log("ok   tpguard auto default (RD>=20 install, RD<20 fully detached) + overrides + window");
}

// 6. Scheduler hot paths carry no teleport-guard switch: RD8 runs the stock budget code.
{
  const scheduler = read("port/src/main/java/dev/gaius/browser/BrowserRenderScheduler.java");
  assert.equal(/tpGuardActive|readTpGuardActive/.test(scheduler), false,
    "no per-frame/per-section guard flag or reader remains");
  assert.equal(/__gaiusTpGuard/.test(scheduler), false,
    "the scheduler never reads the JS guard object");
  assert.match(scheduler, /@JSExport\s+public static void setTpGuardBudget\(boolean active\)/,
    "the only guard hook is the install/uninstall budget swap");
  const beginFrame = scheduler.slice(
    scheduler.indexOf("public static void beginFrame()"),
    scheduler.indexOf("public static void beginFrame()") + 1200);
  assert.equal(/tpGuard|TpGuard/.test(beginFrame), false, "beginFrame has no guard read");
  const canSchedule = scheduler.slice(
    scheduler.indexOf("public static boolean canScheduleSection(int alreadyPlanned)"),
    scheduler.indexOf("public static int pendingTasks()"));
  assert.equal(/tpGuard|TpGuard/.test(canSchedule), false, "canScheduleSection has no guard branch");
  assert.match(scheduler, /Math\.min\(baseBudget\.maxPlannedSectionsPerExtract\(\), 2\)/,
    "guarded budget bakes the extract cap at install time");
  assert.match(scheduler, /Math\.min\(baseBudget\.queueHighWater\(\), 8\)/,
    "guarded budget bakes the queue high-water at install time");
  assert.match(scheduler, /private static Budget budget\(\) \{\s*return activeBudget;\s*\}/,
    "every hot budget read is a direct return without a flag or lazy-init test");
  assert.match(scheduler, /private static Budget activeBudget = baseBudget;/,
    "class initialization selects the stock budget");
  assert.match(scheduler, /activeBudget = active \? new Budget\([\s\S]*?\) : baseBudget;/,
    "only an active window creates a reduced budget, and restore drops it");
  console.log("ok   BrowserRenderScheduler reads budgets directly and allocates a reduced budget only on guard activation");
}

console.log("all rd32-memcap tests passed");
