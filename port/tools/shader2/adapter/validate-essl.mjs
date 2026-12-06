// Original Gaius test: compile ESSL 300 vertex/fragment pairs in Chrome WebGL2 and print the logs.
// node validate-essl.mjs DIR PREFIX...   (reads DIR/PREFIX.vsh.essl and .fsh.essl)
import {createRequire} from 'node:module';
import {readFileSync} from 'node:fs';
const require = createRequire(import.meta.url);
const puppeteer = require(process.env.PUPPETEER_CORE || 'puppeteer-core');
const [dir, ...names] = process.argv.slice(2);
const browser = await puppeteer.launch({executablePath: process.env.CHROME || '/usr/local/bin/google-chrome', headless: 'new', args: ['--no-sandbox', '--use-angle=swiftshader', '--enable-unsafe-swiftshader']});
const page = await browser.newPage();
let bad = 0;
for (const name of names) {
  const vs = readFileSync(`${dir}/${name}.vsh.essl`, 'utf8'), fs = readFileSync(`${dir}/${name}.fsh.essl`, 'utf8');
  const r = await page.evaluate((vs, fs) => {
    const gl = document.createElement('canvas').getContext('webgl2');
    if (!gl) return {error: 'no webgl2'};
    const compile = (type, src) => { const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return {ok: gl.getShaderParameter(s, gl.COMPILE_STATUS), log: gl.getShaderInfoLog(s), s}; };
    const v = compile(gl.VERTEX_SHADER, vs), f = compile(gl.FRAGMENT_SHADER, fs);
    let link = null;
    if (v.ok && f.ok) { const p = gl.createProgram(); gl.attachShader(p, v.s); gl.attachShader(p, f.s); gl.linkProgram(p); link = {ok: gl.getProgramParameter(p, gl.LINK_STATUS), log: gl.getProgramInfoLog(p)}; }
    return {vertex: {ok: v.ok, log: v.log.slice(0, 600)}, fragment: {ok: f.ok, log: f.log.slice(0, 600)}, link};
  }, vs, fs);
  const ok = r.vertex?.ok && r.fragment?.ok && r.link?.ok;
  if (!ok) bad++;
  console.log((ok ? 'PASS ' : 'FAIL ') + name, ok ? '' : JSON.stringify(r));
}
await browser.close();
process.exit(bad ? 1 : 0);
