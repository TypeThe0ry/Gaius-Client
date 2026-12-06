// Original Gaius code (MIT)
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';
import {runInNewContext} from 'node:vm';
import {loadTools, glslToSpirv} from './pack-compile.mjs';

const require = createRequire(import.meta.url);
const iris = require('./iris-expr.js');
const site = resolve(process.env.SHADER2_SITE || 'site');
const requireEnv = name => {
  const value = process.env[name];
  if (!value) throw new Error(`set ${name} to the local shader pack ZIP path`);
  return value;
};
const makeupZip = requireEnv('SHADER2_MAKEUP_ZIP');
const miniatureZip = requireEnv('SHADER2_MINIATURE_ZIP');
require('../../shader-preview/zip.js');
const readPack = async path => (await globalThis.GaiusShaderPreviewZip.extract(new Blob([readFileSync(path)]))).files;
const [makeupFiles, miniatureFiles] = await Promise.all([readPack(makeupZip), readPack(miniatureZip)]);
const near = (actual, expected, label) => assert.ok(Math.abs(actual - expected) < 1e-8,
  `${label}: expected ${expected}, got ${actual}`);

// Browser script branch: deliberately no Node module, require, or DOM globals.
const browser = {};
runInNewContext(readFileSync(new URL('./iris-expr.js', import.meta.url), 'utf8'), browser);
const umd = browser.GaiusIrisExpr;
const browserItems = umd.parseProperties('uniform.float.scale = 1.0 / viewWidth').items;
assert.equal(umd.compileJs(browserItems)({viewWidth: 8}).scale, 0.125);

function parse(text, predefined) {
  const pre = iris.preprocessProperties(text, {predefined});
  assert.deepEqual(pre.errors, []);
  assert.deepEqual(pre.warnings, []);
  const parsed = iris.parseProperties(pre.text);
  assert.deepEqual(parsed.errors, []);
  return parsed.items;
}

// The game may not publish a biome or all registry constants. Unknowns do not
// select a biome, while real ID 0 and ordinary numeric membership remain valid.
const evalBiome = iris.compileJs(parse(`
uniform.float.cold = smooth(1, if(in(biome, BIOME_SNOW, BIOME_TUNDRA), 1, 0), 10, 10)
uniform.bool.wet = in(biome, BIOME_SWAMP)
uniform.bool.numeric = in(biome, 0, 5)
uniform.bool.plain = in(0, UNKNOWN, 4)
`));
for (const [frame, cold, wet, numeric] of [
  [{}, 0, false, false],
  [{BIOME_SWAMP: 0}, 0, false, false],
  [{biome: 0}, 0, false, true],
  [{biome: 0, BIOME_SWAMP: 0, BIOME_SNOW: 7}, 0, true, true],
  [{biome: 7, BIOME_SNOW: 7}, 1, false, false],
  [{biome: 5}, 0, false, true],
]) {
  evalBiome.state.reset();
  assert.deepEqual(evalBiome(frame), {cold, wet, numeric, plain: true});
}

const config = makeupFiles.get('lib/config.glsl');
const options = Object.fromEntries(['AA_TYPE', 'V_CLOUDS', 'CLOUD_VOL_STYLE'].map(name => {
  const match = new RegExp(`^#define ${name} (\\d+)`, 'm').exec(config);
  assert.ok(match, name);
  return [name, Number(match[1])];
}));
assert.equal(options.AA_TYPE, 2);
const makeupText = makeupFiles.get('shaders.properties');
const makeup = parse(makeupText, options);
const withoutAA = parse(makeupText, {...options, AA_TYPE: 0});
const aaOnly = new Set(withoutAA.map(item => item.name));
assert.deepEqual(makeup.filter(item => !aaOnly.has(item.name)).map(item => item.name),
  ['taaOffset', 'fixedTaaCorrection', 'ditherShift']);
const miniature = parse(miniatureFiles.get('shaders.properties'), {IS_IRIS: 1, MC_VERSION: 12111});
assert.equal(miniature.length, 0, 'Miniature 2.19 fixture has no custom declarations');

