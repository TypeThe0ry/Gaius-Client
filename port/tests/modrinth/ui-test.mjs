// Headed-Chrome UI test for the opt-in Modrinth browser, with Modrinth mocked at the network layer.
// Run: node ui-test.mjs OUT_DIR   (needs DISPLAY; uses puppeteer-core and google-chrome). Original Gaius code (MIT).
import {createRequire} from 'node:module';
import {createServer} from 'node:http';
import {readFileSync, mkdirSync, mkdtempSync, existsSync, readdirSync, writeFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, extname, resolve, dirname} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {zip, hashes, shaderOk, shaderHeavy, gmodOk, fabricJar} from './zipkit.mjs';
const require = createRequire(import.meta.url);
const puppeteer = require(process.env.PUPPETEER_CORE || 'puppeteer-core');
const here = dirname(fileURLToPath(import.meta.url)), root = resolve(here, '../..');
const out = resolve(process.argv[2] || join(tmpdir(), 'modrinth-ui')); mkdirSync(out, {recursive: true});
const net = {offline: false};
const log = []; const results = [];
const check = (name, ok, detail = '') => { results.push({name, ok: !!ok, detail}); console.log((ok ? 'PASS ' : 'FAIL ') + name + (detail ? ' — ' + detail : '')); };

// ---- mock Modrinth ----------------------------------------------------------------------------------------
const files = {
  makeup: shaderHeavy(), mini: shaderOk(), hud: gmodOk(), jar: fabricJar(),
};
const tampered = Uint8Array.from(files.mini); tampered[50] ^= 0xff;
const mkFile = (key, filename, base = 'https://cdn.modrinth.com/data/P1/versions/V1/') => ({id: key, hashes: hashes(files[key]), url: base + filename, filename, primary: true, size: files[key].length});
const projects = {
  'mini-shader': {id: 'S1', slug: 'mini-shader', title: 'Mini Shader', project_type: 'shader', description: 'A tiny final+composite pack', downloads: 1234, license: {id: 'MIT', name: 'MIT License'}},
  'makeup': {id: 'S2', slug: 'makeup', title: 'MakeUp Mock', project_type: 'shader', description: 'Heavy pack with gbuffers and shadows', downloads: 99999, license: {id: 'LicenseRef-All-Rights-Reserved', name: 'All Rights Reserved'}},
  'evil-shader': {id: 'S3', slug: 'evil-shader', title: 'Evil URL Shader', project_type: 'shader', description: 'Points outside the CDN', downloads: 5, license: {id: 'MIT', name: 'MIT'}},
  'bad-hash': {id: 'S4', slug: 'bad-hash', title: 'Tampered Shader', project_type: 'shader', description: 'Bytes do not match the published hash', downloads: 7, license: {id: 'MIT', name: 'MIT'}},
  'hud-mod': {id: 'M1', slug: 'hud-mod', title: 'Demo HUD', project_type: 'mod', description: 'A .gmod', downloads: 42, license: {id: 'Apache-2.0', name: 'Apache License 2.0'}},
  'cool-fabric': {id: 'M2', slug: 'cool-fabric', title: 'Cool Fabric Mod', project_type: 'mod', description: 'A Fabric JAR', downloads: 4242, license: {id: 'LGPL-3.0-only', name: 'LGPL 3.0'}},
};
const versions = {
  S1: [{id: 'V1', version_number: '1.0', name: 'Mini 1.0', version_type: 'release', downloads: 900, date_published: '2026-11-01T00:00:00Z', loaders: ['iris'], game_versions: ['26.3', '26.2'], files: [mkFile('mini', 'mini.zip')], dependencies: []}],
  S2: [{id: 'V2', version_number: '9.6b', name: 'MakeUp 9.6b', version_type: 'release', downloads: 82117, date_published: '2026-11-28T00:00:00Z', loaders: ['iris', 'optifine'], game_versions: ['26.3', '1.21.11'], files: [mkFile('makeup', 'makeup.zip')], dependencies: [{project_id: 'S1', dependency_type: 'required'}]}],
  S3: [{id: 'V3', version_number: '1', name: 'evil', version_type: 'release', downloads: 1, date_published: '2026-11-01T00:00:00Z', loaders: ['iris'], game_versions: ['26.3'], files: [{...mkFile('mini', 'evil.zip'), url: 'https://evil.example/data/x/evil.zip'}], dependencies: []}],
  S4: [{id: 'V4', version_number: '1', name: 'tampered', version_type: 'release', downloads: 1, date_published: '2026-11-01T00:00:00Z', loaders: ['iris'], game_versions: ['26.3'], files: [mkFile('mini', 'tampered.zip')], dependencies: []}],
  M1: [{id: 'V5', version_number: '1.0.0', name: 'Demo HUD 1.0.0', version_type: 'release', downloads: 40, date_published: '2026-11-20T00:00:00Z', loaders: ['gaius'], game_versions: ['26.3'], files: [mkFile('hud', 'demo.gmod')], dependencies: []}],
  M2: [{id: 'V6', version_number: '2.0', name: 'Cool 2.0', version_type: 'release', downloads: 4000, date_published: '2026-11-21T00:00:00Z', loaders: ['fabric'], game_versions: ['26.3', '26.2'], files: [mkFile('jar', 'cool.jar')], dependencies: [{project_id: 'S1', dependency_type: 'required'}]}],
};
const hitOf = p => ({project_id: p.id, slug: p.slug, title: p.title, author: 'someone', description: p.description, downloads: p.downloads, license: p.license.id, project_type: p.project_type});
const cors = {'access-control-allow-origin': '*', 'access-control-allow-headers': '*', 'x-ratelimit-limit': '300', 'x-ratelimit-remaining': '299', 'x-ratelimit-reset': '0'};
const requests = [];
const json = (req, body) => req.respond({status: 200, headers: {...cors, 'content-type': 'application/json'}, body: JSON.stringify(body)});
function mock(req) {
  const u = new URL(req.url());
  if (!['api.modrinth.com', 'cdn.modrinth.com', 'evil.example'].includes(u.hostname)) return false;
  if (net.offline) return req.abort('internetdisconnected'), true;
  requests.push(req.url());
  if (req.method() === 'OPTIONS') return req.respond({status: 204, headers: cors}), true;
  if (u.hostname === 'evil.example') return req.respond({status: 200, headers: cors, body: 'EVIL'}), true;
  if (u.hostname === 'cdn.modrinth.com') {
    const name = u.pathname.split('/').pop();
    const map = {'mini.zip': files.mini, 'makeup.zip': files.makeup, 'demo.gmod': files.hud, 'cool.jar': files.jar, 'tampered.zip': tampered};
    return map[name] ? req.respond({status: 200, headers: {...cors, 'content-type': 'application/octet-stream', 'content-length': String(map[name].length)}, body: Buffer.from(map[name])}) : req.respond({status: 404, headers: cors}), true;
  }
  if (u.pathname === '/v2/search') {
    const facets = JSON.parse(u.searchParams.get('facets') || '[]').flat();
    const type = facets.find(f => f.startsWith('project_type:')).split(':')[1], q = (u.searchParams.get('query') || '').toLowerCase();
    const hits = Object.values(projects).filter(p => p.project_type === type && (!q || (p.title + p.description).toLowerCase().includes(q))).map(hitOf);
    return json(req, {hits, offset: 0, limit: 12, total_hits: hits.length}), true;
  }
  let m;
  if ((m = /^\/v2\/project\/([^/]+)\/version$/.exec(u.pathname))) { const p = Object.values(projects).find(p => p.id === m[1] || p.slug === m[1]); return json(req, versions[p.id] || []), true; }
  if ((m = /^\/v2\/project\/([^/]+)$/.exec(u.pathname))) { const p = Object.values(projects).find(p => p.id === m[1] || p.slug === m[1]); return p ? json(req, p) : req.respond({status: 404, headers: cors}), true; }
  if (u.pathname === '/v2/projects') { const ids = JSON.parse(u.searchParams.get('ids')); return json(req, Object.values(projects).filter(p => ids.includes(p.id))), true; }
  return req.respond({status: 404, headers: cors}), true;
}

