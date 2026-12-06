// Original Gaius test audit: load a pack ZIP through GaiusShader2Pack (page), reload resources (F3+T), screenshot.
// PACK_ZIP=/path/to/pack.zip  (site must contain pack-core/pack-runtime via make-runtime-site.mjs)
import {execFileSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
export async function run(api) {
  const {evaluate, sleep, output, screenshot, cdp, command} = api;
  const zip = process.env.PACK_ZIP;
  const names = execFileSync('unzip', ['-Z1', zip], {encoding: 'utf8', maxBuffer: 1 << 26}).split('\n').filter(n => /^shaders\/.*\.(vsh|fsh|glsl|inc|properties|h)$/i.test(n));
  const files = {};
  for (const n of names) files[n] = execFileSync('unzip', ['-p', zip, n], {encoding: 'utf8', maxBuffer: 1 << 26});
  const pngNames = execFileSync('unzip', ['-Z1', zip], {encoding: 'utf8', maxBuffer: 1 << 26}).split('\n').filter(n => /^shaders\/textures\/.*\.png$/i.test(n));
  const textures = {};
  for (const n of pngNames) textures[n.slice('shaders/'.length)] = execFileSync('unzip', ['-p', zip, n], {maxBuffer: 1 << 26}).toString('base64');
  const report = {files: names.length, steps: []};
  await sleep(2000);
  const kd = (key, code, vk) => cdp.send('Input.dispatchKeyEvent', {type: 'rawKeyDown', key, code, windowsVirtualKeyCode: vk});
  const ku = (key, code, vk) => cdp.send('Input.dispatchKeyEvent', {type: 'keyUp', key, code, windowsVirtualKeyCode: vk});
  const loaded = await evaluate(`(async () => { try { const tex = {}; for (const [k, b64] of Object.entries(${JSON.stringify(textures)})) tex[k] = Uint8Array.from(atob(b64), c => c.charCodeAt(0)); const r = await GaiusShader2Pack.load(${JSON.stringify(files)}, {textures: tex, timeoutMs: 90000, debugExpr: ${JSON.stringify(process.env.DEBUG_EXPR || '')}, post: ${process.env.STAGES_JSON ? 'false' : 'true'}}); ${process.env.STAGES_JSON ? `await GaiusShader2Post.setup(${readFileSync(process.env.STAGES_JSON, 'utf8')});` : ''} return JSON.stringify(r); } catch (e) { return 'ERR ' + (e && e.stack || e); } })()`);
  report.load = String(loaded).slice(0, 4000);
  report.locations = await evaluate(`JSON.stringify(Object.fromEntries(Object.entries(GaiusShaderOverride.P).map(([k, p]) => {
    const locs = code => [...code.matchAll(/@location\\((\\d+)\\)(?: @interpolate\\(([^)]*)\\))? (\\w+): (\\w+(?:<[^>]*>)?)/g)].map(m => m[1] + ':' + (m[2] || 'p') + ':' + m[4]).sort().join(' ');
    const fi = p.fragmentCode.indexOf('@fragment'), vi = p.vertexCode.indexOf('struct VertexOutput');
    return [k, {frag: locs(p.fragmentCode.slice(fi)), mrtFrag: p.mrtFragmentCode ? locs(p.mrtFragmentCode.slice(p.mrtFragmentCode.indexOf('@fragment'))) : null, vert: locs(p.vertexCode.slice(vi, vi + 1500))}];
  })))`);
  await writeFile(join(output, 'pack-load.json'), JSON.stringify(report, null, 1));
  if (/^ERR/.test(String(loaded))) return report;
  // F3+T reloads resources: shader pipelines and the mesh model table are rebuilt with the override.
  await kd('F3', 'F3', 114); await sleep(80); await kd('t', 'KeyT', 84); await sleep(80); await ku('t', 'KeyT', 84); await ku('F3', 'F3', 114);
  await sleep(15000);
  await screenshot('pack-after-reload');
  report.errors = await evaluate('JSON.stringify(GaiusShaderOverride.errors)');
  report.fragOut = await evaluate(`JSON.stringify(Object.entries(GaiusShaderOverride.P).filter(([k, p]) => p.mrtFragmentCode).map(([k, p]) => { const i = p.mrtFragmentCode.indexOf('@fragment'); const tail = p.mrtFragmentCode.slice(i); const r = /fn main\\(([^)]*)\\) -> ([^{]*)\\{/.exec(tail); const st = /struct FragmentOutput \\{([^}]*)\\}/.exec(p.mrtFragmentCode); return [k, r && r[2], st && st[1].replace(/\\s+/g, ' ')]; }))`);
  report.mrtState = await evaluate('JSON.stringify({mrt: GaiusShaderOverride.mrt && {buffers: GaiusShaderOverride.mrt.buffers, sceneSlot: GaiusShaderOverride.mrt.sceneSlot}, wm: Object.entries(GaiusShaderOverride.P).map(([k, p]) => [k, p.writesMain, p.slots])})');
  report.programs = await evaluate(`JSON.stringify(Object.entries(GaiusShaderOverride.P).map(([k, p]) => [k, p.slots, !!p.mrtFragmentCode, (p.mrtFragmentCode || '').split('@location').length - 1, GaiusShaderOverride.mrt && GaiusShaderOverride.mrt.buffers]))`);
  report.extras = await evaluate(`JSON.stringify(Object.entries(GaiusShaderOverride.P).map(([k, p]) => [k, p.shadowUbo, p.extras]))`);
  report.mrt = await evaluate(`(async () => {
    const o = GaiusShaderOverride, d = GaiusWebGpu.device;
    if (!o.mrt || !o.mrt.textures) return JSON.stringify({mrt: o.mrt ? 'no textures yet' : 'off'});
    const out = {views: Array.from(GaiusWebGpu.shaderMrt.views2.values()), dbg: GaiusWebGpu.shaderMrt.dbg, buffers: o.mrt.buffers, shadow: (GaiusWebGpu.shaderMrt.shadow && GaiusWebGpu.shaderMrt.shadow.stats), shaderMrt: {n: GaiusWebGpu.shaderMrt.n, variants: GaiusWebGpu.shaderMrt.variants, w: GaiusWebGpu.shaderMrt.w, h: GaiusWebGpu.shaderMrt.h}, tex: []};
    for (const t of o.mrt.textures) {
      const w = t.width, h = t.height, bpr = Math.ceil(w * 8 / 256) * 256;
      const buf = d.createBuffer({size: bpr * h, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ});
      const enc = d.createCommandEncoder(); enc.copyTextureToBuffer({texture: t}, {buffer: buf, bytesPerRow: bpr}, [w, h]); d.queue.submit([enc.finish()]);
      await buf.mapAsync(GPUMapMode.READ);
      const u16 = new Uint16Array(buf.getMappedRange());
      const half = v => { const e = (v >> 10) & 31, m = v & 1023, sgn = v & 0x8000 ? -1 : 1; return e === 0 ? sgn * m * 5.96e-8 : e === 31 ? NaN : sgn * Math.pow(2, e - 15) * (1 + m / 1024); };
      let nonzero = 0, total = 0; const samples = [];
      for (let y = 0; y < h; y += 16) for (let x = 0; x < w; x += 16) {
        const i = y * (bpr / 2) + x * 4; total++;
        if (u16[i] | u16[i + 1] | u16[i + 2] | u16[i + 3]) nonzero++;
        if (samples.length < 6 && (x + y) % 160 === 0) samples.push([x, y, half(u16[i]).toFixed(3), half(u16[i + 1]).toFixed(3), half(u16[i + 2]).toFixed(3), half(u16[i + 3]).toFixed(3)]);
      }
      out.tex.push({w, h, nonzeroFraction: nonzero / total, samples});
      buf.unmap(); buf.destroy();
    }
    return JSON.stringify(out);
  })()`);
  await writeFile(join(output, 'pack-load.json'), JSON.stringify(report, null, 1));
  if (process.env.SHADOW_DEPTH !== '0') {
    const sd = await evaluate(`(async () => { const o = GaiusShaderOverride, d = GaiusWebGpu.device, r = o.extraResources && o.extraResources(); if (!r) return 'none';
      const w = r.size, bpr = Math.ceil(w * 4 / 256) * 256, buf = d.createBuffer({size: bpr * w, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ});
      const enc = d.createCommandEncoder(); enc.copyTextureToBuffer({texture: r.depth, aspect: 'depth-only'}, {buffer: buf, bytesPerRow: bpr}, [w, w]); d.queue.submit([enc.finish()]);
      await buf.mapAsync(GPUMapMode.READ); const f = new Float32Array(buf.getMappedRange().slice(0)); buf.unmap(); buf.destroy();
      let less = 0, total = 0, min = 1; const out = new Uint8Array(w * w);
      for (let y = 0; y < w; y++) for (let x = 0; x < w; x++) { const v = f[y * (bpr / 4) + x]; total++; if (v < 0.9999) less++; if (v < min) min = v; out[y * w + x] = Math.max(0, Math.min(255, Math.round(v * 255))); }
      let bin = ''; for (let i = 0; i < out.length; i += 8192) bin += String.fromCharCode.apply(null, out.subarray(i, i + 8192));
      return JSON.stringify({w, less, total, min, pgm: btoa(bin)}); })()`);
    try { const j = JSON.parse(sd); if (j.pgm) { await writeFile(join(output, 'shadow-depth.pgm'), Buffer.concat([Buffer.from(`P5 ${j.w} ${j.w} 255\n`), Buffer.from(j.pgm, 'base64')])); delete j.pgm; } report.shadowDepth = j; } catch (e) { report.shadowDepth = String(sd).slice(0, 200); }
  }
  report.frame = await evaluate('JSON.stringify(Array.from(GaiusShaderOverride.frame || []))');
  report.post = await evaluate('JSON.stringify(globalThis.GaiusShader2Post ? GaiusShader2Post.state() : null)');
  await writeFile(join(output, 'pack-load.json'), JSON.stringify(report, null, 1));
  async function readTargets() { return evaluate(`(async () => {
    const d = GaiusWebGpu.device, out = {};
    for (const [id, t] of GaiusShader2Post.targets()) {
      if (id < 0) continue;
      const tex = t.tex[t.cur], w = tex.width, h = tex.height, bpr = Math.ceil(w * 8 / 256) * 256;
      const buf = d.createBuffer({size: bpr * h, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ});
      const enc = d.createCommandEncoder(); enc.copyTextureToBuffer({texture: tex}, {buffer: buf, bytesPerRow: bpr}, [w, h]); d.queue.submit([enc.finish()]);
      await buf.mapAsync(GPUMapMode.READ);
      const u16 = new Uint16Array(buf.getMappedRange());
      const half = v => { const e = (v >> 10) & 31, m = v & 1023, sg = v & 0x8000 ? -1 : 1; return e === 0 ? sg * m * 5.96e-8 : e === 31 ? NaN : sg * Math.pow(2, e - 15) * (1 + m / 1024); };
      let n = 0, nan = 0, sum = [0, 0, 0, 0];
      for (let y = 0; y < h; y += 24) for (let x = 0; x < w; x += 24) { const i = y * (bpr / 2) + x * 4; n++; for (let c = 0; c < 4; c++) { const v = half(u16[i + c]); if (v === v) sum[c] += v; else nan++; } }
      out[id] = sum.map(v => +(v / n).toFixed(3)).concat([+(nan / (n * 4)).toFixed(3)]);
      buf.unmap(); buf.destroy();
    }
    return JSON.stringify(out);
  })()`); }
  if (process.env.STAGE_SWEEP) {
    report.sweep = [];
    const total = JSON.parse(await evaluate('JSON.stringify(GaiusShader2Post.state().stages.length)'));
    for (let n = 0; n <= total; n++) {
      await evaluate(`GaiusShader2Post.setLimit(${n})`);
      await sleep(1500);
      report.sweep.push({stages: n, means: await readTargets()});
    }
    await evaluate('GaiusShader2Post.setLimit(undefined)');
    await writeFile(join(output, 'pack-load.json'), JSON.stringify(report, null, 1));
  }
  report.targets = await evaluate(`(async () => {
    const d = GaiusWebGpu.device, out = {};
    for (const [id, t] of GaiusShader2Post.targets()) {
      if (id < 0) continue;
      const tex = t.tex[t.cur], w = tex.width, h = tex.height, bpr = Math.ceil(w * 8 / 256) * 256;
      const buf = d.createBuffer({size: bpr * h, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ});
      const enc = d.createCommandEncoder(); enc.copyTextureToBuffer({texture: tex}, {buffer: buf, bytesPerRow: bpr}, [w, h]); d.queue.submit([enc.finish()]);
      await buf.mapAsync(GPUMapMode.READ);
      const u16 = new Uint16Array(buf.getMappedRange());
      const half = v => { const e = (v >> 10) & 31, m = v & 1023, sg = v & 0x8000 ? -1 : 1; return e === 0 ? sg * m * 5.96e-8 : e === 31 ? NaN : sg * Math.pow(2, e - 15) * (1 + m / 1024); };
      let nz = 0, n = 0, sum = [0, 0, 0, 0]; const px = [];
      for (let y = 0; y < h; y += 24) for (let x = 0; x < w; x += 24) { const i = y * (bpr / 2) + x * 4; n++; let any = false; for (let c = 0; c < 4; c++) { const v = half(u16[i + c]); if (v === v) sum[c] += v; if (u16[i + c]) any = true; } if (any) nz++; if (px.length < 3 && x === 600 && y % 120 === 0) px.push([x, y, ...[0, 1, 2, 3].map(c => +half(u16[i + c]).toFixed(3))]); }
      out[id] = {cur: t.cur, external: t.external, nonzero: +(nz / n).toFixed(3), mean: sum.map(v => +(v / n).toFixed(3)), px};
      buf.unmap(); buf.destroy();
    }
    return JSON.stringify(out);
  })()`);
  await writeFile(join(output, 'pack-load.json'), JSON.stringify(report, null, 1));
  const dump = await evaluate('JSON.stringify(globalThis.GaiusWebGpu?.dumpShaders?.() ?? null)');
  await writeFile(join(output, 'wgsl-dump.json'), dump || 'null');
  return report;
}