const projection = Float32Array.from([1, 0, 0, 0, 0, 2, 0, 0, 0, 7, 1, 0, 0, 0, 0, 1]);
const env = {viewWidth: 1024, viewHeight: 512, aspectRatio: 2, frameCounter: 35, gbufferProjection: projection};
const evalMakeup = iris.compileJs(makeup, {random: () => 0.25});
// dayMoment = worldTime/24000. At t=6000 the day parabola peaks at 1.25 (clamped
// to 1) and the day quartic is zero (volume mix 8). At 18000 the night curve
// peaks at 3.125 (clamped to 1), with volume 8. At 0 and 12000 the nearest
// center is 0.25 away (both parabolas clamp to 0 and the quartic gives 1).
// The daytime gate is 1 on [0, 12485), 0 at midnight, with ramps at dusk/dawn.
for (const [worldTime, day, night, dayNight, volume] of [
  [0, 0, 0, 1, 1], [6000, 1, 0, 1, 8], [12000, 0, 0, 1, 1], [18000, 0, 1, 0, 8],
]) {
  const values = evalMakeup({...env, worldTime});
  assert.equal(Object.keys(values).length, makeup.length);
  for (const [key, expected] of Object.entries({dayMixer: day, nightMixer: night, dayNightMix: dayNight, volumetricDayMixer: volume})) {
    near(values[key], expected, `${worldTime} ${key}`);
  }
}
near(evalMakeup({...env, worldTime: 12785}).dayNightMix, 0.5, 'dusk ramp');
near(evalMakeup({...env, worldTime: 23215}).dayNightMix, 0.5, 'dawn ramp');
const v = evalMakeup({...env, worldTime: 6000});
assert.equal(v.frameMod, 3);
assert.equal(v.pixelSizeX, 1 / 1024);
assert.equal(v.aspectRatioInverse, 0.5);
assert.deepEqual(v.taaOffset, [0.5 / 1024, -0.5 / 512]);
assert.deepEqual(v.fixedTaaCorrection, [0.51 / 1024, 0.51 / 512]);
assert.equal(v.ditherShift, 0.25);
near(v.softLod, 2, 'log2(512/128)');
near(v.fovYInverse, 0.5 / Math.atan(0.5), 'fovYInverse');
assert.equal(evalMakeup({...env, viewWidth: 512}).pixelSizeX, 1 / 512, 'frame env updates');
assert.deepEqual(iris.compileJs(miniature)(env), {});

const synthetic = parse(`#define BASE 2
#ifdef TEST
#if BASE > 1 && defined(TEST)
variable.float.gain = BASE
#else
uniform.float.excluded = 123
#endif
#endif
variable.float.sharedNoise = random()
uniform.float.jitter = sharedNoise
uniform.float.jitter2 = sharedNoise
uniform.float.smoothed = smooth(2, rainStrength, 1.0, 2.0)
uniform.float.legacy = smooth(3, wetness, 1.0)
uniform.float.axis = gbufferProjection.2.1 - gbufferProjection[1][2]
uniform.bool.gate = !false && (true || random() > 0.0)
uniform.vec4.weights = vec4(vec3(gain, 3, 4).zyx, if(gate, pow(2, 3), worldTime > 0, 99, 0))
uniform.float.mixValue = lerp(1, 3, float(gate) * 0.25)
uniform.float.misc = abs(-2) + sqrt(4) + cos(PI) + sin(pi) + tan(0) + asin(0) + acos(1) + atan(0) + atan2(1, 1) + exp(0) + log(1) + floor(1.9) + ceil(1.1) + round(1.6) + min(1, 2) + max(1, 2) + clamp(10, 0, 1) + fract(-1.25)
uniform.float.modulo = fmod(-3, 2) + (5 % 2) + (-3.5 % 2.0)
uniform.float.ratio = 1 / 2
uniform.int.bitwise = 0xF ^ 3
uniform.float.ternary = gate ? 0.5 : -0.5
`, {TEST: 1});
const preset = iris.parseProperties('uniform.float.q=2*OPTION', {predefined: {OPTION: '1+2'}});
assert.deepEqual(preset.errors, []);
assert.equal(iris.compileJs(preset.items)({}).q, 6);
assert.equal(iris.parseProperties('#if 1', {preprocess: true}).errors.length, 1);
assert.equal(iris.parseProperties('uniform.scalar bad = 1').items.length, 0); // ordinary property
assert.equal(iris.parseProperties('uniform.bad.x = 1').errors.length, 1);
assert.equal(iris.parseProperties('uniform.float.bad = 2 +').errors.length, 1);
let randomReads = 0;
const evalSynthetic = iris.compileJs(synthetic, {random: () => (++randomReads, 0.75)});
const dry = evalSynthetic({...env, frameTime: 0.1, rainStrength: 0, wetness: 0});
assert.equal(dry.jitter, dry.jitter2);
assert.equal(randomReads, 1, 'variable is evaluated once per frame and logical operators short-circuit');
assert.equal(dry.axis, 7, 'column 2 row 1 is not column 1 row 2');
assert.equal(dry.gate, true);
assert.deepEqual(dry.weights, [4, 3, 2, 8]);
assert.equal(dry.mixValue, 1.5);
near(dry.misc, 13.75 + Math.PI / 4, 'math functions');
assert.equal(dry.modulo, 0.5);
assert.equal(dry.ratio, 0.5);
assert.equal(dry.bitwise, 12);
assert.equal(dry.ternary, 0.5);
assert.equal(dry.smoothed, 0);
const wet = evalSynthetic({...env, frameTime: 0.1, rainStrength: 1, wetness: 1});
assert.equal(wet.smoothed, 0.5);
assert.equal(wet.legacy, 0.5);
assert.equal(evalSynthetic({...env, frameTime: 0.2, rainStrength: 0}).smoothed, 0.25);
assert.equal(iris.compileJs(synthetic)(env).smoothed, 0, 'independent evaluator');
evalSynthetic.state.reset();
assert.equal(evalSynthetic({...env, rainStrength: 1}).smoothed, 1);

