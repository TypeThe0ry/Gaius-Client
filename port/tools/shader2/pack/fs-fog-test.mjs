// Original Gaius code (MIT). Offline shader compiler regression test; pass a staged shader2 site as argv[2].
import assert from 'node:assert/strict';
import {resolve} from 'node:path';
import {compileFullscreen, loadTools} from './fs-compile.mjs';

assert.ok(process.argv[2], 'Usage: node fs-fog-test.mjs SITE_DIR');
const tools = await loadTools(resolve(process.argv[2]));
const expression = '(a / b) * exp2(-c * b) * (1.0 - exp2(-d * e * b)) / e';
const fragment = numerator => `#version 300 es
precision highp float;
uniform float direction;
out vec4 color;
float integrate(float a, float b, float c, float d, float e) {
  return ${numerator};
}
void main() { color = vec4(integrate(0.5, 0.02, 64.0, 128.0, direction)); }`;
for (const gl of [false, true]) {
  const compile = numerator => {
    const result = compileFullscreen(tools, '', fragment(numerator), {gl, final: true});
    return gl ? result.fragment.source : result.fragment.wgsl;
  };
  assert.match(compile(expression), /s2_fs_exponential_integral/);
  assert.doesNotMatch(compile(expression.replace(/\/ e$/, '/ d')), /s2_fs_exponential_integral/);
}
console.log('Both post backends stabilize the matching integral and leave a different divisor alone');
