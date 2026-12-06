#!/usr/bin/env node
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {spawn} from 'node:child_process';
import net from 'node:net';
import {setTimeout as delay} from 'node:timers/promises';

const source = readFileSync(new URL('../web/boot/gaius-boot.js', import.meta.url), 'utf8');
const start = source.indexOf('  // RD32 diagnostics are entirely opt-in.');
const end = source.indexOf('\n  // Opt-in bounded timeline', start);
assert.ok(start >= 0 && end > start);
const block = source.slice(start, end);
const portServer = net.createServer();
await new Promise(resolve => portServer.listen(0, '127.0.0.1', resolve));
const port = portServer.address().port;
await new Promise(resolve => portServer.close(resolve));
const debugServer = net.createServer();
await new Promise(resolve => debugServer.listen(0, '127.0.0.1', resolve));
const debugPort = debugServer.address().port;
await new Promise(resolve => debugServer.close(resolve));
const html = `<!doctype html><meta charset="utf-8"><title>RD32 trace smoke</title><script>
window.__gaiusRd32TraceSupported=true;window.__gaiusProfileId='test';
const global=window,loc=location,params=new URLSearchParams(location.search);
${block}
(async()=>{const a=await navigator.gpu?.requestAdapter();window.__gaiusGpuSelection={selected:a?'webgpu':'unavailable'};})();
</script>`;
const server = spawn('node', ['-e', `require('http').createServer((q,s)=>{s.setHeader('Content-Type','text/html');s.end(${JSON.stringify(html)})}).listen(${port},'127.0.0.1')`], {stdio: 'ignore'});
const xvfb = spawn('Xvfb', ['-displayfd', '1', '-screen', '0', '1024x768x24', '-nolisten', 'tcp'], {stdio: ['ignore', 'pipe', 'ignore']});
let display = '';
try {
  display = await new Promise((resolve, reject) => {
    let output = '';
    const timeout = setTimeout(() => reject(new Error('Xvfb display allocation timed out')), 5000);
    xvfb.stdout.on('data', data => { output += data.toString(); const match = output.match(/\d+/); if (match) { clearTimeout(timeout); resolve(':' + match[0]); } });
    xvfb.once('exit', code => reject(new Error(`Xvfb exited: ${code}`)));
  });
  const profile = join(tmpdir(), `rd32-trace-chrome-${process.pid}`);
  const chrome = spawn('google-chrome', ['--no-sandbox', '--no-first-run', '--no-default-browser-check',
    '--disable-background-networking', '--disable-extensions', '--enable-unsafe-webgpu',
    '--remote-allow-origins=*', `--remote-debugging-port=${debugPort}`, `--user-data-dir=${profile}`,
    '--window-size=1024,768', `http://127.0.0.1:${port}/?rd32trace=1`], {
    env: {...process.env, DISPLAY: display}, stdio: 'ignore'});
  try {
    let target;
    for (let i = 0; i < 100; i++) {
      try { target = await (await fetch(`http://127.0.0.1:${debugPort}/json`)).json(); if (target.some(x => x.type === 'page')) break; } catch {}
      await delay(100);
    }
    const page = target?.find(x => x.type === 'page');
    assert.ok(page?.webSocketDebuggerUrl, 'Chrome page target not available');
    const ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { ws.addEventListener('open', resolve, {once: true}); ws.addEventListener('error', reject, {once: true}); });
    let id = 0;
    const evaluate = expression => new Promise((resolve, reject) => {
      const callId = ++id;
      const onMessage = event => { const msg = JSON.parse(event.data); if (msg.id !== callId) return; ws.removeEventListener('message', onMessage); msg.error ? reject(new Error(msg.error.message)) : resolve(msg.result.result.value); };
      ws.addEventListener('message', onMessage);
      ws.send(JSON.stringify({id: callId, method: 'Runtime.evaluate', params: {expression, returnByValue: true, awaitPromise: true}}));
    });
    await delay(700);
    const result = await evaluate(`({gpu:window.__gaiusGpuSelection?.selected,trace:window.__gaiusRd32TraceGet?.()})`);
    assert.equal(result.gpu, 'webgpu', 'WebGPU adapter must be selected in headed Chrome');
    assert.equal(result.trace.schema, 'gaius.rd32-trace.v1');
    assert.equal(result.trace.version, 'test');
    assert.ok(Array.isArray(result.trace.samples));
    assert.doesNotThrow(() => JSON.stringify(result.trace));
    ws.close(); chrome.kill();
    console.log(`RD32 trace headed Chrome PASS (${display}, WebGPU selected, JSON readable)`);
  } finally {
    try { chrome.kill(); } catch {}
  }
} finally {
  try { server.kill(); } catch {}
  try { xvfb.kill(); } catch {}
}