const tools = await loadTools(site);
function compile(name, items) {
  const {glsl, definitions, unsupported} = iris.toGlsl(items, {builtins: {}});
  assert.ok(!/^#define (?:gain|hour_world|sharedNoise)\b/m.test(glsl));
  const uses = definitions.map(({name, type}) => {
    const value = type.startsWith('vec') ? `dot(${name}, ${type}(1.0))` : `float(${name})`;
    return `  sum += ${value};`;
  });
  const source = `#version 450
layout(push_constant) uniform Frame {
  int tick;
  int frame;
  float width;
  float height;
  float rain;
  float wet;
  mat4 proj;
} inputs;
#define worldTime (inputs.tick)
#define frameCounter (inputs.frame)
#define viewWidth (inputs.width)
#define viewHeight (inputs.height)
#define aspectRatio (inputs.width / inputs.height)
#define rainStrength (inputs.rain)
#define wetness (inputs.wet)
#define gbufferProjection (inputs.proj)
${glsl}
layout(location=0) out vec4 outColor;
void main() {
  float sum = 0.0;
${uses.join('\n')}
  outColor = vec4(sum);
}
`;
  const bytes = glslToSpirv(tools.api, source, 'fragment', `${name}.frag`);
  assert.equal(new DataView(bytes.buffer, bytes.byteOffset).getUint32(0, true), 0x07230203);
  console.log(`${name}: ${items.length} declarations, ${definitions.length} uniform macros, shaderc ${bytes.length} bytes, ${unsupported.length} fallbacks`);
  return {glsl, unsupported};
}
const makeupOut = compile('makeup', makeup);
assert.match(makeupOut.glsl, /\bmod\(/);
assert.deepEqual(makeupOut.unsupported.map(e => [e.name, e.function, e.fallback]), [['ditherShift', 'random', '0.0']]);
assert.deepEqual(compile('makeup-aa-off', withoutAA).unsupported, []);
assert.deepEqual(compile('miniature', miniature).unsupported, []);
const syntheticOut = compile('synthetic', synthetic);
assert.match(syntheticOut.glsl, /\[2\]\[1\]/);
assert.deepEqual(syntheticOut.unsupported.map(e => [e.name, e.function]),
  [['jitter', 'random'], ['jitter2', 'random'], ['smoothed', 'smooth'], ['legacy', 'smooth'], ['gate', 'random']]);
console.log('PASS iris-expr');
