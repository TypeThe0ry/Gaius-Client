import test from 'node:test';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {zip, hashes, shaderOk, shaderHeavy, gmodOk, fabricJar} from './zipkit.mjs';
const require = createRequire(import.meta.url);
const M = require('../../web/runtime/modrinth/core.js');

const CDN = 'https://cdn.modrinth.com/data/abc/versions/v1/pack.zip';
function res(body, {status = 200, headers = {}, url} = {}) {
  const h = new Map(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), String(v)]));
  const bytes = body instanceof Uint8Array ? body : Buffer.from(JSON.stringify(body));
  return {ok: status < 200 || status > 299 ? false : true, status, url, headers: {get: k => h.get(k.toLowerCase()) ?? null},
    json: async () => body, arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length),
    body: {getReader() { let done = false; return {read: async () => done ? {done: true} : (done = true, {done: false, value: bytes}), cancel: async () => {}}; }}};
}
const noSleep = () => Promise.resolve();

test('search builds shader and mod facets, validates profile, caches', async () => {
  const urls = [];
  const c = M.createClient({fetch: async u => { urls.push(u); return res({hits: [], total_hits: 0}, {url: u}); }, sleep: noSleep});
  await c.search({query: 'makeup', kind: 'shader', gameVersion: '26.2'});
  await c.search({query: 'makeup', kind: 'shader', gameVersion: '26.2'});
  await c.search({query: 'hud', kind: 'mod', gameVersion: '1.21.11'});
  assert.equal(urls.length, 2, 'second identical search served from cache');
  const f1 = JSON.parse(new URL(urls[0]).searchParams.get('facets')), f2 = JSON.parse(new URL(urls[1]).searchParams.get('facets'));
  assert.deepEqual(f1, [['project_type:shader'], ['versions:26.2']]);
  assert.deepEqual(f2, [['project_type:mod'], ['versions:1.21.11'], ['categories:fabric', 'categories:gaius']]);
  assert.ok(urls.every(u => u.startsWith('https://api.modrinth.com/v2/search?')));
  await assert.rejects(c.search({gameVersion: '1.20.1'}), {code: 'bad-version'});
  await assert.rejects(c.project('../../etc'), {code: 'bad-id'});
  await assert.rejects(c.versions('a b'), {code: 'bad-id'});
});

test('429 is retried after Retry-After, then gives up', async () => {
  let n = 0; const waits = [];
  const c = M.createClient({fetch: async u => ++n < 2 ? res({}, {status: 429, headers: {'retry-after': '7'}, url: u}) : res({hits: []}, {url: u}), sleep: async ms => { waits.push(ms); }});
  await c.search({query: 'a'});
  assert.deepEqual(waits, [7000]);
  const d = M.createClient({fetch: async u => res({}, {status: 429, url: u}), sleep: noSleep});
  await assert.rejects(d.search({query: 'b'}), {code: 'rate-limited'});
});

test('low x-ratelimit-remaining makes the client wait for reset', async () => {
  const waits = []; let n = 0;
  const c = M.createClient({fetch: async u => res({hits: []}, {url: u, headers: {'x-ratelimit-remaining': n++ ? 100 : 1, 'x-ratelimit-reset': 12}}), sleep: async ms => { waits.push(ms); }});
  await c.search({query: 'a'}); await c.search({query: 'b'});
  assert.equal(waits.length, 1); assert.ok(waits[0] > 0 && waits[0] <= 12000);
});

test('download: only https cdn.modrinth.com/data/ is trusted', async () => {
  const bytes = shaderOk(); let called = 0;
  const c = M.createClient({fetch: async u => { called++; return res(bytes, {url: u}); }, sleep: noSleep});
  for (const bad of ['http://cdn.modrinth.com/data/a/b.zip', 'https://evil.example/data/a/b.zip', 'https://cdn.modrinth.com.evil.example/data/a.zip',
    'https://cdn.modrinth.com:8443/data/a.zip', 'https://user:pw@cdn.modrinth.com/data/a.zip', 'https://cdn.modrinth.com/other/a.zip', 'https://api.modrinth.com/data/a.zip', 'javascript:alert(1)', 'file:///etc/passwd'])
    await assert.rejects(c.download({url: bad, hashes: hashes(bytes), size: bytes.length}, {kind: 'shader'}), {code: 'untrusted-url'}, bad);
  assert.equal(called, 0, 'no request is made for an untrusted URL');
  const ok = await c.download({url: CDN, hashes: hashes(bytes), size: bytes.length}, {kind: 'shader'});
  assert.equal(ok.bytes.length, bytes.length); assert.ok(ok.hashes.sha512 && ok.hashes.sha1);
});

