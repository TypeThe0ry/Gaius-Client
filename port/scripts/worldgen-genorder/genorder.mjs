#!/usr/bin/env node
// usage: genorder.mjs <label> <site-dir> <server-wasm> <ops.txt> <out-dump.txt> --seed N [--no-kernels] [--run-ms 600000]
//        [--idle-ms 3000] [--ring-out <file.json>]
// Same-order worldgen experiment, Wasm side: headless Chrome (no GPU) hosting only the integrated-server Worker of a
// server build; the server runs the request list of <ops.txt> (BrowserGenOrder, first ready tick) and this script
// reads the dump of every requested chunk out of the Worker (CDP) into <out-dump.txt>, in the format the JVM side
// (jvm-run.sh) writes. Run it through `bash m1/slot.sh chrome <tag> -- node genorder.mjs ...`.
import {spawn} from "node:child_process";
import {createServer} from "node:http";
import {readFileSync, existsSync, mkdirSync, rmSync, createReadStream, statSync, writeFileSync} from "node:fs";
import {join, resolve, extname} from "node:path";

const argv = process.argv.slice(2);
const [label, siteArg, wasmArg, opsArg, outArg] = argv;
const opt = (name, fallback) => {
  const i = argv.indexOf("--" + name);
  return i >= 0 ? argv[i + 1] : fallback;
};
const site = resolve(siteArg);
const html = readFileSync(join(site, "index.html"), "utf8");
const grab = (k) => JSON.parse(new RegExp(k.replace(/[$]/g, "\\$") + "\\s*=\\s*([^;]+);").exec(html)[1]);
const siteJson = JSON.parse(readFileSync(join(site, "gaius-site.json"), "utf8"));
const cfg = {label, seed: opt("seed", "26300"), runMs: Number(opt("run-ms", "900000")), idleMs: Number(opt("idle-ms", "3000")),
  kernels: !argv.includes("--no-kernels"), ring: argv.includes("--ring"), handoff: {start: "", inFlight: "", verify: "", reach: ""},
  rules: '{"minecraft:random_tick_speed":7,"minecraft:advance_time":false}',
  profileId: siteJson.profile, worldVersion: grab("__gaiusWorldVersion"), storageSchema: grab("__gaiusStorageSchema"),
  storageDatabaseName: grab("__gaiusStorageDatabaseName"), storagePrefix: grab("__gaiusStoragePrefix"),
  storageOpfsDirectory: grab("__gaiusStorageOpfsDirectory")};
