"use strict";
// Page script of genorder.html: hosts only the integrated-server Worker (no GPU, no client, no player) and hands it
// the request list of the same-order worldgen experiment (BrowserGenOrder.java). Nothing but that list asks the
// server for chunks. Based on port/scripts/climate-handoff/srvchunks/srvchunks.js (same start handoff).
(async () => {
  const q = new URLSearchParams(location.search);
  const cfg = JSON.parse(q.get("cfg"));
  const t0 = performance.now();
  const now = () => Math.round((performance.now() - t0) * 10) / 10;
  const events = [];
  const mark = (name, detail) => events.push([now(), name, detail === undefined ? "" : String(detail).slice(0, 300)]);
  const post = (path, body) => fetch(path, {method: "POST", body: JSON.stringify(body)}).catch(() => {});
  try {
    const ops = await (await fetch("/ops.txt")).text();
    const site = await (await fetch("/gaius-site.json")).json();
    const A = site.assets;
    const workerUrl = "/" + A["singleplayer-server-worker.js"];
    const scripts = ["gaius-wasm-gc-runtime.js", "gaius-jspi.js", "gaius-wasm-worker.js"].map((name) => ({name, url: "/" + A[name]}));
    const module = await WebAssembly.compile(await (await fetch("/srv.wasm")).arrayBuffer(), {builtins: ["js-string"]});
    mark("module-compiled");
    const worker = new Worker(workerUrl);
    const channel = new MessageChannel();
    let listenerReadyAt = null;
    worker.onmessage = (event) => {
      const d = event.data || {};
      mark("msg:" + d.type, d.detail !== undefined ? d.detail : (d.phase || ""));
      if (d.type === "server-listener-ready" && listenerReadyAt === null) listenerReadyAt = now();
      if (d.type === "runtime-error" || d.type === "crash") events.push([now(), "FATAL", d.type]);
    };
    worker.onerror = (e) => mark("worker-error", e.message);
    const common = {
      sessionId: "genorder-" + cfg.label, profileId: cfg.profileId, serverRuntime: "wasm", serverWasmModule: module,
      wasmRuntimeScripts: scripts, parkMain: true, prewarmWorld: true,
    };
    worker.postMessage({type: "diagnostic-config", gaiusGenOrder: ops, gaiusGenOrderRing: cfg.ring === true});
    worker.postMessage({type: "prewarm", ...common});
    mark("prewarm-posted");
    await new Promise((r) => setTimeout(r, cfg.idleMs));
    const sessionId = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
    mark("START-POSTED");
    worker.postMessage({
      ...common, sessionId, type: "start", launchGeneration: "1", worldId: "genorder-" + cfg.label + "-" + Date.now().toString(36),
      worldSeed: String(cfg.seed), newWorld: true, initialGameRules: cfg.rules,
      chunkPipelineBatching: false, worldVersion: cfg.worldVersion, storageSchema: cfg.storageSchema,
      storageDatabaseName: cfg.storageDatabaseName, storagePrefix: cfg.storagePrefix, storageOpfsDirectory: cfg.storageOpfsDirectory,
      renderDistance: 2, simulationDistance: 2, worldgenSliceMillis: 8, distanceRampIntervalMillis: 250,
      port: channel.port2,
    }, [channel.port2]);
    if (cfg.kernels) {
      const asset = (name) => new URL("/" + A[name], location.href).href;
      const entry = site.kernels.worldgen;
      const variants = {};
      for (const variant of Object.keys(entry.variants)) {
        variants[variant] = {url: new URL("/" + entry.variants[variant], location.href).href, sha256: entry.sha256[variant]};
      }
      const kernelChannel = new MessageChannel();
      const names = ["kernels/kernel-mirror.js", "kernels/kernel-policy.js", "kernels/kernel-runtime.js",
        "kernels/worldgen-job.js", "kernels/worldgen-kernel.js"];
      worker.postMessage({
        type: "gaius-kernel-port", port: kernelChannel.port2,
        kernelScripts: names.map((name) => ({name, url: asset(name)})),
        worldgenKernel: {host: "worker", kernels: {worldgen: {kinds: entry.kinds, memory: entry.memory, variants}},
          workerUrl: asset("kernels/kernel-worker.js"), biomesHandoff: cfg.handoff},
        lightKernel: {enabled: false},
        kernelSemantics: await (await fetch(asset("kernels/kernel-semantics.json"))).json(),
      }, [kernelChannel.port2]);
      kernelChannel.port1.postMessage({type: "status", status: {enabled: false, kernels: {}}});
      kernelChannel.port1.close();
      mark("kernel-port-posted");
    }
    await post("/mark", {name: "started", at: now(), listenerReadyAt});
    await new Promise((r) => setTimeout(r, cfg.runMs));
    await post("/report", {label: cfg.label, listenerReadyAt, events, final: true});
  } catch (error) {
    await post("/report", {label: cfg.label, error: String(error && error.stack || error), events});
  }
})();