test('download: redirect to a foreign host is refused', async () => {
  const bytes = shaderOk();
  const c = M.createClient({fetch: async () => res(bytes, {url: 'https://evil.example/pack.zip'}), sleep: noSleep});
  await assert.rejects(c.download({url: CDN, hashes: hashes(bytes), size: bytes.length}, {kind: 'shader'}), {code: 'untrusted-redirect'});
});

test('download: hash mismatch (SHA-512, SHA-1), size mismatch, missing hash and oversize are rejected', async () => {
  const bytes = shaderOk(), good = hashes(bytes);
  const tampered = Uint8Array.from(bytes); tampered[40] ^= 1;
  const c = M.createClient({fetch: async u => res(tampered, {url: u}), sleep: noSleep});
  await assert.rejects(c.download({url: CDN, hashes: good, size: bytes.length}, {kind: 'shader'}), {code: 'hash-mismatch'});
  await assert.rejects(c.download({url: CDN, hashes: {sha1: good.sha1}, size: bytes.length}, {kind: 'shader'}), {code: 'hash-mismatch'});
  await assert.rejects(c.download({url: CDN, hashes: {sha512: good.sha512}, size: bytes.length}, {kind: 'shader'}), {code: 'hash-mismatch'});
  const c2 = M.createClient({fetch: async u => res(bytes, {url: u}), sleep: noSleep});
  await assert.rejects(c2.download({url: CDN, hashes: good, size: bytes.length + 1}, {kind: 'shader'}), {code: 'size-mismatch'});
  await assert.rejects(c2.download({url: CDN, hashes: {}, size: bytes.length}, {kind: 'shader'}), {code: 'no-hash'});
  await assert.rejects(c2.download({url: CDN, hashes: {sha512: 'zz'}, size: bytes.length}, {kind: 'shader'}), {code: 'bad-hash'});
  await assert.rejects(c2.download({url: CDN, hashes: good, size: 99 * 1024 * 1024}, {kind: 'shader'}), {code: 'too-large'});
  // body bigger than the cap although the metadata lied
  const big = new Uint8Array(M.KIND_LIMITS.gmod + 10);
  const c3 = M.createClient({fetch: async u => res(big, {url: u}), sleep: noSleep});
  await assert.rejects(c3.download({url: CDN.replace('.zip', '.gmod'), hashes: hashes(big), size: 10}, {kind: 'gmod'}), {code: 'too-large'});
});

test('shader analysis: previewable pack vs heavy pack with unsupported programs', async () => {
  const ok = await M.analyzeShader(shaderOk(), '26.3', {webgpu: true});
  assert.equal(ok.status, 'ready'); assert.equal(ok.totalPasses, 2); assert.equal(ok.supportedPasses, 2);
  assert.equal(ok.estimate.targets, 1); assert.equal(ok.estimate.targetBytes, 1920 * 1080 * 8);
  const heavy = await M.analyzeShader(shaderHeavy(), '26.3', {webgpu: true, width: 1280, height: 720});
  assert.equal(heavy.status, 'limited');
  assert.equal(heavy.totalPasses, 4); assert.equal(heavy.supportedPasses, 1);
  assert.equal(heavy.estimate.targets, 4); assert.equal(heavy.estimate.shadowResolution, 2048);
  assert.equal(heavy.estimate.totalBytes, 4 * 1280 * 720 * 8 + 2048 * 2048 * 4);
  assert.ok(heavy.problems.some(p => /gbuffers_terrain/.test(p)));
  const noGpu = await M.analyzeShader(shaderOk(), '26.3', {webgpu: false});
  assert.equal(noGpu.hardware.ok, false);
  await assert.rejects(M.analyzeShader(zip({'readme.txt': 'x'}), '26.3'), {code: 'not-shader'});
});

test('gmod analysis reads the manifest advisory and checks profile and capabilities', async () => {
  const a = await M.analyzeGmod(gmodOk(), '26.3');
  assert.equal(a.status, 'ready'); assert.equal(a.id, 'demo');
  assert.deepEqual(a.capabilities.map(c => c.recognized), [true, false]);
  const b = await M.analyzeGmod(gmodOk(), '1.21.11');
  assert.equal(b.status, 'incompatible'); assert.match(b.problems[0], /1\.21\.11/);
  const c = await M.analyzeGmod(gmodOk({capabilities: [{id: 'net.raw', required: true}]}), '26.3');
  assert.ok(c.problems.some(p => /net\.raw/.test(p)));
  await assert.rejects(M.analyzeGmod(zip({'x.txt': 'y'}), '26.3'), {code: 'not-gmod'});
});