const types = {".js": "text/javascript", ".html": "text/html", ".json": "application/json", ".wasm": "application/wasm", ".gz": "application/gzip"};
const here = import.meta.dirname;
let result = null;
const server = createServer((req, res) => {
  const url = new URL(req.url, "http://x");
  if (req.method === "POST" && (url.pathname === "/report" || url.pathname === "/mark")) {
    let body = ""; req.on("data", (c) => body += c);
    req.on("end", () => { if (url.pathname === "/report") result = JSON.parse(body); res.end("ok"); });
    return;
  }
  let file = url.pathname === "/genorder.html" ? resolve(here, "genorder.html")
    : url.pathname === "/genorder.js" ? resolve(here, "genorder.js")
    : url.pathname === "/ops.txt" ? resolve(opsArg)
    : url.pathname === "/srv.wasm" ? resolve(wasmArg) : join(site, decodeURIComponent(url.pathname));
  if (!existsSync(file) || statSync(file).isDirectory()) { res.statusCode = 404; res.end(); return; }
  res.setHeader("Content-Type", types[extname(file)] || "application/octet-stream");
  res.setHeader("Cross-Origin-Opener-Policy", "same-origin"); res.setHeader("Cross-Origin-Embedder-Policy", "require-corp");
  res.setHeader("Cross-Origin-Resource-Policy", "same-origin");
  createReadStream(file).pipe(res);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;
const tmp = resolve(process.env.TMPDIR || "/tmp", "genorder-" + label + "-" + process.pid);
mkdirSync(tmp, {recursive: true});
const chrome = spawn("/usr/bin/google-chrome", ["--headless=new", "--disable-gpu", "--no-sandbox", "--password-store=basic",
  `--user-data-dir=${tmp}`, "--no-first-run", "--disable-background-networking", "--js-flags=--experimental-wasm-jspi",
  "--remote-debugging-port=0", "about:blank"], {stdio: "ignore", detached: true});
let ws, nextId = 1, workerSession = null;
const waiting = new Map();
const cdp = (method, params = {}, sessionId) => new Promise((resolveCall) => {
  const id = nextId++;
  waiting.set(id, resolveCall);
  ws.send(JSON.stringify({id, method, params, ...(sessionId ? {sessionId} : {})}));
});
async function connect() {
  const portFile = join(tmp, "DevToolsActivePort");
  const deadline = Date.now() + 20000;
  while (!existsSync(portFile) && Date.now() < deadline) await new Promise((r) => setTimeout(r, 100));
  const [debugPort, path] = readFileSync(portFile, "utf8").trim().split("\n");
  ws = new WebSocket(`ws://127.0.0.1:${debugPort}${path}`);
  await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
  ws.onmessage = (event) => {
    const m = JSON.parse(event.data);
    if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); return; }
    if (m.method === "Target.attachedToTarget" && m.params.targetInfo.type === "worker" && !workerSession) {
      workerSession = m.params.sessionId;
      cdp("Runtime.enable", {}, workerSession).then(() => cdp("Runtime.runIfWaitingForDebugger", {}, workerSession));
    }
  };
  const targets = (await cdp("Target.getTargets")).result.targetInfos;
  const page = targets.find((t) => t.type === "page");
  const attach = await cdp("Target.attachToTarget", {targetId: page.targetId, flatten: true});
  const pageSession = attach.result.sessionId;
  await cdp("Runtime.enable", {}, pageSession);
  await cdp("Target.setAutoAttach", {autoAttach: true, waitForDebuggerOnStart: true, flatten: true}, pageSession);
  await cdp("Page.navigate", {url: `http://127.0.0.1:${port}/genorder.html?cfg=${encodeURIComponent(JSON.stringify(cfg))}`}, pageSession);
}
const evalWorker = async (expression) => {
  const r = await cdp("Runtime.evaluate", {expression, returnByValue: true, awaitPromise: false}, workerSession);
  if (r.result && r.result.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails).slice(0, 300));
  return r.result && r.result.result ? r.result.result.value : undefined;
};
await connect();
const deadline = Date.now() + cfg.idleMs + cfg.runMs + 60000;
let state = "none", lastLog = "", error = "";
let lastPrint = 0;
while (Date.now() < deadline && (!result || !result.error)) {
  await new Promise((r) => setTimeout(r, 2000));
  if (!workerSession) continue;
  let s;
  try {
    s = await evalWorker("(() => { const o = globalThis.__gaiusGenOrderOut; return o ? JSON.stringify({s: o.state, n: Object.keys(o.chunks).length, l: o.log.slice(-1)[0] || '', e: o.error}) : ''; })()");
  } catch (e) { continue; }
  if (!s) continue;
  const o = JSON.parse(s);
  state = o.s; lastLog = o.l; error = o.e;
  if (Date.now() - lastPrint > 20000) { lastPrint = Date.now(); console.log(`genorder ${label} state=${state} chunks=${o.n} ${lastLog}`); }
  if (state === "done" || state === "error") break;
}
let out = "";
if (state === "done") {
  const keys = JSON.parse(await evalWorker("JSON.stringify(Object.keys(globalThis.__gaiusGenOrderOut.chunks).map(Number).sort((a, b) => a - b))"));
  for (const k of keys) {
    out += "OP " + k + "\n" + await evalWorker(`globalThis.__gaiusGenOrderOut.chunks[${k}]`);
  }
  out += "TABLE\n" + await evalWorker("globalThis.__gaiusGenOrderOut.table") + "ENDTABLE\n";
  out += "SUMMARY " + await evalWorker("globalThis.__gaiusGenOrderOut.summary") + "\n";
  writeFileSync(resolve(outArg), out);
  console.log(`genorder ${label} DONE ${await evalWorker("globalThis.__gaiusGenOrderOut.summary")}`);
}
if (workerSession && state === "done") {
  // worldgen statistics of the Worker (kernel jobs, installs, fallbacks): proves which path generated the terrain
  try {
    const stats = await evalWorker("JSON.stringify({kernel: (globalThis.GaiusWorldgenKernel && globalThis.GaiusWorldgenKernel.telemetry) ? globalThis.GaiusWorldgenKernel.telemetry() : null, worldgen: globalThis.__gaiusWorldgenStats || null}, (k, v) => (typeof v === 'object' && v && Array.isArray(v) && v.length > 64) ? ('array(' + v.length + ')') : v)");
    writeFileSync(resolve(outArg) + ".stats.json", stats || "null");
  } catch (e) { console.log("stats read failed " + e); }
}
if (opt("ring-out", null)) {
  try {
    const ring = await evalWorker("JSON.stringify(globalThis.__gaiusGenOrderRing || [])");
    writeFileSync(resolve(opt("ring-out", "")), ring);
  } catch (e) { console.log("ring read failed " + e); }
}
try { ws.close(); } catch {}
try { process.kill(-chrome.pid, "SIGTERM"); } catch {}
server.close();
await new Promise((r) => setTimeout(r, 1500));
try { rmSync(tmp, {recursive: true, force: true, maxRetries: 5}); } catch {}
if (state !== "done") { console.log(`genorder ${label} FAILED state=${state} error=${error} result=${JSON.stringify(result || {}).slice(0, 400)}`); process.exit(1); }
