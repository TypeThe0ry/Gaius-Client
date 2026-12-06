// Original Gaius code (MIT). node make-runtime-site.mjs SITE_DIR(copy of a shader2-enabled staged site)
// Injects pack-core.js + pack-runtime.js (no pack loaded) so a test can call GaiusShader2Pack.load(files).
import {readFileSync, writeFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
const [site] = process.argv.slice(2);
const here = new URL('.', import.meta.url).pathname;
const zipjs = readFileSync(here + '../../shader-preview/zip.js', 'utf8');
const ui = process.argv.includes('--ui');
const js = readFileSync(here + 'iris-expr.js', 'utf8') + '\n' + readFileSync(here + 'pack-core.js', 'utf8') + '\n' + readFileSync(here + 'fs-compile.js', 'utf8') + '\n' + readFileSync(here + 'compute-source.js', 'utf8') + '\n' + readFileSync(here + 'compute-runtime.js', 'utf8') + '\n' + readFileSync(here + 'pack-post.js', 'utf8') + '\n' + readFileSync(here + 'pack-runtime.js', 'utf8')
  + (ui ? '\n' + zipjs + '\n' + readFileSync(here + 'pack-panel.js', 'utf8') : '')
  + '\n' + readFileSync(here + 'gl-pack.js', 'utf8');
// Shader archives are never embedded. Compute support is a separate optional runtime.
let computeJs = '';
if (site && site !== '--emit-js' && process.env.GAIUS_SHADER2 !== '0' && process.env.GAIUS_SHADER2_COMPUTE_WASM) {
  const wasm = readFileSync(process.env.GAIUS_SHADER2_COMPUTE_WASM);
  const file = `gaius-shader2-compute.${createHash('sha256').update(wasm).digest('hex').slice(0, 16)}.wasm`;
  writeFileSync(`${site}/${file}`, wasm);
  computeJs += `globalThis.__gaiusShader2ComputeWasm = ${JSON.stringify('./' + file)};\n`;
}
if ((computeJs + js).toLowerCase().includes('</script')) throw new Error('script contains a closing tag');
if (process.argv.includes('--emit-js')) {
  writeFileSync(1, js);
  process.exit(0);
}
let html = readFileSync(`${site}/index.html`, 'utf8');
html = html.replace(/<script data-gaius-shader2>[\s\S]*?<\/script>/, '');
writeFileSync(`${site}/index.html`, html.replace('<head>', `<head><script data-gaius-shader2>${computeJs}${js}</script>`));
console.log('runtime injected', js.length);
