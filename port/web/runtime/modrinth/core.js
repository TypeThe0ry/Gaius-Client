/* Gaius Modrinth core: trusted-origin client, hash-verified download, pack analysis and the shared local pack library.
 * Original Gaius code (MIT). Opt-in: nothing here runs unless boot.js is staged and enabled.
 * Works in browsers and Node 22 (CommonJS export at the bottom); everything environment-specific is injected. */
(function (root) {
  'use strict';

  // ---------------------------------------------------------------- constants
  const API_HOST = 'api.modrinth.com', CDN_HOST = 'cdn.modrinth.com';
  const PROFILES = Object.freeze(['26.3', '26.2', '1.21.11']);
  const KIND_LIMITS = Object.freeze({shader: 32 * 1024 * 1024, gmod: 24 * 1024, 'fabric-jar': 64 * 1024 * 1024});
  const LIBRARY_LIMIT = 512 * 1024 * 1024;
  const ID = /^[A-Za-z0-9_-]{1,64}$/;
  const HEX = n => new RegExp('^[0-9a-f]{' + n + '}$');
  // Keep in step with the capability set of port/web/runtime/gmod/gmod.js.
  const GMOD_CAPS = Object.freeze(['hud.draw', 'input.bind', 'world.readSnapshot', 'storage.local']);
  // What the opt-in shader preview (port/tools/shader-preview/preview.js) can run today.
  const SHADER_ENGINE = Object.freeze({programs: ['composite', 'final'], colorTargets: 1, shadow: false});

  class ModrinthError extends Error {
    constructor(code, message) { super(message); this.name = 'ModrinthError'; this.code = code; }
  }
  const fail = (code, message) => { throw new ModrinthError(code, message); };

  // ---------------------------------------------------------------- hashing
  function subtle() {
    const s = root.crypto && root.crypto.subtle;
    if (!s) fail('no-crypto', 'crypto.subtle is unavailable (a secure context is required)');
    return s;
  }
  const hex = buf => Array.from(new Uint8Array(buf), b => b.toString(16).padStart(2, '0')).join('');
  async function digest(name, bytes) { return hex(await subtle().digest(name, bytes)); }
  const sha256 = bytes => digest('SHA-256', bytes);
  async function verifyHashes(bytes, hashes, size) {
    if (typeof size === 'number' && bytes.length !== size) fail('size-mismatch', `Size ${bytes.length} differs from declared ${size}`);
    const want512 = hashes && typeof hashes.sha512 === 'string' ? hashes.sha512.toLowerCase() : null;
    const want1 = hashes && typeof hashes.sha1 === 'string' ? hashes.sha1.toLowerCase() : null;
    if (!want512 && !want1) fail('no-hash', 'Modrinth supplied no SHA-512 or SHA-1 for this file');
    if (want512 && !HEX(128).test(want512) || want1 && !HEX(40).test(want1)) fail('bad-hash', 'Malformed hash from Modrinth');
    const out = {};
    if (want512) {
      out.sha512 = await digest('SHA-512', bytes);
      if (out.sha512 !== want512) fail('hash-mismatch', 'SHA-512 mismatch: download rejected');
    }
    if (want1) {
      out.sha1 = await digest('SHA-1', bytes);
      if (out.sha1 !== want1) fail('hash-mismatch', 'SHA-1 mismatch: download rejected');
    }
    return out;
  }

  // ---------------------------------------------------------------- bounded ZIP reader (listing + single-entry reads)
  const crcTable = new Uint32Array(256).map((_, n) => { for (let k = 0; k < 8; ++k) n = (n >>> 1) ^ ((n & 1) ? 0xedb88320 : 0); return n >>> 0; });
  function crc32(b) { let c = -1; for (let i = 0; i < b.length; ++i) c = crcTable[(c ^ b[i]) & 255] ^ (c >>> 8); return (c ^ -1) >>> 0; }
  const utf8 = new TextDecoder('utf-8', {fatal: true});
  async function inflateRaw(raw, size) {
    const reader = new Blob([raw]).stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader();
    const out = new Uint8Array(size);
    let n = 0;
    try {
      for (;;) {
        const {done, value} = await reader.read();
        if (done) break;
        if (value.length > size - n) fail('zip', 'ZIP entry inflates past its declared size');
        out.set(value, n); n += value.length;
      }
    } finally { await reader.cancel().catch(() => {}); }
    if (n !== size) fail('zip', 'ZIP entry size mismatch');
    return out;
  }
  function openZip(bytes, {maxEntries = 20000, maxTotal = 1024 * 1024 * 1024} = {}) {
    if (!(bytes instanceof Uint8Array) || bytes.length < 22) fail('zip', 'Not a ZIP file');
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const u16 = p => view.getUint16(p, true), u32 = p => view.getUint32(p, true);
    let end = bytes.length - 22;
    while (end >= 0 && bytes.length - end <= 65557 && (u32(end) !== 0x06054b50 || end + 22 + u16(end + 20) !== bytes.length)) end--;
    if (end < 0 || bytes.length - end > 65557) fail('zip', 'ZIP end record not found');
    const count = u16(end + 10), central = u32(end + 16);
    if (!count || count > maxEntries || u16(end + 4) || u16(end + 6) || u16(end + 8) !== count || central + u32(end + 12) !== end) fail('zip', 'Unsupported ZIP directory');
    const entries = new Map();
    let p = central, total = 0;
    for (let i = 0; i < count; ++i) {
      if (p + 46 > end || u32(p) !== 0x02014b50) fail('zip', 'Bad ZIP directory entry');
      const flags = u16(p + 8), method = u16(p + 10), crc = u32(p + 16), packed = u32(p + 20), size = u32(p + 24), n = u16(p + 28), local = u32(p + 42);
      if (p + 46 + n > end) fail('zip', 'Bad ZIP entry name');
      let name;
      try { name = utf8.decode(bytes.subarray(p + 46, p + 46 + n)); } catch { fail('zip', 'ZIP entry name is not UTF-8'); }
      p += 46 + n + u16(p + 30) + u16(p + 32);
      const dir = name.endsWith('/');
      const parts = name.replace(/\/$/, '').split('/');
      if (/[\\\u0000-\u001f]/.test(name) || name.startsWith('/') || /^[A-Za-z]:/.test(name) || parts.some(s => s === '' || s === '.' || s === '..')) fail('zip', 'Unsafe ZIP path: ' + name.slice(0, 80));
      const key = name.normalize('NFC').toLowerCase();
      if (entries.has(key)) fail('zip', 'Duplicate ZIP path');
      total += size;
      if (total > maxTotal || (flags & 1) || (method !== 0 && method !== 8) || local + 30 > central) fail('zip', 'ZIP entry unsupported or too large');
      entries.set(key, {name, dir, method, crc, packed, size, local});
    }
    async function read(name, max = 1024 * 1024) {
      const e = entries.get(name.normalize('NFC').toLowerCase());
      if (!e || e.dir) fail('zip', 'No such entry: ' + name);
      if (e.size > max) fail('zip', 'Entry too large to inspect: ' + name);
      if (u32(e.local) !== 0x04034b50) fail('zip', 'Bad local header');
      const start = e.local + 30 + u16(e.local + 26) + u16(e.local + 28), stop = start + e.packed;
      if (stop > central) fail('zip', 'ZIP member out of bounds');
      const raw = bytes.subarray(start, stop);
      const data = e.method === 8 ? await inflateRaw(raw, e.size) : raw;
      if (data.length !== e.size || crc32(data) !== e.crc) fail('zip', 'ZIP CRC mismatch: ' + name);
      return data;
    }
    return {entries, names: [...entries.values()].map(e => e.name), read, totalSize: total};
  }

  // ---------------------------------------------------------------- pack analysis / compatibility
  const MB = 1024 * 1024;
  async function analyzeShader(bytes, profile, hardware = {}) {
    const zip = openZip(bytes);
    const rootDirs = new Set();
    const programs = [];
    for (const name of zip.names) {
      const m = /^([^/]+\/)?shaders\/(.+)$/.exec(name);
      if (!m || name.endsWith('/')) continue;
      rootDirs.add(m[1] || '');
      const rel = m[2];
      const pm = /^(?:(world-?\d+)\/)?([a-z_]+\d*)\.(vsh|fsh|gsh|csh)$/i.exec(rel);
      if (pm) programs.push({path: rel, dim: pm[1] || '', base: pm[2], stage: pm[3].toLowerCase()});
    }
    if (rootDirs.size !== 1) fail('not-shader', 'A shader pack needs exactly one shaders/ folder');
    const prefix = [...rootDirs][0] + 'shaders/';
    const byBase = new Map();
    for (const p of programs) {
      const key = (p.dim ? p.dim + '/' : '') + p.base;
      if (!byBase.has(key)) byBase.set(key, {name: key, base: p.base, stages: new Set()});
      byBase.get(key).stages.add(p.stage);
    }
    const kindOf = base => /^final$/.test(base) ? 'final' : /^composite\d*$/.test(base) ? 'composite' : /^(prepare|deferred|begin|setup)\d*$/.test(base) ? base.replace(/\d+$/, '') :
      /^gbuffers_/.test(base) ? 'gbuffers' : /^shadow/.test(base) ? 'shadow' : /^(dh_|distant)/.test(base) ? 'dh' : 'other';
    const passes = [...byBase.values()].map(e => {
      const stages = [...e.stages].sort();
      const kind = kindOf(e.base), dimOk = !e.name.includes('/') || /^world0\//.test(e.name);
      const supported = (kind === 'composite' || kind === 'final') && e.base === kind && dimOk && stages.length === 2 && stages[0] === 'fsh' && stages[1] === 'vsh';
      return {name: e.name, kind, stages, supported};
    }).sort((a, b) => a.name.localeCompare(b.name));
    // Resource hints from the shader sources (bounded).
    let maxTarget = 0, shadowRes = 0, scanned = 0, budget = 2 * MB;
    for (const name of zip.names) {
      if (!name.startsWith(prefix) || !/\.(fsh|vsh|glsl|properties)$/i.test(name) || scanned >= 60) continue;
      const e = zip.entries.get(name.normalize('NFC').toLowerCase());
      if (e.size > 512 * 1024 || e.size > budget) continue;
      budget -= e.size; scanned++;
      let text;
      try { text = utf8.decode(await zip.read(name, 512 * 1024)); } catch { continue; }
      for (const m of text.matchAll(/\bcolortex(\d{1,2})\b/g)) maxTarget = Math.max(maxTarget, +m[1]);
      for (const m of text.matchAll(/\bshadowMapResolution\s*=\s*(\d{3,5})\b/g)) shadowRes = Math.max(shadowRes, +m[1]);
      for (const m of text.matchAll(/^\s*#define\s+shadowMapResolution\s+(\d{3,5})/gm)) shadowRes = Math.max(shadowRes, +m[1]);
      for (const m of text.matchAll(/^\s*shadowMapResolution\s*=\s*(\d{3,5})/gm)) shadowRes = Math.max(shadowRes, +m[1]);
    }
    const w = hardware.width || 1920, h = hardware.height || 1080;
    const targets = Math.max(1, Math.min(maxTarget + 1, 16));
    const estimate = {assumptions: 'RGBA16F render targets at the current viewport; shadow map as 32-bit depth; excludes the game itself',
      width: w, height: h, targets, targetBytes: targets * w * h * 8, shadowResolution: shadowRes, shadowBytes: shadowRes * shadowRes * 4};
    estimate.totalBytes = estimate.targetBytes + estimate.shadowBytes;
    const unsupported = passes.filter(p => !p.supported);
    const problems = [];
    if (!PROFILES.includes(profile)) problems.push('Unknown game profile ' + profile);
    if (!passes.some(p => p.kind === 'final' || p.kind === 'composite')) problems.push('No composite/final program');
    if (unsupported.length) problems.push(`${unsupported.length} program(s) not supported by the current Gaius preview: ${unsupported.slice(0, 6).map(p => p.name).join(', ')}${unsupported.length > 6 ? ', …' : ''}`);
    if (maxTarget > 0) problems.push(`Uses colortex${maxTarget}: the preview exposes colortex0 only`);
    if (shadowRes > 0) problems.push(`Shadow map ${shadowRes}²: terrain/shadow passes are not available in the preview`);
    const hw = [];
    if (hardware.webgpu === false) hw.push('WebGPU is unavailable on this device');
    if (hardware.maxTextureDimension2D && (w > hardware.maxTextureDimension2D || h > hardware.maxTextureDimension2D || shadowRes > hardware.maxTextureDimension2D)) hw.push('Texture size exceeds the device limit');
    const budgetBytes = hardware.vramBudgetBytes || 512 * MB;
    if (estimate.totalBytes > budgetBytes) hw.push(`Estimated ${Math.ceil(estimate.totalBytes / MB)} MB exceeds the ${Math.ceil(budgetBytes / MB)} MB budget`);
    return {kind: 'shader', profile, files: zip.names.length, passes, supportedPasses: passes.length - unsupported.length, totalPasses: passes.length,
      estimate, hardware: {ok: hw.length === 0, notes: hw}, engine: SHADER_ENGINE, problems,
      status: problems.length === 0 && hw.length === 0 ? 'ready' : !passes.length ? 'invalid' : 'limited'};
  }

  async function analyzeGmod(bytes, profile) {
    const zip = openZip(bytes, {maxEntries: 12});
    let m;
    try { m = JSON.parse(utf8.decode(await zip.read('gaius.mod.json', 8 * 1024))); } catch (e) { fail('not-gmod', 'gaius.mod.json is missing or invalid: ' + e.message); }
    if (!m || typeof m !== 'object' || typeof m.id !== 'string' || typeof m.version !== 'string' || !Array.isArray(m.gameProfiles) || !Array.isArray(m.capabilities)) fail('not-gmod', 'Unexpected .gmod manifest shape');
    const caps = m.capabilities.filter(c => c && typeof c.id === 'string').map(c => ({id: c.id.slice(0, 48), required: c.required === true, recognized: GMOD_CAPS.includes(c.id)}));
    const problems = [];
    if (!m.gameProfiles.includes(profile)) problems.push(`Not declared for ${profile} (declares ${m.gameProfiles.join(', ') || 'none'})`);
    if (m.side !== 'client') problems.push('Only side=client mods are supported');
    for (const c of caps) if (c.required && !c.recognized) problems.push('Required capability not supported: ' + c.id);
    const depends = (Array.isArray(m.depends) ? m.depends : []).filter(d => d && typeof d.id === 'string').map(d => `${d.id}@${d.version}`);
    return {kind: 'gmod', profile, id: String(m.id).slice(0, 32), version: String(m.version).slice(0, 24), capabilities: caps, depends, problems,
      note: 'Advisory read; the .gmod loader validates the full manifest and asks for permissions at install',
      status: problems.length ? 'incompatible' : 'ready'};
  }

  async function analyzeFabricJar(bytes, profile) {
    const zip = openZip(bytes, {maxEntries: 20000});
    let m;
    try { m = JSON.parse(utf8.decode(await zip.read('fabric.mod.json', 256 * 1024))); } catch (e) { fail('not-jar', 'fabric.mod.json is missing or invalid: ' + e.message); }
    if (!m || typeof m !== 'object') fail('not-jar', 'fabric.mod.json is not an object');
    const depends = m.depends && typeof m.depends === 'object' ? m.depends : {};
    const entry = m.entrypoints && typeof m.entrypoints === 'object' ? m.entrypoints : {};
    const entryNames = Object.keys(entry);
    const mixins = Array.isArray(m.mixins) ? m.mixins.length : 0;
    const classes = zip.names.filter(n => n.endsWith('.class')).length;
    const problems = [];
    const env = m.environment || '*';
    if (env === 'server') problems.push('Server-only mod');
    if (depends['fabric-api'] || depends.fabric) problems.push('Requires Fabric API, which Gaius does not provide');
    for (const k of entryNames) if (!['client', 'main', 'preLaunch'].includes(k)) problems.push('Entrypoint kind not handled: ' + k);
    if (entry.main && env !== 'client') problems.push('Has a common/main entrypoint that is only run if the Patcher accepts it');
    if (mixins) problems.push(`${mixins} Mixin config(s): need the Patcher injection whitelist (HEAD/RETURN observers only)`);
    if (Array.isArray(m.jars) && m.jars.length) problems.push('Nested JARs');
    if (m.accessWidener) problems.push('Access widener');
    return {kind: 'fabric-jar', profile, id: String(m.id || '').slice(0, 64), version: String(m.version || '').slice(0, 48), environment: env,
      depends: Object.entries(depends).map(([k, v]) => `${k} ${Array.isArray(v) ? v.join(' || ') : v}`).slice(0, 24), entrypoints: entryNames, mixins, classes, problems,
      note: 'Never executed in the browser. Saved to the library for the local GaiusPatcher, which decides support per profile.',
      status: 'needs-patcher'};
  }

  // ---------------------------------------------------------------- Modrinth file classification
  function classifyFile(projectType, version, file) {
    const name = String(file && file.filename || '').toLowerCase();
    const loaders = Array.isArray(version.loaders) ? version.loaders : [];
    if (name.endsWith('.gmod')) return 'gmod';
    if (projectType === 'shader' && name.endsWith('.zip')) return 'shader';
    if (projectType === 'mod' && name.endsWith('.jar') && loaders.includes('fabric')) return 'fabric-jar';
    return null;
  }
  function versionFiles(projectType, version) {
    return (version.files || []).map(f => ({file: f, kind: classifyFile(projectType, version, f)}));
  }

  // ---------------------------------------------------------------- trusted client
  function checkId(id) { if (typeof id !== 'string' || !ID.test(id)) fail('bad-id', 'Invalid Modrinth identifier'); return id; }
  function trustedUrl(text, host, pathPrefix) {
    let u;
    try { u = new URL(text); } catch { fail('untrusted-url', 'Malformed URL'); }
    if (u.protocol !== 'https:' || u.hostname !== host || u.port || u.username || u.password || !u.pathname.startsWith(pathPrefix)) fail('untrusted-url', 'Refusing URL outside ' + host + pathPrefix);
    return u;
  }
  function createClient(opts = {}) {
    const doFetch = opts.fetch || (root.fetch && root.fetch.bind(root));
    const sleep = opts.sleep || (ms => new Promise(r => setTimeout(r, ms)));
    const now = opts.now || Date.now;
    const maxConcurrent = opts.maxConcurrent || 4, cacheTtl = opts.cacheTtlMs ?? 5 * 60 * 1000;
    let active = 0, waiting = [], remaining = Infinity, resetAt = 0;
    const cache = new Map();
    async function slot() {
      if (active >= maxConcurrent) await new Promise(r => waiting.push(r));
      active++;
    }
    function release() { active--; const n = waiting.shift(); if (n) n(); }
    function note(res) {
      const rem = Number(res.headers.get('x-ratelimit-remaining')), reset = Number(res.headers.get('x-ratelimit-reset'));
      if (Number.isFinite(rem)) remaining = rem;
      if (Number.isFinite(reset)) resetAt = now() + reset * 1000;
    }
    async function guarded(url, init, host) {
      await slot();
      try {
        for (let attempt = 0; ; ++attempt) {
          if (remaining <= 2 && resetAt > now()) await sleep(Math.min(resetAt - now(), 60000));
          let res;
          try { res = await doFetch(url, {...init, credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'follow', cache: 'no-store'}); }
          catch (e) { fail('network', 'Could not reach Modrinth: ' + (e && e.message || e)); }
          const finalUrl = res.url || url;
          if (finalUrl) { let h; try { h = new URL(finalUrl).hostname; } catch { h = ''; } if (h !== host) fail('untrusted-redirect', 'Response came from ' + h); }
          if (host === API_HOST) note(res);
          if (res.status === 429) {
            if (attempt >= 2) fail('rate-limited', 'Modrinth rate limit reached; try again in a minute');
            const wait = Math.min(Math.max(Number(res.headers.get('retry-after')) || Number(res.headers.get('x-ratelimit-reset')) || 5, 1), 60) * 1000;
            await sleep(wait);
            continue;
          }
          if (!res.ok) fail('http-' + res.status, `Modrinth answered HTTP ${res.status}`);
          return res;
        }
      } finally { release(); }
    }
    async function api(path, params) {
      const u = new URL('https://' + API_HOST + '/v2' + path);
      for (const [k, v] of Object.entries(params || {})) if (v !== undefined && v !== '') u.searchParams.set(k, v);
      const key = u.href, hit = cache.get(key);
      if (hit && now() - hit.at < cacheTtl) return hit.value;
      const res = await guarded(u.href, {headers: {accept: 'application/json'}}, API_HOST);
      const value = await res.json();
      cache.set(key, {at: now(), value});
      if (cache.size > 200) cache.delete(cache.keys().next().value);
      return value;
    }
    const projectType = kind => kind === 'shader' ? 'shader' : 'mod';
    return Object.freeze({
      async search({query = '', kind = 'shader', gameVersion = '26.3', offset = 0, limit = 20, index = 'relevance'}) {
        if (!PROFILES.includes(gameVersion)) fail('bad-version', 'Unsupported game version');
        if (!['relevance', 'downloads', 'follows', 'newest', 'updated'].includes(index)) fail('bad-index', 'Bad sort');
        const facets = [[`project_type:${projectType(kind)}`], [`versions:${gameVersion}`]];
        if (kind === 'mod') facets.push(['categories:fabric', 'categories:gaius']);
        const r = await api('/search', {query: String(query).slice(0, 100), facets: JSON.stringify(facets), limit: Math.min(Math.max(limit | 0, 1), 50), offset: Math.max(offset | 0, 0), index});
        if (!r || !Array.isArray(r.hits)) fail('bad-response', 'Unexpected search response');
        return r;
      },
      async project(id) { return api('/project/' + checkId(id)); },
      async versions(id, {kind = 'shader', gameVersion = '26.3'} = {}) {
        const params = {game_versions: JSON.stringify([gameVersion])};
        if (kind === 'mod') params.loaders = JSON.stringify(['fabric']);
        const r = await api('/project/' + checkId(id) + '/version', params);
        if (!Array.isArray(r)) fail('bad-response', 'Unexpected version list');
        return r;
      },
      async projects(ids) {
        ids = ids.map(checkId);
        return ids.length ? api('/projects', {ids: JSON.stringify(ids)}) : [];
      },
      /** Download through the CDN allowlist and verify size + SHA-512/SHA-1 before returning bytes. */
      async download(file, {kind, onProgress, signal} = {}) {
        if (!file || typeof file !== 'object') fail('bad-file', 'No file');
        const url = trustedUrl(file.url, CDN_HOST, '/data/');
        const limit = KIND_LIMITS[kind] || fail('bad-kind', 'Unsupported package kind');
        if (typeof file.size === 'number' && file.size > limit) fail('too-large', `File is ${file.size} bytes; the ${kind} limit is ${limit}`);
        const res = await guarded(url.href, {signal}, CDN_HOST);
        const declared = Number(res.headers.get('content-length'));
        if (declared > limit) fail('too-large', 'Download exceeds the size limit');
        const chunks = []; let got = 0;
        if (res.body && res.body.getReader) {
          const reader = res.body.getReader();
          for (;;) {
            const {done, value} = await reader.read();
            if (done) break;
            got += value.length;
            if (got > limit) { await reader.cancel().catch(() => {}); fail('too-large', 'Download exceeds the size limit'); }
            chunks.push(value);
            if (onProgress) onProgress(got, file.size || declared || 0);
          }
        } else { const b = new Uint8Array(await res.arrayBuffer()); got = b.length; if (got > limit) fail('too-large', 'Download exceeds the size limit'); chunks.push(b); }
        const bytes = new Uint8Array(got);
        let o = 0; for (const c of chunks) { bytes.set(c, o); o += c.length; }
        const hashes = await verifyHashes(bytes, file.hashes, file.size);
        return {bytes, hashes};
      },
      get rateLimit() { return {remaining, resetAt}; },
    });
  }

  // ---------------------------------------------------------------- shared local pack library
  function memoryBackend() {
    const meta = new Map(), blobs = new Map();
    return {
      async list() { return [...meta.values()].map(m => ({...m})); },
      async getMeta(id) { const m = meta.get(id); return m ? {...m} : null; },
      async getBlob(id) { const b = blobs.get(id); return b ? b.slice() : null; },
      async put(m, bytes) { meta.set(m.id, {...m}); blobs.set(m.id, bytes.slice()); },
      async delete(id) { meta.delete(id); blobs.delete(id); },
      async usage() { let n = 0; for (const b of blobs.values()) n += b.length; return n; },
    };
  }
  function idbBackend(idb = root.indexedDB, name = 'gaius-pack-library') {
    const open = () => new Promise((resolve, reject) => {
      const r = idb.open(name, 1);
      r.onupgradeneeded = () => { r.result.createObjectStore('meta', {keyPath: 'id'}); r.result.createObjectStore('blobs'); };
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
      r.onblocked = () => reject(new Error('IndexedDB blocked'));
    });
    let dbp;
    const db = () => dbp || (dbp = open());
    const done = tx => new Promise((resolve, reject) => { tx.oncomplete = resolve; tx.onerror = () => reject(tx.error); tx.onabort = () => reject(tx.error || new Error('aborted')); });
    const req = r => new Promise((resolve, reject) => { r.onsuccess = () => resolve(r.result); r.onerror = () => reject(r.error); });
    return {
      async list() { return req((await db()).transaction('meta').objectStore('meta').getAll()); },
      async getMeta(id) { return (await req((await db()).transaction('meta').objectStore('meta').get(id))) || null; },
      async getBlob(id) { const b = await req((await db()).transaction('blobs').objectStore('blobs').get(id)); return b ? new Uint8Array(b) : null; },
      async put(m, bytes) {
        const tx = (await db()).transaction(['meta', 'blobs'], 'readwrite');
        tx.objectStore('meta').put(m); tx.objectStore('blobs').put(bytes.slice().buffer, m.id);
        await done(tx);
      },
      async delete(id) { const tx = (await db()).transaction(['meta', 'blobs'], 'readwrite'); tx.objectStore('meta').delete(id); tx.objectStore('blobs').delete(id); await done(tx); },
      async usage() { return (await this.list()).reduce((n, m) => n + (m.size || 0), 0); },
    };
  }
  const filenameOk = n => typeof n === 'string' && n.length > 0 && n.length <= 160 && !/[\\/\u0000-\u001f]/.test(n);

  /** The single local pack store used by Modrinth installs, shader import (shader1b) and .gmod import (gmod2b). */
  function createLibrary({backend = idbBackend(), limit = LIBRARY_LIMIT} = {}) {
    const listeners = new Set();
    const changed = () => { for (const f of listeners) { try { f(); } catch { /* listener errors never affect storage */ } } };
    async function validate(kind, bytes) {
      if (!KIND_LIMITS[kind]) fail('bad-kind', 'Unsupported package kind');
      if (!(bytes instanceof Uint8Array) || bytes.length < 22 || bytes.length > KIND_LIMITS[kind]) fail('too-large', `Size outside the ${kind} limit`);
      if (bytes[0] !== 0x50 || bytes[1] !== 0x4b) fail('not-zip', 'Not a ZIP/JAR file');
    }
    return Object.freeze({
      /** Store verified bytes. `source` is {type:'modrinth',...} or {type:'local'}. Returns the record. */
      async add({kind, bytes, filename, title, version, source, analysis}) {
        await validate(kind, bytes);
        if (!filenameOk(filename)) fail('bad-filename', 'Unsuitable file name');
        const id = 'sha256:' + await sha256(bytes);
        const existing = await backend.getMeta(id);
        if (existing) return {...existing, duplicate: true};
        if (await backend.usage() + bytes.length > limit) fail('quota', 'Local pack library is full');
        const record = {id, kind, filename, title: String(title || filename).slice(0, 120), version: String(version || '').slice(0, 64), size: bytes.length,
          addedAt: Date.now(), source: source || {type: 'local'}, analysis: analysis ? {status: analysis.status, problems: analysis.problems, profile: analysis.profile} : null};
        await backend.put(record, bytes);
        changed();
        return record;
      },
      /** Local import (used by shader1b / gmod2b pickers): classifies by extension and runs the same analysis. */
      async importFile(file, profile = '26.3') {
        const name = String(file.name || '');
        const kind = /\.gmod$/i.test(name) ? 'gmod' : /\.jar$/i.test(name) ? 'fabric-jar' : /\.zip$/i.test(name) ? 'shader' : fail('bad-kind', 'Expected .zip, .gmod or .jar');
        if (file.size > KIND_LIMITS[kind]) fail('too-large', `File exceeds the ${kind} limit`);
        const bytes = new Uint8Array(await file.arrayBuffer());
        const analysis = await analyze(kind, bytes, profile);
        return this.add({kind, bytes, filename: name, title: name.replace(/\.[^.]+$/, ''), source: {type: 'local'}, analysis});
      },
      async list(kind) { return (await backend.list()).filter(m => !kind || m.kind === kind).sort((a, b) => b.addedAt - a.addedAt); },
      /** Read back with integrity check: a record whose bytes no longer hash to its id is refused (and flagged). */
      async get(id) {
        const meta = await backend.getMeta(id), bytes = meta && await backend.getBlob(id);
        if (!meta || !bytes) fail('missing', 'Pack not in the library');
        if ('sha256:' + await sha256(bytes) !== id) fail('corrupt', 'Stored pack failed its integrity check');
        return {meta, bytes};
      },
      async getFile(id) { const {meta, bytes} = await this.get(id); return new File([bytes], meta.filename, {type: meta.kind === 'fabric-jar' ? 'application/java-archive' : 'application/zip'}); },
      async remove(id) { await backend.delete(id); changed(); },
      usage: () => backend.usage(),
      onChange(fn) { listeners.add(fn); return () => listeners.delete(fn); },
    });
  }
  async function analyze(kind, bytes, profile, hardware) {
    return kind === 'shader' ? analyzeShader(bytes, profile, hardware) : kind === 'gmod' ? analyzeGmod(bytes, profile) : kind === 'fabric-jar' ? analyzeFabricJar(bytes, profile) : fail('bad-kind', 'Unsupported package kind');
  }

  const api = Object.freeze({API_HOST, CDN_HOST, PROFILES, KIND_LIMITS, LIBRARY_LIMIT, GMOD_CAPS, SHADER_ENGINE, ModrinthError,
    sha256, verifyHashes, openZip, analyze, analyzeShader, analyzeGmod, analyzeFabricJar, classifyFile, versionFiles, trustedUrl,
    createClient, createLibrary, memoryBackend, idbBackend});
  root.GaiusModrinthCore = api;
  if (typeof module === 'object' && module.exports) module.exports = api;
})(globalThis);