// ---- static server (the harness is also tested from file://) ----------------------------------------------
const types = {'.html': 'text/html', '.js': 'text/javascript'};
const server = createServer((req, res) => {
  const p = resolve(root, '.' + decodeURIComponent(new URL(req.url, 'http://x').pathname));
  if (!p.startsWith(root) || !existsSync(p)) { res.writeHead(404); return res.end(); }
  res.writeHead(200, {'content-type': types[extname(p)] || 'application/octet-stream'}); res.end(readFileSync(p));
});
await new Promise(r => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}/tests/modrinth/harness.html`;

const profileDir = mkdtempSync(join(tmpdir(), 'modrinth-chrome-'));
const downloads = mkdtempSync(join(tmpdir(), 'modrinth-dl-'));
const browser = await puppeteer.launch({executablePath: process.env.CHROME || '/usr/local/bin/google-chrome', headless: false, userDataDir: profileDir,
  args: ['--no-sandbox', '--enable-unsafe-webgpu', '--enable-features=Vulkan', '--use-angle=vulkan', '--window-size=1100,900', '--allow-file-access-from-files'], defaultViewport: {width: 1100, height: 800}});
async function newPage(url, {offline = false} = {}) {
  const page = await browser.newPage();
  await page.setRequestInterception(true);
  page.on('request', req => { try { if (!mock(req)) req.continue(); } catch (e) { log.push('intercept error ' + e); } });
  page.on('console', m => log.push(`[console.${m.type()}] ${m.text()}`));
  page.on('pageerror', e => { log.push('[pageerror] ' + e.message); check('no page error: ' + e.message.slice(0, 80), false); });
  const cdp = await page.createCDPSession();
  await cdp.send('Browser.setDownloadBehavior', {behavior: 'allow', downloadPath: downloads}).catch(() => {});
  net.offline = offline;
  if (offline) await page.evaluateOnNewDocument(() => Object.defineProperty(navigator, 'onLine', {get: () => false}));
  await page.goto(url, {waitUntil: 'load'});
  return page;
}
const text = (page, sel) => page.$eval(sel, e => e.textContent).catch(() => null);
const shot = (page, name) => page.screenshot({path: join(out, name + '.png')});
const click = (page, sel) => page.$eval(sel, e => e.click());
const waitStatus = async (page, re, ms = 8000) => page.waitForFunction(r => new RegExp(r).test(document.querySelector('#gaius-modrinth [role=status]')?.textContent || ''), {timeout: ms}, re.source ?? re).catch(() => null);

try {
  // 1. default path is inert
  const before = requests.length;
  let page = await newPage(base);
  check('default: no Modrinth entry button', !(await page.$('#gaius-modrinth-open')));
  check('default: no Modrinth dialog/DOM', !(await page.$('#gaius-modrinth')));
  check('default: no global GaiusModrinth/GaiusPackLibrary', await page.evaluate(() => !window.GaiusModrinth && !window.GaiusPackLibrary));
  check('default: no pack-library IndexedDB created', await page.evaluate(async () => !(await indexedDB.databases()).some(d => d.name === 'gaius-pack-library')));
  check('default: no Modrinth network request', requests.length === before);
  await page.close();

  // 2. opt-in via URL
  page = await newPage(base + '?modrinth=1');
  check('opt-in: entry button appears', !!(await page.$('#gaius-modrinth-open')));
  check('opt-in: still no IndexedDB before first open', await page.evaluate(async () => !(await indexedDB.databases()).some(d => d.name === 'gaius-pack-library')));
  await click(page, '#gaius-modrinth-open');
  await page.waitForSelector('#gaius-modrinth [data-role=results] [data-project]');
  check('shaders: results listed from mock API', (await page.$$('#gaius-modrinth [data-role=results] [data-project]')).length === 4);
  const searchUrls = requests.filter(u => u.includes('/v2/search'));
  check('shaders: facets filter project_type=shader and versions=26.3', /project_type%3Ashader/.test(searchUrls.at(-1)) && /versions%3A26\.3/.test(searchUrls.at(-1)), searchUrls.at(-1));
  await shot(page, '01-shader-results');
  await page.select('#gaius-modrinth select[aria-label="Game version"]', '1.21.11');
  await page.waitForFunction(() => /for 1\.21\.11/.test(document.querySelector('#gaius-modrinth [role=status]').textContent));
  check('version filter switches profile', /versions%3A1\.21\.11/.test(requests.filter(u => u.includes('/v2/search')).at(-1)));
  await page.select('#gaius-modrinth select[aria-label="Game version"]', '26.3');
  await page.waitForSelector('#gaius-modrinth [data-project="S2"]');

  // 3. heavy shader: details, license, hashes, deps, compat with limits
  await click(page, '[data-project="S2"]');
  await page.waitForSelector('#gaius-modrinth [data-action=check]');
  const meta = await text(page, '[data-role=project-meta]');
  check('detail shows license and download count', /All Rights Reserved/.test(meta) && /99,999/.test(meta), meta);
  await page.waitForFunction(() => /Mini Shader \(required\)/.test(document.querySelector('[data-role=deps]')?.textContent || ''));
  check('detail resolves dependency names', true);
  check('detail shows SHA-512 and SHA-1', await page.evaluate(() => /SHA-512 [0-9a-f]{32}….*SHA-1 [0-9a-f]{40}/.test(document.querySelector('#gaius-modrinth').textContent)));
  await click(page, '[data-action=check]');
  await page.waitForSelector('[data-role=compat]');
  const compat = await text(page, '[data-role=compat]');
  check('compat: limited status, 1 of 4 passes, pass table, VRAM estimate, hardware line', /Limited/.test(compat) && /1 of 4 supported/.test(compat) && /gbuffers_terrain \(gbuffers\) — not supported/.test(compat) && /Estimated GPU memory: \d/.test(compat) && /Hardware: /.test(compat), [/Limited/, /1 of 4 supported/, /gbuffers_terrain \(gbuffers\) — not supported/, /Estimated GPU memory: \d/, /Hardware: /].map(r => r.test(compat) ? 1 : 0).join('') + ' ' + compat.slice(0, 600));
  check('compat: reports verified hash', /Verified SHA512 \+ SHA1 against Modrinth/.test(compat));
  check('nothing stored before install', await page.evaluate(async () => (await window.GaiusPackLibrary.list()).length === 0));
  await shot(page, '02-shader-compat');
  await click(page, '[data-action=install]');
  await page.waitForSelector('[data-role=library] [data-id]');
  check('install: appears in Library with Modrinth source and license', /Modrinth · LicenseRef-All-Rights-Reserved · SHA-512/.test(await text(page, '[data-role=library] [data-id]')));
  await shot(page, '03-library');

  // 4. refusal paths
  await click(page, '[data-tab=shader]'); await page.waitForSelector('[data-project="S4"]');
  await click(page, '[data-project="S4"]'); await page.waitForSelector('[data-action=check]');
  await click(page, '[data-action=check]');
  await waitStatus(page, /hash-mismatch/);
  const bad = await text(page, '#gaius-modrinth [role=status]');
  check('tampered download is rejected with hash-mismatch', /hash-mismatch/.test(bad), bad);
  check('tampered download stores nothing and shows no install button', !(await page.$('[data-action=install]')) && await page.evaluate(async () => (await window.GaiusPackLibrary.list()).length === 1));
  await shot(page, '04-hash-rejected');
  await click(page, '[data-action=back]'); await page.waitForSelector('[data-project="S3"]');
  const evilBefore = requests.filter(u => u.includes('evil.example')).length;
  await click(page, '[data-project="S3"]'); await page.waitForSelector('[data-action=check]');
  await click(page, '[data-action=check]');
  await waitStatus(page, /untrusted-url/);
  check('non-CDN download URL refused before any request', /untrusted-url/.test(await text(page, '#gaius-modrinth [role=status]')) && requests.filter(u => u.includes('evil.example')).length === evilBefore);

  // 5. mods: .gmod and Fabric JAR
  await click(page, '[data-tab=mod]'); await page.waitForSelector('[data-project="M1"]');
  check('mods: both classes listed', !!(await page.$('[data-project="M2"]')));
  check('mods: facets include fabric/gaius categories', /categories%3Afabric/.test(requests.filter(u => u.includes('/v2/search')).at(-1)));
  await click(page, '[data-project="M1"]'); await page.waitForSelector('[data-action=check]');
  await click(page, '[data-action=check]'); await page.waitForSelector('[data-role=compat]');
  const gm = await text(page, '[data-role=compat]');
  check('gmod compat lists capabilities', /Ready/.test(gm) && /hud\.draw \(required\)/.test(gm) && /weird\.cap — unsupported/.test(gm), gm.slice(0, 250));
  await shot(page, '05-gmod-compat');
  await click(page, '[data-action=install]'); await page.waitForSelector('[data-role=library] [data-id]');
  await click(page, '[data-tab=mod]'); await page.waitForSelector('[data-project="M2"]');
  await click(page, '[data-project="M2"]'); await page.waitForSelector('[data-action=check]');
  await click(page, '[data-action=check]'); await page.waitForSelector('[data-role=compat]');
  const fj = await text(page, '[data-role=compat]');
  check('jar compat: needs Patcher, not runnable in browser, lists Fabric API and Mixin', /Needs the local Patcher/.test(fj) && /Fabric API/.test(fj) && /Mixin/.test(fj) && /never executed in the browser/i.test(fj), fj.slice(0, 300));
  await shot(page, '06-jar-compat');
  await click(page, '[data-action=install]'); await page.waitForSelector('[data-role=library] [data-id]');
  check('library holds shader + gmod + jar', await page.evaluate(async () => (await window.GaiusPackLibrary.list()).map(m => m.kind).sort().join()) === 'fabric-jar,gmod,shader');

  // 6. shared-library handoffs
  const rows = async () => page.$$eval('[data-role=library] [data-id]', rs => rs.map(r => ({id: r.dataset.id, text: r.textContent})));
  const rowFor = async re => (await rows()).find(r => re.test(r.text));
  let r = await rowFor(/Shader pack/);
  await page.$eval(`[data-id="${r.id}"] [data-action=use]`, e => e.click());
  await page.waitForFunction(() => window.__shaderImports.length === 1);
  check('shader handoff reaches GaiusShaderPreview.importFile with the library bytes', await page.evaluate(() => window.__shaderImports[0].name === 'makeup.zip' && window.__shaderOpened === 1));
  await page.evaluate(() => document.getElementById('gaius-modrinth').showModal());
  r = await rowFor(/\.gmod /);
  await page.$eval(`[data-id="${r.id}"] [data-action=use]`, e => e.click());
  await page.waitForFunction(() => /Preview: demo 1\.0\.0/.test(document.body.textContent), {timeout: 8000});
  check('gmod handoff opens the gmod2b permission preview for the library pack', true);
  await shot(page, '07-gmod-permission-preview');
  await page.evaluate(() => { for (const d of document.querySelectorAll('dialog[open]')) d.close(); });
  await page.evaluate(() => document.getElementById('gaius-modrinth').showModal());
  r = await rowFor(/Fabric JAR/);
  await page.$eval(`[data-id="${r.id}"] [data-action=use]`, e => e.click());
  await new Promise(res => setTimeout(res, 1500));
  check('jar is exported as a download for the local Patcher (not executed)', readdirSync(downloads).includes('cool.jar'), readdirSync(downloads).join());
  await page.close();

  // 7. offline restore (fresh page, network off, no mock hits allowed)
  const netBefore = requests.length;
  page = await newPage(base + '?modrinth=1', {offline: true});
  await click(page, '#gaius-modrinth-open');
  await page.waitForSelector('#gaius-modrinth [role=status]');
  const off = await text(page, '#gaius-modrinth [role=status]');
  check('offline: browse says offline instead of failing', /Offline/.test(off), off);
  await click(page, '[data-tab=library]'); await page.waitForSelector('[data-role=library] [data-id]');
  check('offline: library restored after reload with all 3 packs', (await page.$$('[data-role=library] [data-id]')).length === 3);
  await shot(page, '08-offline-library');
  r = (await page.$$eval('[data-role=library] [data-id]', rs => rs.map(r => ({id: r.dataset.id, text: r.textContent})))).find(x => /Shader pack/.test(x.text));
  await page.$eval(`[data-id="${r.id}"] [data-action=use]`, e => e.click());
  await page.waitForFunction(() => window.__shaderImports.length === 1);
  check('offline: pack hands off from IndexedDB with no network', requests.length === netBefore);
  // corrupt a stored blob -> refused
  await page.evaluate(async () => {
    await new Promise((res, rej) => { const q = indexedDB.open('gaius-pack-library'); q.onsuccess = () => { const db = q.result, tx = db.transaction('blobs', 'readwrite'), st = tx.objectStore('blobs'); st.getAllKeys().onsuccess = ev => { st.get(ev.target.result[0]).onsuccess = g => { const b = new Uint8Array(g.target.result); b[b.length - 30] ^= 1; st.put(b.buffer, ev.target.result[0]); }; }; tx.oncomplete = res; tx.onerror = rej; }; });
  });
  await page.evaluate(() => document.getElementById('gaius-modrinth').showModal());
  const ids = await page.evaluate(async () => (await window.GaiusPackLibrary.list()).map(m => m.id));
  const verdicts = await page.evaluate(async ids => Promise.all(ids.map(id => window.GaiusPackLibrary.get(id).then(() => 'ok', e => e.code))), ids);
  check('offline: corrupted IndexedDB blob is refused by integrity check', verdicts.filter(v => v === 'corrupt').length === 1 && verdicts.filter(v => v === 'ok').length === 2, verdicts.join());
  await page.close();

  // 8. file:// single-file style
  const fileUrl = pathToFileURL(join(here, 'harness.html')).href + '?modrinth=1';
  page = await newPage(fileUrl);
  check('file://: origin is opaque but entry works', await page.evaluate(() => location.protocol === 'file:' && !!document.getElementById('gaius-modrinth-open')));
  await click(page, '#gaius-modrinth-open');
  await page.waitForSelector('#gaius-modrinth [data-project="S1"]');
  check('file://: CORS search through api.modrinth.com works', true);
  await click(page, '[data-project="S1"]'); await page.waitForSelector('[data-action=check]');
  await click(page, '[data-action=check]'); await page.waitForSelector('[data-role=compat]');
  check('file://: ready status for a final+composite pack', /Ready/.test(await text(page, '[data-role=compat]')));
  await click(page, '[data-action=install]'); await page.waitForSelector('[data-role=library] [data-id]');
  check('file://: IndexedDB library install works', await page.evaluate(async () => (await window.GaiusPackLibrary.list()).length >= 1));
  await shot(page, '09-file-origin');
  await page.close();
} catch (e) {
  check('uncaught test error', false, String(e && e.stack || e));
} finally {
  await browser.close(); server.close();
  rmSync(profileDir, {recursive: true, force: true}); rmSync(downloads, {recursive: true, force: true});
  writeFileSync(join(out, 'ui-test-results.json'), JSON.stringify({results, requests, log}, null, 1));
  const failed = results.filter(r => !r.ok);
  console.log(`\n${results.length - failed.length}/${results.length} checks passed`);
  process.exit(failed.length ? 1 : 0);
}
