import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {createReadStream, existsSync} from "node:fs";
import {mkdir, mkdtemp, readFile, stat, writeFile} from "node:fs/promises";
import {createServer} from "node:http";
import {dirname, join, resolve} from "node:path";
import {linuxGpuArguments, linuxGpuEnvironment} from "./linux-gpu-env.mjs";

const [label, file, out, query = "gpu=webgpu"] = process.argv.slice(2);
assert.ok(label && file && out, "usage: node relay-boot-cdp-compare.mjs <label> <html> <out.json> [query]");
const bytes = (await stat(file)).size;
const curated = JSON.parse(await readFile(new URL("../../relay-nodes.json", import.meta.url), "utf8"));
const relayHosts = new Set(curated.nodes.map(node => new URL(node.url).hostname));
const relayPattern = /relay[-_. /]|relayNode|relayRegistry|relayWarm|relayOrigin|preconnectedRelay|lastSuccessfulRelay|directPluginMiss|bridgeNodes|disabledRelays|\/(?:tunnel|health)(?:[?#]|$)/i;
const isRelayRequest = value => relayPattern.test(value) || relayHosts.has(URL.parse(value)?.hostname);
const titleIdleMs = 5000;
const expectedGpu = new URLSearchParams(query).get("gpu") ?? "webgpu";
assert.ok(["webgpu", "webgl2"].includes(expectedGpu), "select webgpu or webgl2 for the boot probe");
const root = dirname(resolve(out));
await mkdir(root, {recursive:true});
const profile = await mkdtemp(join(root, "chrome-profile-"));
const server = createServer((req, res) => {
  if (req.url.startsWith("/Gaius-26.3.html")) {
    res.writeHead(200, {"content-type":"text/html", "content-length":bytes});
    createReadStream(file).pipe(res);
  } else { res.writeHead(404); res.end(); }
});
await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
let displayNumber = 140;
while (existsSync(`/tmp/.X${displayNumber}-lock`) || existsSync(`/tmp/.X11-unix/X${displayNumber}`)) displayNumber++;
const display = `:${displayNumber}`;
const xvfb = spawn("Xvfb", [display, "-screen", "0", "1280x800x24", "-nolisten", "tcp"], {stdio:"ignore"});
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
let chrome, ws;
try {
  await wait(800);
  const env = linuxGpuEnvironment({...process.env, DISPLAY:display,
    GAIUS_CHROME_GPU_BACKEND:process.env.GAIUS_CHROME_GPU_BACKEND || "vulkan"});
  const args = linuxGpuArguments(["--no-sandbox", "--password-store=basic", "--remote-debugging-port=0",
    "--remote-allow-origins=*", `--user-data-dir=${profile}`,
    "--no-first-run", "--no-default-browser-check", "--ignore-gpu-blocklist",
    "--disable-background-networking", "--disable-component-update", "--disable-sync",
    "--no-proxy-server",
    "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1",
    "--window-size=1280,800",
    ...(env.GAIUS_CHROME_GPU_BACKEND === "vulkan" ? ["--enable-features=Vulkan"] : []),
    "about:blank"], env);
  chrome = spawn(process.env.CHROME_BIN || "google-chrome", args, {env, stdio:["ignore","ignore","pipe"]});
  await writeFile(`${out}.pids.json`, JSON.stringify({chrome:chrome.pid,xvfb:xvfb.pid,runner:process.pid}));
  let chromeLog = ""; chrome.stderr.on("data", data => chromeLog += data);
  let targets;
  for (let i=0; i<100; i++) {
    try {
      const port = Number((await readFile(join(profile, "DevToolsActivePort"), "utf8")).split("\n")[0]);
      targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      if (targets.some(t => t.type === "page")) break;
    }
    catch {} await wait(200);
  }
  const target = targets?.find(t => t.type === "page");
  assert.ok(target, "Chrome did not expose a page target");
  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen=resolve; ws.onerror=reject; });
  let next = 0;
  let events = [];
  let children = new Map();
  const pending = new Map();
  const send = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
    const id = ++next;
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(Error(`CDP timeout ${method}`));
    }, 45000).unref();
    pending.set(id, {method, resolve, reject, timer});
    ws.send(JSON.stringify({id, method, params, sessionId}));
  });
  const autoAttach = {autoAttach: true, waitForDebuggerOnStart: true, flatten: true};
  const observation = String.raw`
    (() => {
      const g = globalThis;
      const kinds = ['fetch','webSocket','setTimeout','setInterval','localStorage'];
      const zero = () => Object.fromEntries(kinds.map(kind => [kind, 0]));
      const s = g.__relayBootEvidence = {counts: zero(), allCounts: zero(), calls: [], marks: {}, timings: [], bridgePhases: [], preconnects: []};
      const isPage = typeof document !== 'undefined';
      const relayPattern = ${relayPattern};
      const relayHosts = new Set(${JSON.stringify([...relayHosts])});
      const hooks = [];
      const record = (kind, value, extra = {}) => {
        const at = performance.now();
        const text = String(value ?? '');
        const stack = new Error().stack;
        const relay = relayPattern.test(text) || relayPattern.test(stack) || relayHosts.has(URL.parse(text, location.href)?.hostname);
        s.allCounts[kind]++;
        if (relay) s.counts[kind]++;
        if (relay || s.calls.length < 20000) s.calls.push({kind, at, value: text.slice(0, 250), relay,
          ...(relay ? {stack} : {}), ...extra});
        if (!isPage) g.__gaiusRelayBootWorkerCall(JSON.stringify({kind, relay}));
      };
      const wrap = (owner, name, handler) => {
        const proxy = new Proxy(owner[name], handler);
        owner[name] = proxy;
        hooks.push(() => owner[name] === proxy);
      };
      s.hooksIntact = () => hooks.every(check => check());
      for (const name of ['fetch','setTimeout','setInterval']) {
        wrap(g, name, {apply(target, receiver, args) {
          const arg = args[0];
          const value = typeof arg === 'function' ? Function.prototype.toString.call(arg) : arg instanceof Request ? arg.url : arg;
          record(name, value, {delay: name === 'fetch' ? undefined : args[1]});
          return Reflect.apply(target, receiver, args);
        }});
      }
      wrap(g, 'WebSocket', {construct(target, args, newTarget) {
        record('webSocket', args[0]);
        return Reflect.construct(target, args, newTarget);
      }});
      if (!isPage) return true;
      let bridge, initializing = false, bridgeStart = null, firstBridgeRead = false;
      const mark = name => { const at = performance.now(); s.marks[name] = at; performance.mark('race9:' + name); };
      const preconnect = 'link[rel~="preconnect" i]';
      const seenPreconnects = new WeakMap();
      new MutationObserver(records=>{
        for(const record of records){
          const nodes=record.type==='attributes'?[record.target]:record.addedNodes;
          for(const node of nodes)if(node.nodeType===1){
            for(const link of [node,...node.querySelectorAll(preconnect)]){
              if(link.matches(preconnect)&&link.hasAttribute('href')&&seenPreconnects.get(link)!==link.href){
                seenPreconnects.set(link,link.href);
                s.preconnects.push({at:performance.now(),url:link.href});
              }
            }
          }
        }
      }).observe(document,{childList:true,subtree:true,attributes:true,attributeFilter:['rel','href']});
      const local = Object.getOwnPropertyDescriptor(g, 'localStorage');
      if (local?.get) {
        const readStorage = local.get;
        let storage;
        const get = function () {
          record('localStorage', '', {method: 'get storage'});
          storage = Reflect.apply(readStorage, this, []);
          return storage;
        };
        Object.defineProperty(g, 'localStorage', {...local, get});
        hooks.push(() => Object.getOwnPropertyDescriptor(g, 'localStorage')?.get === get);
        for (const name of ['getItem','setItem','removeItem','clear','key']) {
          wrap(Storage.prototype, name, {apply(target, receiver, args) {
            if (receiver === storage) record('localStorage', args[0], {method: name});
            return Reflect.apply(target, receiver, args);
          }});
        }
      }
      document.addEventListener('DOMContentLoaded', () => mark('DOMContentLoaded'), {capture: true, once: true});
      Object.defineProperty(window,'__gaiusNettyBridge',{configurable:true,get(){
        if(!firstBridgeRead){
          firstBridgeRead=true;
          const started=performance.now();
          if(bridge===undefined&&!initializing){initializing=true;bridgeStart=started;mark('BrowserWebSocketChannel.first-bridge-access')}
          s.timings.push({name:'BrowserWebSocketChannel.first-bridge-property-read',start:started,
            duration:performance.now()-started,bridgeAlreadyPublished:bridge!==undefined});
        }
        return bridge;
      },set(value){
        bridge=value;
        if(initializing){s.timings.push({name:'BrowserWebSocketChannel.bridge-initialization',start:bridgeStart,duration:performance.now()-bridgeStart,scope:'first missing bridge read through published bridge assignment'});initializing=false;mark('BrowserWebSocketChannel.bridge-published')}
      }});
      let trace;
      Object.defineProperty(window,'__gaiusNettyBridgeInitTrace',{configurable:true,get(){return trace},set(value){
        trace=value;
        if(Array.isArray(value)){const push=value.push;value.push=function(...items){for(const item of items)s.bridgePhases.push({...item,performanceAt:performance.now()});return Reflect.apply(push,this,items)}}
      }});
      return true;
    })();`;

  async function prepareChild(sessionId, child, waiting) {
    try {
      assert.ok(waiting, `CDP late attach: ${child.type}`);
      await Promise.all([
        send("Runtime.enable", {}, sessionId), send("Network.enable", {}, sessionId),
        send("Target.setAutoAttach", autoAttach, sessionId),
      ]);
      if (child.type === "iframe") {
        throw Error("unexpected out-of-process frame requires frame counter collection");
      }
      await send("Runtime.addBinding", {name: "__gaiusRelayBootWorkerCall"}, sessionId);
      await send("Debugger.enable", {}, sessionId);
      const {breakpointId} = await send("Debugger.setInstrumentationBreakpoint",
        {instrumentation: "beforeScriptExecution"}, sessionId);
      child.breakpointId = breakpointId;
    } catch (error) {
      child.error = String(error);
    } finally {
      await send("Runtime.runIfWaitingForDebugger", {}, sessionId).catch(error => { child.error ??= String(error); });
    }
  }

  async function observeChild(sessionId, child, callFrameId) {
    try {
      const {result, exceptionDetails} = await send("Debugger.evaluateOnCallFrame", {
        callFrameId, expression: observation, returnByValue: true,
      }, sessionId);
      assert.ok(!exceptionDetails && result.value === true, `worker observer: ${JSON.stringify(exceptionDetails)}`);
      child.observed = true;
    } catch (error) {
      child.error = String(error);
    } finally {
      await send("Debugger.removeBreakpoint", {breakpointId: child.breakpointId}, sessionId)
        .catch(error => { child.error ??= String(error); });
      await send("Debugger.resume", {}, sessionId).catch(error => { child.error ??= String(error); });
    }
  }

  ws.onmessage = ({data}) => {
    const message = JSON.parse(data);
    const {id, method, params, sessionId} = message;
    if (id) {
      const request = pending.get(id);
      if (!request) return;
      pending.delete(id);
      clearTimeout(request.timer);
      if (message.error) request.reject(Error(`${request.method}: ${JSON.stringify(message.error)}`));
      else request.resolve(message.result);
    } else if (method === "Target.attachedToTarget") {
      const {type} = params.targetInfo;
      const child = {type, observed: false, counts: {}, allCounts: {}};
      children.set(params.sessionId, child);
      void prepareChild(params.sessionId, child, params.waitingForDebugger);
    } else if (method === "Debugger.paused" && children.has(sessionId)) {
      void observeChild(sessionId, children.get(sessionId), params.callFrames[0].callFrameId);
    } else if (method === "Runtime.bindingCalled" && params.name === "__gaiusRelayBootWorkerCall") {
      const child = children.get(sessionId);
      if (!child) return;
      const {kind, relay} = JSON.parse(params.payload);
      child.allCounts[kind] = (child.allCounts[kind] ?? 0) + 1;
      if (relay) child.counts[kind] = (child.counts[kind] ?? 0) + 1;
    } else if (/^Network\.(?:requestWillBeSent|webSocketCreated)$|^Runtime\.exceptionThrown$/.test(method)) {
      events.push(message);
    }
  };
  await Promise.all([send("Page.enable"), send("Runtime.enable"), send("Network.enable")]);
  await send("Target.setAutoAttach", autoAttach);
  await send("Page.addScriptToEvaluateOnNewDocument", {source: observation});
  const url=`http://127.0.0.1:${server.address().port}/Gaius-26.3.html?${query}`;
  await send("Page.navigate", {url});
  async function titleState(previousTimeOrigin) {
    let state;
    for(let i=0;i<480;i++){
      await wait(500);
      const result=await send("Runtime.evaluate",{expression:`(()=>{
        const screen=window.__gaiusMinecraftState?.screen||null, boot=window.__gaiusInitialBootPending;
        const navigation=performance.getEntriesByType('navigation')[0];
        return {screen,boot,gpu:window.__gaiusGpuSelection,timeOrigin:performance.timeOrigin,
          titleObservedAt:performance.now(),navigation:navigation?.toJSON(),
          hooksIntact:window.__relayBootEvidence?.hooksIntact(),
          wasmModuleCacheHit:window.__gaiusBootTimings?.wasmModuleCacheHit,
          evidence:boot===false&&/TitleScreen/.test(String(screen))?window.__relayBootEvidence:null};
      })()`,returnByValue:true});
      state=result.result.value;
      if(/BrowserProfileScreen/.test(String(state?.screen||""))){
        const widget=await send("Runtime.evaluate",{expression:`(()=>{
          const s=window.__gaiusMinecraftState||{};
          const w=(s.screenWidgets||[]).find(x=>String(x.text||'').trim().toLowerCase()==='done'&&x.visible!==false&&x.active!==false);
          const r=document.querySelector('canvas')?.getBoundingClientRect(),z=s.screenSize;
          if(!w||!r||!z?.width)return null;
          return{x:r.left+(w.x+w.width/2)*r.width/z.width,y:r.top+(w.y+w.height/2)*r.height/z.height};
        })()`,returnByValue:true});
        const point=widget.result?.value;
        if(point?.x>0&&point?.y>0){
          await send("Input.dispatchMouseEvent",{type:"mouseMoved",...point});
          await send("Input.dispatchMouseEvent",{type:"mousePressed",...point,button:"left",clickCount:1});
          await send("Input.dispatchMouseEvent",{type:"mouseReleased",...point,button:"left",clickCount:1});
        }
      }
      if(state?.timeOrigin !== previousTimeOrigin && state?.boot===false && /TitleScreen/.test(String(state.screen)))return state;
    }
    throw Error(`TitleScreen not reached: ${state?.screen}`);
  }
  let state=await titleState();
  const reload=process.env.RELAY_CDP_RELOAD === "1";
  if(reload){
    events = [];
    children = new Map();
    await send("Page.reload", {ignoreCache:false});
    state=await titleState(state.timeOrigin);
    assert.equal(state.navigation?.type,"reload");
  }
  const firstTitleObservedAt = state.titleObservedAt;
  await wait(titleIdleMs);
  const titleTimeOrigin = state.timeOrigin;
  state = await titleState();
  assert.equal(state.timeOrigin, titleTimeOrigin, "page changed during title idle observation");
  const network = events.filter(e => e.method === "Network.requestWillBeSent").map(e => e.params.request.url);
  const websocket = events.filter(e => e.method === "Network.webSocketCreated").map(e => e.params.url);
  const relayNetwork = network.filter(isRelayRequest);
  const relayWebSockets = websocket.filter(isRelayRequest);
  const relayCounters = {...state.evidence?.counts};
  for (const child of children.values()) {
    for (const [kind, count] of Object.entries(child.counts)) relayCounters[kind] = (relayCounters[kind] ?? 0) + count;
  }
  const evidence={label,file,bytes,query,reload,navigation:state?.navigation,titleObservedAt:state?.titleObservedAt,
    titleIdleMs: state.titleObservedAt - firstTitleObservedAt,
    hooksIntact: state.hooksIntact,
    workers: [...children.values()],
    wasmModuleCacheHit:state?.wasmModuleCacheHit,
    headed:true,browser:await send("Browser.getVersion"),display,
    reachedTitle:state?.boot===false&&/TitleScreen/.test(String(state.screen||"")),
    screen:state?.screen,gpu:state?.gpu,gpuFallback:state?.gpu?.fallback,
    networkRequests:network.length,webSocketCreated:websocket.length,
    relayNetwork,relayWebSockets,webSocketUrls:websocket,
    relayCounters,marks:state?.evidence?.marks,
    allCounters:state?.evidence?.allCounts,timings:state?.evidence?.timings,preconnects:state?.evidence?.preconnects,
    bridgePhases:state?.evidence?.bridgePhases,instrumentationNotes:[
      "Unmodified HTML served over local HTTP; observers injected with CDP before document scripts.",
      "Relay counters cover the top document and workers attached before first script execution. Attribution uses URLs, callback source, storage keys and call stacks. Preconnect links are recorded separately.",
      "Bridge initialization timing spans first missing bridge read through assignment; constructor trace phases are captured when present. Baseline may have no trace phases.",
      "Separate title idle observation catches deferred startup work. Timings are diagnostic."
    ],calls:state?.evidence?.calls,errors:events.filter(e=>e.method==="Runtime.exceptionThrown").map(e=>e.params.exceptionDetails.text),
    chromeLog:chromeLog.slice(-5000)};
  await writeFile(out,JSON.stringify(evidence,null,2));
  console.log(JSON.stringify({...evidence,calls:undefined,chromeLog:undefined}));
  assert.ok(evidence.reachedTitle, `${label} did not reach TitleScreen`);
  assert.equal(evidence.gpuFallback, false, `${label} fell back from ${expectedGpu}`);
  assert.equal(evidence.gpu?.selected, expectedGpu);
  assert.deepEqual(evidence.errors, []);
  assert.equal(evidence.hooksIntact, true, "page boot observation hooks were replaced");
  assert.ok(evidence.titleIdleMs >= titleIdleMs, "title idle observation was too short");
  for (const worker of evidence.workers) {
    assert.ok(worker.observed && !worker.error, `incomplete worker observation: ${JSON.stringify(worker)}`);
  }
  assert.equal(relayNetwork.length, 0, "startup requested relay resources");
  assert.equal(relayWebSockets.length, 0, "startup opened a relay WebSocket");
  assert.deepEqual(evidence.preconnects, [], "startup inserted preconnect links");
  assert.deepEqual(evidence.relayCounters, {fetch:0,webSocket:0,setTimeout:0,setInterval:0,localStorage:0},
    "startup performed instrumented relay work");
} finally { ws?.close(); chrome?.kill("SIGTERM"); xvfb.kill("SIGTERM"); server.close(); }
