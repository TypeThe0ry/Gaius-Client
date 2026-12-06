// Original Gaius test audit (integration site: shader2 + modrinth1): live Modrinth search -> verified download -> pack library ->
// shader packs panel (GaiusShaderPreview.importFile) -> Apply -> F3+T reload -> screenshot -> OFF -> reload -> screenshot.
// SEARCH=makeup (search text)  KIND=shader  Needs network (api.modrinth.com / cdn.modrinth.com).
import {writeFile} from 'node:fs/promises';
import {createHash} from 'node:crypto';
import {join} from 'node:path';
export async function run(api) {
  const {evaluate, sleep, output, screenshot, cdp} = api;
  const query = process.env.SEARCH || 'makeup';
  const keepWorldVisible = process.env.VISIBLE_WORLD === '1';
  if (keepWorldVisible) await cdp.send('Emulation.setFocusEmulationEnabled', {enabled: true});
  const report = {query, steps: []};
  const step = (name, value) => { report.steps.push({name, value}); };
  await sleep(3000);
  for (let i = 0; i < 30 && (await evaluate('typeof GaiusShaderPreview')) !== 'object'; i++) await sleep(1000); // standalone panel (WebGL2) installs after ~6 s
  const kd = (key, code, vk) => cdp.send('Input.dispatchKeyEvent', {type: 'rawKeyDown', key, code, windowsVirtualKeyCode: vk});
  const ku = (key, code, vk) => cdp.send('Input.dispatchKeyEvent', {type: 'keyUp', key, code, windowsVirtualKeyCode: vk});
  const reload = async () => { await kd('F3', 'F3', 114); await sleep(80); await kd('t', 'KeyT', 84); await sleep(80); await ku('t', 'KeyT', 84); await ku('F3', 'F3', 114); await sleep(15000); };
  const captureWorld = async name => {
    if (keepWorldVisible) {
      const status = () => evaluate(`(() => { const s = globalThis.__gaiusMinecraftState;
        return {screen: s ? String(s.screen || '') : null, overlay: s?.overlay ?? null, level: s?.level ?? null, focus: document.hasFocus()}; })()`);
      let frame = await status();
      for (let i = 0; i < 24 && (frame.screen !== '' || frame.overlay || !frame.level); ++i) {
        if (String(frame.screen).endsWith('PauseScreen')) { await kd('Escape', 'Escape', 27); await ku('Escape', 'Escape', 27); }
        await sleep(500); frame = await status();
      }
      step('capture state ' + name, frame);
      if (frame.screen !== '' || frame.overlay || !frame.level) return false;
    }
    return !!(await screenshot(name));
  };
  step('present', await evaluate(`JSON.stringify({core: !!globalThis.GaiusModrinthCore, modrinth: !!globalThis.GaiusModrinth, preview: !!globalThis.GaiusShaderPreview, pack: !!globalThis.GaiusShader2Pack, zip: !!globalThis.GaiusShaderPreviewZip})`));
  // The test browser refuses non-loopback traffic (chromeIsolationArgs), so the Modrinth API/CDN fetch runs in Node; everything after
  // the download (hash check, analysis, library, panel hand-off, Apply, OFF) runs in the page exactly as the product does.
  let hit, version, file, bytes;
  try {
    const download = async url => {
      const response = await fetch(url, {headers: {'user-agent': 'gaius-e2e-test'}});
      const data = Buffer.from(await response.arrayBuffer());
      step('download evidence', {url, status: response.status, bytes: data.length, sha256: createHash('sha256').update(data).digest('hex')});
      if (!response.ok) throw new Error(`HTTP ${response.status}: ${url}`);
      return data;
    };
    const api = async path => JSON.parse(await download('https://api.modrinth.com/v2' + path));
    const facets = encodeURIComponent(JSON.stringify([['project_type:shader'], ['versions:26.3']]));
    const hits = process.env.PROJECT ? {hits: [{project_id: process.env.PROJECT, title: process.env.PROJECT}]} : await api(`/search?query=${encodeURIComponent(query)}&facets=${facets}&limit=10`);
    hit = hits.hits.find(h => /ultra|fast|lite|low/i.test(h.title)) || hits.hits[0];
    const versions = await api(`/project/${hit.project_id}/version?game_versions=${encodeURIComponent('["26.3"]')}`);
    version = versions[0]; file = version.files.find(f => f.primary) || version.files[0];
    bytes = await download(file.url);
  } catch (e) { step('search+download', JSON.stringify({error: String(e && e.stack || e)})); await writeFile(join(output, 'e2e.json'), JSON.stringify(report, null, 1)); return report; }
  const found = await evaluate(`(async () => { try {
    const core = GaiusModrinthCore;
    const dl = {bytes: Uint8Array.from(atob(${JSON.stringify(bytes.toString('base64'))}), c => c.charCodeAt(0))};
    dl.hashes = await core.verifyHashes(dl.bytes, ${JSON.stringify(file.hashes)}, ${file.size});
    const library = GaiusModrinth.library();
    const record = await library.add({kind: 'shader', bytes: dl.bytes, filename: ${JSON.stringify(file.filename)}, title: ${JSON.stringify(hit.title)}, source: {type: 'modrinth', project: ${JSON.stringify(hit.project_id)}, version: ${JSON.stringify(version.id)}}, analysis: await core.analyze('shader', dl.bytes, '26.3')});
    globalThis.__e2e = {bytes: dl.bytes, name: ${JSON.stringify(file.filename)}};
    return JSON.stringify({hit: ${JSON.stringify(hit.title)}, version: ${JSON.stringify(version.version_number)}, file: ${JSON.stringify(file.filename)}, url: ${JSON.stringify(file.url)}, size: dl.bytes.length, hashes: dl.hashes, recordId: record && (record.id || record.meta && record.meta.id), analysis: record && record.analysis && {status: record.analysis.status, problems: record.analysis.problems && record.analysis.problems.slice(0, 5)}});
  } catch (e) { return JSON.stringify({error: String(e && e.stack || e)}); } })()`);
  step('search+download', found);
  await writeFile(join(output, 'e2e.json'), JSON.stringify(report, null, 1));
  if (/"error"/.test(found)) return report;
  if (process.env.DEBUG_EXPR) await evaluate(`globalThis.__gaiusPackDebugExpr = ${JSON.stringify(process.env.DEBUG_EXPR)}; 1`);
  const imported = await evaluate(`(async () => { try {
    const file = new File([__e2e.bytes], __e2e.name, {type: 'application/zip'});
    const ok = await GaiusShaderPreview.importFile(file);
    return JSON.stringify({ok, snap: GaiusShaderPreview.snapshot()});
  } catch (e) { return JSON.stringify({error: String(e && e.stack || e)}); } })()`);
  step('panel import', imported);
  const applied = await evaluate(`(async () => { try { const ok = await GaiusShaderPreview.apply(); return JSON.stringify({ok, snap: GaiusShaderPreview.snapshot(), pack: GaiusShader2Pack.state()}); } catch (e) { return JSON.stringify({error: String(e && e.stack || e)}); } })()`);
  step('apply', applied);
  step('wgsl scan', await evaluate(`JSON.stringify({fragHeads: Object.fromEntries(Object.entries(GaiusShaderOverride.P || {}).filter(([k]) => /celestial|sky$|particle|entity_solid$|terrain/.test(k)).map(([k, p]) => [k, ((p.fragmentCode || '').split('@fragment')[1] || '').slice(0, 220)])), vec3Out0: Object.entries(GaiusShaderOverride.P || {}).filter(([k, p]) => ['fragmentCode', 'mrtFragmentCode'].some(f => /@location\\(0\\) \\w+: vec3<f32>/.test(p[f] || ''))).map(([k]) => k), longLines: Object.entries(GaiusShaderOverride.P || {}).flatMap(([k, p]) => ['vertexCode', 'fragmentCode', 'mrtFragmentCode'].map(f => [k + '.' + f, ((p[f] || '').split('\\n')[${process.env.DUMP_LINE || 3999}] || '').slice(${process.env.DUMP_FROM || 0}, ${process.env.DUMP_FROM ? Number(process.env.DUMP_FROM) + 600 : 160})]).filter(x => x[1]))})`));
  if (process.env.DUMP_VERT) step('terrain vertex', await evaluate(`(() => { const v = (GaiusShaderOverride.translated && GaiusShaderOverride.translated.terrain || {}).vertex || ''; const L = v.split('\\n'); const keep = L.map((l, i) => [i, l]).filter(([i, l]) => /^\\s*(layout|in |out |flat |uniform|attribute)|gl_Position|iris_ModelView|iris_Chunk|iris_Position|iris_Camera|void main/.test(l)); return JSON.stringify(keep.slice(0, 160).map(([i, l]) => i + ': ' + l.trim().slice(0, 170))); })()`));
  if (process.env.DUMP_FRAG) step('terrain fragment', await evaluate(`(() => { const f = (GaiusShaderOverride.translated && GaiusShaderOverride.translated.terrain || {}).fragment || ''; const i = f.lastIndexOf('void main'); return JSON.stringify({len: f.length, head: f.slice(0, 1500), main: f.slice(i, i + ${Number(process.env.DUMP_FRAG) || 6000})}); })()`));
  if (/"ok":false/.test(applied) || process.env.DUMP_IFACE) step('translated interface', await evaluate(`JSON.stringify(Object.fromEntries(Object.entries(GaiusShaderOverride.translated || {}).map(([k, v]) => [k, {vin: (v.vertex || '').split('\\n').filter(l => /\\b(in|out)\\b/.test(l) && !/^\\s*(\\/\\/|#)/.test(l)).slice(0, 60), fin: (v.fragment || '').split('\\n').filter(l => /\\b(in|out)\\b/.test(l) && !/^\\s*(\\/\\/|#)/.test(l)).slice(0, 60)}])))`));
  await writeFile(join(output, 'e2e.json'), JSON.stringify(report, null, 1));
  await reload();
  await captureWorld('e2e-pack-on');
  step('state after reload', await evaluate(`JSON.stringify({pack: GaiusShader2Pack.state(), post: globalThis.GaiusShader2Post ? GaiusShader2Post.state() : null, webgpu: !!(globalThis.GaiusWebGpu && GaiusWebGpu.device), gl: globalThis.GaiusShader2Gl ? GaiusShader2Gl.state() : null, programs: Object.keys(GaiusShaderOverride.P || {}), glAux: GaiusShaderOverride.glAux ? GaiusShaderOverride.glAux.size : null, gpu: {failures: globalThis.GaiusWebGpu && GaiusWebGpu.stats && GaiusWebGpu.stats.pipelineFailures}, shadow: globalThis.GaiusWebGpu && GaiusWebGpu.shaderMrt && GaiusWebGpu.shaderMrt.shadow && GaiusWebGpu.shaderMrt.shadow.stats})`));
  if (process.env.READBACK && (await evaluate('!!globalThis.GaiusShaderOverride?.gl && !!globalThis.GaiusShader2Gl')) === true) {
    await evaluate('GaiusShader2Gl.requestReadback(); 1');
    let capture;
    for (let i = 0; i < 40 && !capture; i++) { await sleep(250); capture = await evaluate('GaiusShader2Gl.readback()'); }
    step('gl readback', capture || {error: 'no GL post frame before timeout'});
    await writeFile(join(output, 'e2e.json'), JSON.stringify(report, null, 1));
  }
  if (process.env.READBACK && (await evaluate('!!globalThis.GaiusWebGpu?.device && !!globalThis.GaiusShaderOverride?.shadow')) === true) {
    step('webgpu shadow readback', await evaluate(`(async () => {
      const o = GaiusShaderOverride, gpu = GaiusWebGpu, d = gpu.device, r = o.extraResources();
      const mat = gpu.shaderMrt.shadow.pending;
      const size = r.size, stride = Math.ceil(size * 4 / 256) * 64;
      const buf = d.createBuffer({size: stride * 4 * size, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ});
      try {
        const enc = d.createCommandEncoder();
        enc.copyTextureToBuffer({texture: r.depth, aspect: 'depth-only'}, {buffer: buf, bytesPerRow: stride * 4}, [size, size]);
        d.queue.submit([enc.finish()]);
        await buf.mapAsync(GPUMapMode.READ);
        const raw = new Float32Array(buf.getMappedRange());
        const get = (x, y) => raw[(size - 1 - Math.floor((y + 0.5) * size / 128)) * stride + Math.floor((x + 0.5) * size / 128)];
        let invalid = 0, belowClear = 0, min = 1, max = 0, sum = 0;
        for (let y = 0; y < 128; ++y) for (let x = 0; x < 128; ++x) {
          const z = get(x, y);
          if (!Number.isFinite(z)) { ++invalid; continue; }
          if (z < 0.9999) ++belowClear;
          min = Math.min(z, min); max = Math.max(z, max); sum += z;
        }
        return {size, view: mat && Array.from(mat.slice(0, 16)), projection: mat && Array.from(mat.slice(16, 32)),
          depth: {n: 16384 - invalid, invalid, belowClear, min, max, mean: sum / (16384 - invalid), samples: [0.2, 0.5, 0.8].map(y => get(64, Math.floor(y * 128)))}};
      } catch (error) { return {error: String(error)}; } finally { buf.destroy(); }
    })()`));
    await writeFile(join(output, 'e2e.json'), JSON.stringify(report, null, 1));
  }
  if (process.env.GL_SWEEP && (await evaluate('!!globalThis.GaiusShaderOverride?.gl')) === true) {
    const stages = await evaluate('GaiusShader2Gl.postStages()');
    try {
      for (let n = 0; n <= stages.length; ++n) {
        await evaluate('GaiusShader2Gl.setPostLimit(' + n + '); 1');
        await sleep(2000);
        await captureWorld('e2e-gl-stage-' + String(n).padStart(2, '0') + '-' + (n ? stages[n - 1] : 'none'));
      }
    } finally { await evaluate('GaiusShader2Gl.setPostLimit(undefined); 1'); }
  }
  if (process.env.DUMP_STAGE) step('stage wgsl', await evaluate(`JSON.stringify(GaiusShader2Post.stageSources(${JSON.stringify(process.env.DUMP_STAGE)}))`));
  if (process.env.PATCHES) { // test hook: JSON [[stage, from, to, tag]] applied after the first screenshot to the compiled WGSL
    for (const [stage, from, to, tag] of JSON.parse(process.env.PATCHES)) {
      step('patch ' + tag, await evaluate(`String(GaiusShader2Post.patchStage(${JSON.stringify(stage)}, ${JSON.stringify(from)}, ${JSON.stringify(to)}))`));
      await sleep(3000); await screenshot('e2e-patch-' + tag);
    }
  }
  if (process.env.SWEEP) {
    // Render only the first n post stages and screenshot each: shows which stage turns the picture white/black.
    const names = JSON.parse(await evaluate('JSON.stringify(GaiusShader2Post.state().stages)'));
    for (let n = 0; n <= names.length; n++) {
      await evaluate('GaiusShader2Post.setLimit(' + n + '); 1');
      await sleep(2500);
      await screenshot('e2e-stage-' + String(n).padStart(2, '0') + '-' + (n ? names[n - 1] : 'none'));
      if (process.env.READBACK) step('buffers after ' + n, await evaluate(`(async () => { try {
        const P = GaiusShader2Post, d = GaiusWebGpu.device, out = {};
        const list = [...P.targets().entries()].filter(([id]) => id >= 0).map(([id, t]) => [id, t]).concat([['depth', {tex: [P.depthTexture()], cur: 0}]]);
        for (const [id, t] of list) { if (!t) continue;
          const tex = t.tex[t.cur]; if (!tex) { out[id] = 'no texture'; continue; }
          const half = tex.format === 'rgba16float', bpp = half ? 8 : 4, w = tex.width, h = tex.height, bpr = Math.ceil(w * bpp / 256) * 256, buf = d.createBuffer({size: bpr * h, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ});
          const enc = d.createCommandEncoder(); enc.copyTextureToBuffer({texture: tex}, {buffer: buf, bytesPerRow: bpr}, [w, h]); d.queue.submit([enc.finish()]);
          await buf.mapAsync(GPUMapMode.READ); const raw = buf.getMappedRange().slice(0), u = new Uint16Array(raw), fl = new Float32Array(raw);
          const f = x => { const e = (x >> 10) & 31, m = x & 1023, sg = x >> 15 ? -1 : 1; return e === 0 ? sg * m * 5.96e-8 : e === 31 ? (m ? NaN : sg * Infinity) : sg * Math.pow(2, e - 15) * (1 + m / 1024); };
          const get = (x, y) => half ? f(u[y * bpr / 2 + x * 4]) : fl[y * bpr / 4 + x];
          let sum = 0, sq = 0, n = 0, mn = 1e9, mx = -1e9, edge = 0; for (let y = 0; y < h; y += 8) for (let x = 0; x < w - 1; x += 8) { const v = get(x, y); sum += v; sq += v * v; n++; edge += Math.abs(v - get(x + 1, y)); if (v < mn) mn = v; if (v > mx) mx = v; }
          const centerRows = [];
          for (let y = Math.max(0, (h >> 1) - 3); y < Math.min(h, (h >> 1) + 4); y++) {
            let total = 0, valid = 0, invalid = 0;
            for (let x = 0; x < w; x++) {
              const v = get(x, y);
              if (Number.isFinite(v)) { total += v; valid++; } else invalid++;
            }
            centerRows.push({y, mean: valid ? +(total / valid).toFixed(5) : null, invalid});
          }
          const mean = sum / n; out[id] = {width: w, height: h, centerRows, edge: +(edge / n).toFixed(5), mean: +mean.toFixed(4), std: +Math.sqrt(Math.max(0, sq / n - mean * mean)).toFixed(4), min: +mn.toFixed(4), max: +mx.toFixed(4), samples: [[100, 100], [640, 288], [1000, 500], [300, 450]].map(([x, y]) => x < w && y < h ? +get(x, y).toFixed(4) : null)}; buf.unmap(); buf.destroy(); }
        return JSON.stringify(out); } catch (e) { return JSON.stringify({error: String(e && e.stack || e)}); } })()`));
      await writeFile(join(output, 'e2e.json'), JSON.stringify(report, null, 1));
    }
    await evaluate('GaiusShader2Post.setLimit(undefined); 1');
  }
  await evaluate('GaiusShaderPreview.off(); "off"');
  await reload();
  await captureWorld('e2e-pack-off');
  step('state after off', await evaluate(`JSON.stringify({pack: GaiusShader2Pack.state()})`));
  await writeFile(join(output, 'e2e.json'), JSON.stringify(report, null, 1));
  return report;
}
