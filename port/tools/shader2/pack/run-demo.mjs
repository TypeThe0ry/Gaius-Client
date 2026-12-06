import {readFileSync, writeFileSync} from 'node:fs';
import {loadTools, compilePair} from './pack-compile.mjs';
const [site, dir, out] = process.argv.slice(2);
const tools = await loadTools(site);
try {
  const r = compilePair(tools, readFileSync(`${dir}.vsh.essl`, 'utf8'), readFileSync(`${dir}.fsh.essl`, 'utf8'), {blockIds: [1, 2, 3]});
  writeFileSync(out + '.v.glsl', r.vk.v); writeFileSync(out + '.f.glsl', r.vk.f);
  writeFileSync(out + '.v.wgsl', r.vertex.wgsl); writeFileSync(out + '.f.wgsl', r.fragment.wgsl);
  console.log('OK', 'vbind', JSON.stringify(r.vertex.bindings).slice(0, 400), 'fbind', JSON.stringify(r.fragment.bindings).slice(0, 400));
  console.log('derived', [...r.ctx.derived].join(','), '| defaulted', [...r.ctx.defaulted].join(','), '| stubbed', [...r.ctx.stubbed].join(','));
} catch (e) { console.log('FAIL', String(e.message).slice(0, 1500)); process.exit(1); }
