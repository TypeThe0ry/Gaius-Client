import {createRequire} from 'node:module';
import {readFileSync, readdirSync} from 'node:fs';
import {join} from 'node:path';
const require = createRequire(import.meta.url);
const core = require('./pack-core.js');
export const {toVulkan, compilePair, compilePairGl, compileCompute, glslToSpirv, varyings} = core;

export async function loadTools(siteDir, xlatPath) {
  const require = createRequire(import.meta.url);
  const find = (dir, re) => readdirSync(dir).find(f => re.test(f));
  const tc = require(join(siteDir, find(siteDir, /^gaius-shader-toolchain\..*\.js$/)));
  const shaderc = require(join(siteDir, find(siteDir, /^gaius-shaderc\..*\.js$/)));
  const spvc = require(join(siteDir, find(siteDir, /^gaius-spvc\..*\.js$/)));
  const api = await tc.createToolchain({
    shadercFactory: shaderc, spvcFactory: spvc,
    shadercModule: await WebAssembly.compile(readFileSync(join(siteDir, find(siteDir, /^gaius-shaderc\..*\.wasm$/)))),
    spvcModule: await WebAssembly.compile(readFileSync(join(siteDir, find(siteDir, /^gaius-spvc\..*\.wasm$/)))), cacheVersion: 'pack'});
  const xdir = join(siteDir, 'runtime/webgpu');
  require(join(xdir, find(xdir, /^shaderxlat-job\..*\.js$/)));
  const xmod = await WebAssembly.compile(readFileSync(xlatPath || join(xdir, find(xdir, /^gaius-shaderxlat\..*\.wasm$/))));
  const xlat = globalThis.GaiusShaderXlatJob.instantiateSync(xmod);
  return {api, xlat};
}
