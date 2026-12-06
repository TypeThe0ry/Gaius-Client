// Original Gaius code (MIT). Builds a probe site: terrain pipelines run a real shader pack program.
// node make-pack-probe.mjs SITE_DIR(copy) PACK.zip ESSL_DIR(prefix of translated programs: gbuffers_terrain.{vsh,fsh}.essl)
import {readFileSync, writeFileSync, readdirSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {loadTools, compilePair} from './pack-compile.mjs';
const [site, zip, essl] = process.argv.slice(2);
const props = execFileSync('unzip', ['-p', zip, 'shaders/block.properties'], {encoding: 'utf8'});
const names = [], ids = [];
for (const line of props.split(/\r?\n/)) {
  const m = /^block\.(\d+)\s*=\s*(.*)$/.exec(line.trim()); if (!m) continue;
  ids.push(Number(m[1])); const idx = ids.length;
  for (const tok of m[2].split(/\s+/)) {
    if (!tok || tok[0] === '#' || tok[0] === '%' || /^\d/.test(tok)) continue;
    const parts = tok.split(':'); const name = parts.length >= 2 && !parts[1].includes('=') ? parts[0] + ':' + parts[1] : 'minecraft:' + parts[0];
    names.push(`${name}=${idx}`);
  }
}
const tools = await loadTools(site);
const r = compilePair(tools, readFileSync(`${essl}.vsh.essl`, 'utf8'), readFileSync(`${essl}.fsh.essl`, 'utf8'), {blockIds: ids, debug: process.env.PACK_DEBUG || ''});
const program = {vertexCode: r.vertex.wgsl, vertexEntry: 'main', fragmentCode: r.fragment.wgsl, fragmentEntry: 'main'};
const progs = {};
for (const n of ['solid_terrain_multidraw', 'cutout_terrain_multidraw']) progs['minecraft:pipeline/' + n] = program;
if (process.env.PACK_WATER) {
  const w = compilePair(tools, readFileSync(`${process.env.PACK_WATER}.vsh.essl`, 'utf8'), readFileSync(`${process.env.PACK_WATER}.fsh.essl`, 'utf8'), {blockIds: ids});
  progs['minecraft:pipeline/translucent_terrain_multidraw'] = {vertexCode: w.vertex.wgsl, vertexEntry: 'main', fragmentCode: w.fragment.wgsl, fragmentEntry: 'main'};
}
const pre = process.env.PACK_KEEP_MESHER ? '' : "(function(){var real;Object.defineProperty(globalThis,'GaiusKernelMirror',{configurable:true,get(){if(!real)return real;var w={};Object.keys(real).forEach(function(k){var v=real[k];w[k]=typeof v==='function'?v.bind(real):v});w.enabled=function(k){return k==='mesher'?false:real.enabled.apply(real,arguments)};return w},set(v){real=v}})})();\n";
const js = `globalThis.GaiusShaderOverride={active(){return true},P:${JSON.stringify(progs)},tagRevision(){return 1},blockTable(){return ${JSON.stringify(names.join(';'))}},program(n){return this.P[n]||null}};`;
let html = readFileSync(`${site}/index.html`, 'utf8');
html = html.replace(/<script>\(function\(\)\{var real;[\s\S]*?<\/script>/, '').replace(/<script>globalThis\.GaiusShaderOverride[\s\S]*?<\/script>/, '');
writeFileSync(`${site}/index.html`, html.replace('<head>', `<head><script>${pre}${js}</script>`));
for (const f of readdirSync(site).filter(f => /^gaius-wasm-worker\..*\.js$/.test(f))) {
  let w = readFileSync(`${site}/${f}`, 'utf8'); w = w.replace(/^(?:\(function\(\)\{var real;[^\n]*\n)?(?:globalThis\.GaiusShaderOverride=[^\n]*\n)?/, '');
  writeFileSync(`${site}/${f}`, pre + js + '\n' + w);
}
console.log('probe site ready; block ids', ids.length, 'names', names.length, 'wgsl bytes', program.vertexCode.length, program.fragmentCode.length);