test('fabric jar analysis lists requirements and never marks it runnable in-browser', async () => {
  const a = await M.analyzeFabricJar(fabricJar(), '26.3');
  assert.equal(a.status, 'needs-patcher'); assert.equal(a.mixins, 1); assert.equal(a.classes, 1);
  assert.ok(a.problems.some(p => /Fabric API/.test(p)) && a.problems.some(p => /Mixin/.test(p)));
  await assert.rejects(M.analyzeFabricJar(zip({'a.class': 'x'}), '26.3'), {code: 'not-jar'});
});

test('zip reader rejects traversal, duplicates and crc damage', async () => {
  assert.throws(() => M.openZip(zip({'../evil.txt': 'x'})), /Unsafe ZIP path/);
  assert.throws(() => M.openZip(zip({'/abs.txt': 'x'})), /Unsafe ZIP path/);
  assert.throws(() => M.openZip(new Uint8Array(40)), /ZIP/);
  const z = zip({'a.txt': 'hello world hello world'}, {deflate: false});
  z[35] ^= 0xff; // damage the stored data
  await assert.rejects(M.openZip(z).read('a.txt'), /CRC mismatch/);
});

test('library: add, dedupe, integrity check, remove, quota, offline restore', async () => {
  const backend = M.memoryBackend();
  const lib = M.createLibrary({backend, limit: 100000});
  let changes = 0; lib.onChange(() => changes++);
  const bytes = shaderOk();
  const rec = await lib.add({kind: 'shader', bytes, filename: 'p.zip', title: 'P', version: '1', source: {type: 'modrinth', projectId: 'x'}, analysis: await M.analyzeShader(bytes, '26.3')});
  assert.match(rec.id, /^sha256:[0-9a-f]{64}$/);
  assert.equal((await lib.add({kind: 'shader', bytes, filename: 'p2.zip'})).duplicate, true);
  assert.equal(changes, 1);
  // "offline": a fresh library instance over the same storage, no network object exists at all
  const lib2 = M.createLibrary({backend, limit: 100000});
  const [listed] = await lib2.list('shader');
  assert.equal(listed.source.projectId, 'x');
  const got = await lib2.get(rec.id);
  assert.deepEqual([...got.bytes], [...bytes]);
  // corrupt stored bytes -> refused
  const bad = Uint8Array.from(bytes); bad[bad.length - 30] ^= 1;
  await backend.put({...rec}, bad);
  await assert.rejects(lib2.get(rec.id), {code: 'corrupt'});
  await lib2.remove(rec.id);
  assert.equal((await lib2.list()).length, 0);
  await assert.rejects(lib2.get(rec.id), {code: 'missing'});
  await assert.rejects(lib2.add({kind: 'shader', bytes: new Uint8Array(30), filename: 'x.zip'}), {code: 'not-zip'});
  await assert.rejects(lib2.add({kind: 'gmod', bytes: new Uint8Array(30000).fill(0x50), filename: 'x.gmod'}), {code: 'too-large'});
  await assert.rejects(lib2.add({kind: 'shader', bytes, filename: '../x.zip'}), {code: 'bad-filename'});
  const tiny = M.createLibrary({backend: M.memoryBackend(), limit: 100});
  await assert.rejects(tiny.add({kind: 'shader', bytes, filename: 'p.zip'}), {code: 'quota'});
});

test('library.importFile shares one store for local shader/gmod/jar imports', async () => {
  const lib = M.createLibrary({backend: M.memoryBackend()});
  const mk = (bytes, name) => new File([bytes], name);
  const a = await lib.importFile(mk(shaderOk(), 'a.zip')), b = await lib.importFile(mk(gmodOk(), 'b.gmod')), c = await lib.importFile(mk(fabricJar(), 'c.jar'));
  assert.deepEqual([a.kind, b.kind, c.kind], ['shader', 'gmod', 'fabric-jar']);
  assert.equal((await lib.list()).length, 3);
  const f = await lib.getFile(b.id);
  assert.equal(f.name, 'b.gmod'); assert.equal(f.size, (await lib.get(b.id)).bytes.length);
  await assert.rejects(lib.importFile(mk(new Uint8Array(100), 'x.exe')), {code: 'bad-kind'});
});

test('file classification: only .gmod, shader .zip and fabric .jar are installable', () => {
  const v = loaders => ({loaders});
  assert.equal(M.classifyFile('shader', v(['iris']), {filename: 'A.zip'}), 'shader');
  assert.equal(M.classifyFile('mod', v(['fabric']), {filename: 'a.jar'}), 'fabric-jar');
  assert.equal(M.classifyFile('mod', v(['forge']), {filename: 'a.jar'}), null);
  assert.equal(M.classifyFile('mod', v(['fabric']), {filename: 'a.mrpack'}), null);
  assert.equal(M.classifyFile('mod', v(['gaius']), {filename: 'hud.gmod'}), 'gmod');
  assert.equal(M.classifyFile('shader', v([]), {filename: 'a.exe'}), null);
});
