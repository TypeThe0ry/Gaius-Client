// Original Gaius code (MIT). Opt-in shader packs (GAIUS_SHADER2=1 builds). Pure functions shared by the Node tools
// and the page: translated ESSL 300 pack program -> Vulkan GLSL 450 on the vanilla terrain pipeline interface ->
// shaderc -> SPIR-V -> gaius-shaderxlat -> WGSL. `tools` = {api: shader toolchain API, xlat: {translate(spirv, texel, opts)}}.
(function (root) {
"use strict";
// Original Gaius code (MIT). Opt-in shader packs (GAIUS_SHADER2=1 builds):
// translated ESSL 300 pack program -> Vulkan GLSL 450 on the vanilla terrain pipeline interface -> shaderc -> SPIR-V
// -> gaius-shaderxlat -> WGSL. Runs in Node against a staged site directory (offline iteration) and, unchanged, in a page.

const MAT4_I = 'mat4(1.0)';
// Pack uniforms the vanilla terrain pipeline can supply (derived from its UBOs) or that get a fixed default for now.
const DERIVED = {
  gbufferModelView: 'ModelViewMat', gbufferModelViewInverse: 'inverse(ModelViewMat)',
  gbufferProjection: 'ProjMat', gbufferProjectionInverse: 'inverse(ProjMat)',
  iris_gbModelView: 'ModelViewMat', iris_gbModelViewProjection: '(ProjMat * ModelViewMat)',
  iris_gbProjection: 'ProjMat', iris_gbProjectionInverse: 'inverse(ProjMat)', iris_gbModelViewInverse: 'inverse(ModelViewMat)',
  timeAngle: 'fract(IRIS_CELESTIAL + 0.25)',
  iris_gbNormalMatrix: 'mat3(transpose(inverse(ModelViewMat)))',
  iris_TextureMatrix0: MAT4_I,
  iris_TextureMatrix1: 'vec4(0.00390625, 0.0, 0.0, 0.0), vec4(0.0, 0.00390625, 0.0, 0.0), vec4(0.0, 0.0, 1.0, 0.0), vec4(0.03125, 0.03125, 0.0, 1.0)',
  cameraPosition: '(vec3(iris_CameraBlockPos) + iris_CameraOffset)',
  viewWidth: 'iris_ScreenSize.x', viewHeight: 'iris_ScreenSize.y', aspectRatio: '(iris_ScreenSize.x / iris_ScreenSize.y)',
  fogColor: 'FogColor.rgb',
  // Time of day from the vanilla Globals.GameTime (fraction of a day); sun/moon directions follow the vanilla celestial angle.
  worldTime: 'int(iris_GameTime * 24000.0)',
  sunAngle: 'fract(IRIS_CELESTIAL + 0.25)',
  sunPosition: '(mat3(ModelViewMat) * vec3(-sin(IRIS_CELESTIAL * 6.2831853), cos(IRIS_CELESTIAL * 6.2831853), 0.0) * 100.0)',
  moonPosition: '(mat3(ModelViewMat) * vec3(sin(IRIS_CELESTIAL * 6.2831853), -cos(IRIS_CELESTIAL * 6.2831853), 0.0) * 100.0)',
  shadowLightPosition: '(mat3(ModelViewMat) * vec3(-sin(IRIS_CELESTIAL * 6.2831853), cos(IRIS_CELESTIAL * 6.2831853), 0.0) * (cos(IRIS_CELESTIAL * 6.2831853) >= 0.0 ? 100.0 : -100.0))',
};
const DEFAULTS = {
  rainStrength: '0.0', screenBrightness: '1.0', isEyeInWater: '0', heldItemId: '0', heldItemId2: '0',
  heldBlockLightValue: '0', entityId: '0', eyeBrightnessSmooth: 'ivec2(240, 240)', eyeBrightness: 'ivec2(240, 240)', entityColor: 'vec4(0.0)',
  near: '0.05', far: '160.0', frameTime: '0.016666', frameTimeCounter: '0.0', fogStart: '100000.0', fogEnd: '200000.0', skyColor: 'vec3(0.47, 0.65, 1.0)', frameTimeCounter: '0.0',
  shadowModelView: MAT4_I, shadowProjection: MAT4_I, shadowModelViewInverse: MAT4_I, shadowProjectionInverse: MAT4_I,
  frameCounter: '0', wetness: '0.0', blindness: '0.0', nightVision: '0.0', darknessFactor: '0.0',
  bedrockLevel: '-64.0', cloudHeight: '192.0', moonPhase: '0', renderStage: '0', isRightHanded: '1', endFlashIntensity: '0.0', heldBlockLightValue2: '0', relativeEyePosition: 'vec3(0.0)',
  gbufferPreviousModelView: 'ModelViewMat', gbufferPreviousProjection: 'ProjMat', previousCameraPosition: '(vec3(iris_CameraBlockPos) + iris_CameraOffset)',
};
const ZERO = {float: '0.0', int: '0', bool: 'false', vec2: 'vec2(0.0)', vec3: 'vec3(0.0)', vec4: 'vec4(0.0)', ivec2: 'ivec2(0)', ivec3: 'ivec3(0)', ivec4: 'ivec4(0)', mat3: 'mat3(1.0)', mat4: MAT4_I};

// Vanilla celestial angle (noon = 0) from the day fraction.
const CELESTIAL = '#define IRIS_CELESTIAL ((fract(iris_GameTime - 0.25) * 2.0 + (0.5 - cos(fract(iris_GameTime - 0.25) * 3.14159265) * 0.5)) / 3.0)';
const UBOS = `layout(std140, set = 0, binding = 1) uniform pkProjection { mat4 ProjMat; };
layout(std140, set = 0, binding = 2) uniform pkTerrainUniform { mat4 ModelViewMat; ivec2 TextureSize; };
layout(std140, set = 0, binding = 3) uniform pkFog { vec4 FogColor; float FogEnvironmentalStart; float FogEnvironmentalEnd; float FogRenderDistanceStart; float FogRenderDistanceEnd; float FogSkyEnd; float FogCloudsEnd; };
`;
const SAMPLERS = {lightmap: 4, gtexture: 5, texture: 5, tex: 5};
// Pack-owned textures live in an extra bind group (group 2): SPIR-V bindings 8..11 come out of shaderxlat as group 1 bindings 16..23.
// Shadow matrices come from the page (single source of truth with the shadow pass): std140 block pkShadow in group 2 binding 20.
const SHADOW_UBO = new Set(['shadowModelView', 'shadowProjection', 'shadowModelViewInverse', 'shadowProjectionInverse']);
const EXTRA_SAMPLERS = {shadowtex0: 8, shadowtex1: 9, shadowcolor0: 10, noisetex: 11};

// Iris uniforms the page supplies per frame through a real UBO (pkFrame, group 2 binding 21) instead of GLSL constants:
// constants let glslang fold expressions such as arr[isEyeInWater - 2] into compile errors. [name, type, default].
const FRAME_TABLE = [['rainStrength', 'float', 0], ['wetness', 'float', 0], ['isEyeInWater', 'int', 0], ['eyeBrightness', 'ivec2', [240, 240]],
  ['eyeBrightnessSmooth', 'ivec2', [240, 240]], ['frameTimeCounter', 'float', 0], ['frameTime', 'float', 0.016666], ['frameCounter', 'int', 0],
  ['screenBrightness', 'float', 1], ['near', 'float', 0.05], ['far', 'float', 160], ['skyColor', 'vec3', [0.47, 0.65, 1.0]], ['blindness', 'float', 0],
  ['nightVision', 'float', 0], ['darknessFactor', 'float', 0], ['fogStart', 'float', 100000], ['fogEnd', 'float', 200000],
  // Vanilla Globals members for pipelines that have no Globals UBO (sky, entities...): see profile programs.
  ['iris_CameraBlockPos', 'ivec3', [0, 0, 0]], ['iris_GlintAlpha', 'float', 1], ['iris_CameraOffset', 'vec3', [0, 0, 0]], ['iris_GameTime', 'float', 0.25],
  ['iris_ScreenSize', 'vec2', [1280, 720]], ['iris_MenuBlurRadius', 'int', 0], ['iris_UseRgss', 'int', 0],
  ['fogColor', 'vec3', [0.75, 0.85, 1.0]],
  // Globals.ScreenSize is the GUI-scaled size in vanilla; packs want the framebuffer size.
  ['viewWidth', 'float', 1280], ['viewHeight', 'float', 720], ['aspectRatio', 'float', 1.7778],
  // More Iris uniforms the page can compute (frameValues): position/time helpers.
  ['worldDay', 'int', 0], ['thunderStrength', 'float', 0], ['cameraPositionFract', 'vec3', [0, 0, 0]], ['cameraPositionInt', 'ivec3', [0, 0, 0]],
  ['previousCameraPositionFract', 'vec3', [0, 0, 0]], ['previousCameraPositionInt', 'ivec3', [0, 0, 0]], ['eyePosition', 'vec3', [0, 0, 0]],
  ['eyeAltitude', 'float', 64], ['atlasSize', 'ivec2', [1024, 1024]], ['alphaTestRef', 'float', 0.1], ['playerLookVector', 'vec3', [0, 0, 1]],
  ['velocity', 'vec3', [0, 0, 0]], ['darknessLightFactor', 'float', 0], ['heavyFog', 'float', 0]];
// Frame-table names only used by profile programs whose vanilla pipeline has no such UBO member (fogColor: no Fog block).
const AUX_ONLY = new Set(['fogColor']);
/** Global std140 layout of the pkFrame block: the table above followed by the pack's custom uniforms (bool stored as int). */
function frameLayout(customDefs) {
  const info = {float: [4, 4], int: [4, 4], uint: [4, 4], bool: [4, 4], vec2: [8, 8], ivec2: [8, 8], vec3: [16, 12], ivec3: [16, 12], vec4: [16, 16], ivec4: [16, 16]};
  let at = 0; const entries = [], byName = new Map();
  for (const [name, type, dflt, custom] of [...FRAME_TABLE, ...(customDefs || []).map(d => [d.name, info[d.type] ? d.type : 'float', 0, true])]) {
    if (byName.has(name)) continue;
    const [align, size] = info[type];
    at = Math.ceil(at / align) * align;
    const entry = {name, type, offset: at, default: dflt, custom: !!custom};
    entries.push(entry); byName.set(name, entry);
    at += size;
  }
  return {entries, byName, size: Math.max(16, Math.ceil(at / 16) * 16)};
}

function matchParen(s, open) { let d = 0; for (let i = open; i < s.length; i++) { if (s[i] === '(') d++; else if (s[i] === ')' && --d === 0) return i; } return -1; }

/** Replaces every call fn(args) whose first argument is `sampler` by a constant expression. */
function stubSampler(src, sampler, value) {
  const re = new RegExp(`\\b(texture|textureLod|texelFetch|textureProj|textureGrad|texture2D|shadow2D)\\s*\\(\\s*${sampler}\\s*,`, 'g');
  let m;
  while ((m = re.exec(src))) {
    const open = src.indexOf('(', m.index), close = matchParen(src, open);
    src = src.slice(0, m.index) + value + src.slice(close + 1);
    re.lastIndex = m.index;
  }
  return src;
}

function varyings(src, qualifier) {
  const out = [];
  for (const m of src.matchAll(new RegExp(`^\\s*(?:(flat|smooth|noperspective)\\s+)?${qualifier}\\s+(\\w+)\\s+([\\w, ]+?)\\s*;`, 'gm'))) {
    if (m[0].includes('layout')) continue;
    for (const name of m[3].split(',')) out.push({flat: m[1] === 'flat', type: m[2], name: name.trim()});
  }
  return out;
}


// WebGPU allows 16 inter-stage locations; packs such as MakeUp declare more. Float varyings are packed into vec4 slots
// (separately for flat and smooth interpolation); everything else keeps its own location.
const FLOATC = {float: 1, vec2: 2, vec3: 3, vec4: 4};
// Matrices take one location per column (the translator numbers varyings one per declaration, which overlaps for mat3 outputs).
const SPAN = {mat2: 2, mat3: 3, mat4: 4};
const spanOf = o => SPAN[o.type] || 1;
function planPack(outs, limit) {
  const total = outs.reduce((n, o) => n + spanOf(o), 0), loc = new Map();
  if (total <= limit) { let at = 0; for (const o of outs) { loc.set(o.name, at); at += spanOf(o); } return {bins: [], packed: new Set(), loc}; }
  const bins = [];
  for (const flat of [false, true]) {
    const members = outs.filter(o => FLOATC[o.type] && !!o.flat === flat).sort((a, b) => FLOATC[b.type] - FLOATC[a.type]);
    const mine = [];
    for (const o of members) {
      const c = FLOATC[o.type];
      let bin = mine.find(b => b.used + c <= 4);
      if (!bin) { bin = {flat, used: 0, members: []}; mine.push(bin); }
      bin.members.push({name: o.name, type: o.type, at: bin.used});
      bin.used += c;
    }
    bins.push(...mine);
  }
  const packed = new Set(bins.flatMap(b => b.members.map(m => m.name)));
  let next = 0;
  for (const b of bins) b.loc = next++;
  for (const o of outs) if (!packed.has(o.name)) { loc.set(o.name, next); next += spanOf(o); }
  if (next > 16) throw new Error('varyings do not fit in 16 locations even when packed: ' + next);
  return {bins, packed, loc};
}
const SWIZ = ['x', 'y', 'z', 'w'];
const swiz = (at, c) => SWIZ.slice(at, at + c).join('');

function wrapMain(s, before, after) {
  return s.replace(/\bvoid\s+main\s*\(\s*(?:void\s*)?\)/, 'void pk_main()') + `\nvoid main() {\n${before}  pk_main();\n${after}}\n`;
}

/** ESSL 300 -> Vulkan GLSL 450 portability: reserved/builtin names, and builtins naga cannot write (modf, isnan, isinf). */
function portabilityFixes(s) {
  // The translator defines its own textureGather(sampler2D...) overloads; Vulkan GLSL has the builtin (different precision qualifiers).
  if (/\bvec4\s+textureGather\s*\(\s*(?:highp\s+)?sampler2D/.test(s)) s = s.replace(/\btextureGather\s*\(/g, 'pk_textureGather(');
  s = s.replace(/\bgl_VertexID\b/g, 'gl_VertexIndex').replace(/\bgl_InstanceID\b/g, 'gl_InstanceIndex');
  // sampler2DShadow (comparison sampling) is not translatable by shaderxlat: sample the depth map as a plain sampler and compare here.
  if (/\bsampler2DShadow\b/.test(s)) {
    const names = new Set([...s.matchAll(/\bsampler2DShadow\s+(\w+)/g)].map(m => m[1]));
    s = s.replace(/\bsampler2DShadow\b/g, 'sampler2D');
    for (const n of names) s = s.replace(new RegExp('\\b(?:texture|texture2D|shadow2D|textureLod)\\s*\\(\\s*' + n + '\\s*,', 'g'), 'pk_shadowCmp(' + n + ',');
    s = s.replace(/^(#version[^\n]*\n)/, '$1float pk_shadowCmp(sampler2D s, vec3 c) { return c.z <= texture(s, c.xy).x ? 1.0 : 0.0; }\n');
  }
  // Names that are reserved or already builtin in Vulkan GLSL 450 but free in ESSL 300 (user-defined fma(), a variable called sampler).
  if (/\b(?:float|vec[234])\s+fma\s*\(/.test(s)) s = s.replace(/\bfma\s*\(/g, 'pk_fma(');
  s = s.replace(/\bsampler\b(?!\w)/g, 'pk_sampler');
  // naga cannot write modf (SPIR-V ModfStruct): same result from trunc.
  if (/\bmodf\s*\(/.test(s)) {
    s = s.replace(/\bmodf\s*\(/g, 'pk_modf(');
    const fn = ['float', 'vec2', 'vec3', 'vec4'].map(t => `${t} pk_modf(${t} x, out ${t} i) { i = trunc(x); return x - i; }\n`).join('');
    s = s.replace(/^(#version[^\n]*\n)/, '$1' + fn);
  }
  // naga cannot write isnan/isinf: equivalent comparisons through overloaded helpers.
  if (/\b(isnan|isinf)\s*\(/.test(s)) {
    s = s.replace(/\bisnan\s*\(/g, 'pk_isnan(').replace(/\bisinf\s*\(/g, 'pk_isinf(');
    const fn = ['float', 'vec2', 'vec3', 'vec4'].map((t, i) => {
      const b = i ? 'bvec' + (i + 1) : 'bool';
      return `${b} pk_isnan(${t} x) { return ${i ? 'notEqual(x, x)' : 'x != x'}; }\n${b} pk_isinf(${t} x) { return ${i ? `greaterThan(abs(x), ${t}(3.4e38))` : 'abs(x) > 3.4e38'}; }\n`;
    }).join('');
    s = s.replace(/^(#version[^\n]*\n)/, '$1' + fn);
  }
  return s;
}

/**
 * Interface of a vanilla pipeline read from its translated WGSL (vertex + fragment text): group 0/1 resources by binding and the vertex inputs.
 * Used to build the per-pipeline profile for sky/cloud/entity pack programs (see out/shader2/AUX-PROGRAMS-DESIGN.md).
 */
function parseVanillaProfile(vertexWgsl, fragmentWgsl) {
  const res = [];
  for (const text of [vertexWgsl, fragmentWgsl]) {
    for (const m of text.matchAll(/@group\((\d+)\)\s*@binding\((\d+)\)\s*var(?:<(\w+)>)?\s+(\w+)\s*:\s*([^;]+);/g)) {
      const at = {group: +m[1], binding: +m[2], space: m[3] || 'handle', name: m[4], type: m[5].trim()};
      if (!res.some(r => r.group === at.group && r.binding === at.binding)) res.push(at);
    }
  }
  const structs = {};
  for (const text of [vertexWgsl, fragmentWgsl]) for (const m of text.matchAll(/struct\s+(\w+)\s*\{([^}]*)\}/g)) structs[m[1]] = [...m[2].matchAll(/(\w+)\s*:\s*([^,\n]+)/g)].map(x => ({name: x[1], type: x[2].trim()}));
  const entry = /@vertex\s+fn\s+main\s*\(([\s\S]*?)\)\s*->/.exec(vertexWgsl);
  const inputs = entry ? [...entry[1].matchAll(/@location\((\d+)\)\s*(\w+)\s*:\s*([\w<>]+)/g)].map(m => ({location: +m[1], name: m[2], type: m[3]})) : [];
  return {resources: res.sort((a, b) => a.group - b.group || a.binding - b.binding), structs, inputs};
}

const WGSL_GLSL = {'mat4x4<f32>': 'mat4', 'vec4<f32>': 'vec4', 'vec3<f32>': 'vec3', 'vec2<f32>': 'vec2', 'f32': 'float', 'i32': 'int', 'u32': 'uint', 'vec3<i32>': 'ivec3', 'vec2<i32>': 'ivec2', 'vec4<i32>': 'ivec4'};
const ATTR_DEFAULT = {Color: 'vec4(1.0)', UV0: 'vec2(0.0)', UV1: 'ivec2(0)', UV2: 'ivec2(240, 240)', UV2i: 'ivec2(240, 240)', Normal: 'vec3(0.0, 1.0, 0.0)', ChunkPosition: 'ivec3(0)', ChunkVisibility: '1.0'};
const GLOBALS_MEMBERS = ['iris_CameraBlockPos', 'iris_GlintAlpha', 'iris_CameraOffset', 'iris_GameTime', 'iris_ScreenSize', 'iris_MenuBlurRadius', 'iris_UseRgss'];

/** GLSL uniform blocks matching a vanilla pipeline's group 0 (profile from parseVanillaProfile): same bindings, member names as vanilla. */
function profileBlocks(profile) {
  const out = [];
  for (const r of profile.resources) {
    if (r.group !== 0 || r.space !== 'uniform' || !profile.structs[r.type]) continue;
    const members = profile.structs[r.type].map(m => (WGSL_GLSL[m.type] || m.type) + ' ' + m.name + ';').join(' ');
    out.push(`layout(std140, set = 0, binding = ${r.binding}) uniform pk${r.type} { ${members} };`);
  }
  return out.join('\n') + '\n';
}

/** Vertex attributes of the pack program mapped onto the vanilla pipeline's inputs; attributes it does not feed become constants. */
function remapAttributes(s, profile) {
  const byName = new Map();
  for (const i of profile.inputs) byName.set(i.name.replace(/_$/, ''), i);
  return s.replace(/^layout\(location = (\d+)\) in (\w+) (\w+);/gm, (line, loc, type, name) => {
    const base = name.replace(/^iris_/, '').replace(/^UV2i$/, 'UV2');
    const hit = byName.get(base);
    if (hit) return `layout(location = ${hit.location}) in ${type} ${name};`;
    const dflt = ATTR_DEFAULT[base] || ATTR_DEFAULT[name.replace(/^iris_/, '')];
    return `const ${type} ${name} = ${dflt ? type + '(' + dflt.replace(/^\w+\((.*)\)$/, '$1') + ')' : type + '(0)'};`;
  });
}

/** Same profile shape from a vanilla (preprocessed) GLSL pair: the WebGL2 path has no WGSL to parse. Samplers: name -> texture unit by SamplerN. */
function profileFromGlsl(vertexGlsl, fragmentGlsl) {
  const structs = {}, resources = [], inputs = [], samplers = {};
  let binding = 0;
  for (const text of [vertexGlsl, fragmentGlsl]) {
    for (const m of text.matchAll(/layout\s*\(\s*std140\s*\)\s*uniform\s+(\w+)\s*\{([^}]*)\}/g)) {
      if (structs[m[1]]) continue;
      structs[m[1]] = [...m[2].matchAll(/(\w+)\s+(\w+)\s*;/g)].map(x => ({type: x[1], name: x[2]}));
      resources.push({group: 0, binding: binding++, space: 'uniform', name: m[1], type: m[1]});
    }
    for (const m of text.matchAll(/uniform\s+(?:\w+\s+)?sampler2D\s+Sampler(\d+)\s*;/g)) samplers['Sampler' + m[1]] = +m[1];
  }
  for (const m of vertexGlsl.matchAll(/layout\s*\(\s*location\s*=\s*(\d+)\s*\)\s*in\s+(\w+)\s+(\w+)\s*;/g)) inputs.push({location: +m[1], type: m[2], name: m[3]});
  return {resources, structs, inputs, samplers};
}

/** struct NAME { type member; ... }; definitions of a GLSL source (scalar/vector members only) by name. */
function structDefs(src) {
  const defs = new Map();
  for (const m of src.matchAll(/\bstruct\s+(\w+)\s*\{([^}]*)\}\s*;/g)) {
    const members = [...m[2].matchAll(/(?:highp\s+|mediump\s+|lowp\s+)?(\w+)\s+(\w+)\s*;/g)].map(x => ({type: x[1], name: x[2]}));
    if (members.length && members.every(x => /^(float|int|uint|bool|[ib]?vec[234]|uvec[234])$/.test(x.type))) defs.set(m[1], members);
  }
  return defs;
}

/** Struct and bool varyings -> per-member / int varyings (for the fullscreen compiler, which has no WGSL type for them). */
function flattenVaryings(src, stage) {
  const vertex = stage === 'vertex', dir = vertex ? 'out' : 'in', structs = structDefs(src), list = [];
  const q = '((?:flat|smooth|noperspective)\\s+)?';
  if (structs.size) src = src.replace(new RegExp('^(\\s*)' + q + dir + '\\s+(' + [...structs.keys()].join('|') + ')\\s+(\\w+)\\s*;', 'gm'), (line, ws, qual, type, name) => {
    list.push({kind: 'struct', name, members: structs.get(type)});
    return `${ws}${type} ${name};\n` + structs.get(type).map(m => `${ws}${qual || 'flat '}${dir} ${m.type} pk_${name}_${m.name};`).join('\n');
  });
  src = src.replace(new RegExp('^(\\s*)' + q + dir + '\\s+bool\\s+(\\w+)\\s*;', 'gm'), (line, ws, qual, name) => { list.push({kind: 'bool', name}); return `${ws}bool ${name};\n${ws}flat ${dir} int pk_b_${name};`; });
  if (!list.length) return src;
  const lines = list.flatMap(o => o.kind === 'bool'
    ? [vertex ? `  pk_b_${o.name} = ${o.name} ? 1 : 0;` : `  ${o.name} = pk_b_${o.name} != 0;`]
    : o.members.map(m => vertex ? `  pk_${o.name}_${m.name} = ${o.name}.${m.name};` : `  ${o.name}.${m.name} = pk_${o.name}_${m.name};`));
  const inner = vertex ? 'pk_main_fv' : 'pk_main_ff';
  return src.replace(/\bvoid\s+main\s*\(\s*(?:void\s*)?\)/, `void ${inner}()`) + (vertex ? `\nvoid main() {\n  ${inner}();\n${lines.join('\n')}\n}\n` : `\nvoid main() {\n${lines.join('\n')}\n  ${inner}();\n}\n`);
}

/**
 * Tint rejects expressions nested deeper than 127 levels (naga inlines long single-use operator chains). Hoist the
 * deep parenthesised sub-expressions of plain statements into `let` bindings (pure expressions: order is preserved).
 */
// Tint rejects statement nesting beyond 127: naga prints long `if/else if` ladders (block-id switches) as `else { let ..; if (..) {..} else {..} }`.
// Ladders of at least `minSteps` steps become sequential `if (!done)` blocks (same semantics: conditions are evaluated in order, only until one matches).
function flattenElseLadders(wgsl, minSteps = 24, {phiTails = false} = {}) {
  const matchBrace = (t, open) => { let d = 0; for (let i = open; i < t.length; i++) { const c = t[i]; if (c === '{') d++; else if (c === '}' && --d === 0) return i; } return -1; };
  const matchParen = (t, open) => { let d = 0; for (let i = open; i < t.length; i++) { const c = t[i]; if (c === '(') d++; else if (c === ')' && --d === 0) return i; } return -1; };
  const parseIf = (t, pos) => { // pos at "if"
    const po = t.indexOf('(', pos), pc = matchParen(t, po);
    if (pc < 0) return null;
    const to = t.indexOf('{', pc), tc = matchBrace(t, to);
    if (to < 0 || tc < 0 || t.slice(pc + 1, to).trim()) return null;
    const rest = /^\s*else\s*\{/.exec(t.slice(tc + 1));
    if (!rest) return {cond: t.slice(po + 1, pc), then: t.slice(to + 1, tc), end: tc + 1, els: null};
    const eo = tc + 1 + rest[0].length - 1, ec = matchBrace(t, eo);
    if (ec < 0) return null;
    return {cond: t.slice(po + 1, pc), then: t.slice(to + 1, tc), end: ec + 1, els: t.slice(eo + 1, ec)};
  };
  const pure = /^\s*let\s+\w+\s*=\s*(?:\(\*\w+\)|[\w.]+(?:\[[^\]\n]+\])?)\s*;\s*$/;
  // Naga can copy the selected value through a chain of function-local SPIR-V phi variables.
  const phiCopy = /^\s*let\s+(_e\d+)\s*=\s*phi_\d+_\s*;\s*phi_\d+_\s*=\s*\1\s*;\s*$/;
  let text = wgsl;
  for (let pass = 0; pass < 6; pass++) {
    let changed = false, out = '', at = 0, counter = 0;
    const re = /^([ \t]*)if \(/gm;
    for (let m; (m = re.exec(text));) {
      if (m.index < at) continue;
      const start = m.index + m[1].length;
      const first = parseIf(text, start);
      if (!first || !first.els) continue;
      const steps = [{pre: [], cond: first.cond, then: first.then}];
      let cur = first, final = null;
      for (;;) {
        const lines = cur.els.split('\n'), pre = [];
        let i = 0;
        while (i < lines.length && (!lines[i].trim() || pure.test(lines[i]))) { if (lines[i].trim()) pre.push(lines[i]); i++; }
        const body = lines.slice(i).join('\n'), lead = /^[ \t]*if \(/.exec(body);
        const inner = lead && parseIf(body, lead[0].length - 3);
        const tail = inner ? body.slice(inner.end).trim() : '';
        if (inner && (!tail || (phiTails && phiCopy.test(tail)))) {
          steps.push({pre, cond: inner.cond, then: inner.then, tail});
          if (!inner.els) break;
          cur = inner;
          continue;
        }
        final = cur.els; break;
      }
      if (steps.length < minSteps) continue;
      const flag = 'pk_done_' + (counter++ + pass * 1000), ind = m[1], at4 = ind + '    ';
      let gen;
      if (steps.some(st => st.tail)) {
        if (steps.some(st => st.pre.length)) continue;
        const chosen = flag.replace('pk_done_', 'pk_branch_');
        // The sentinel represents no match. Once a condition wins, skip subsequent conditions.
        const none = `${chosen} == ${steps.length}u`;
        gen = `${ind}var ${chosen} = ${steps.length}u;\n`;
        for (const [k, st] of steps.entries()) {
          gen += `${ind}if (${none} && (${st.cond})) {\n${at4}${chosen} = ${k}u;${st.then}}\n`;
        }
        if (final !== null) gen += `${ind}if (${none}) {${final}}\n`;
        // Walk out of the original else blocks in reverse order. The tail at k belongs to
        // the else of k-1, so it runs if the first match was at k or deeper (or absent).
        for (let k = steps.length - 1; k > 0; k--) {
          const {tail} = steps[k];
          if (tail) gen += `${ind}if (${chosen} >= ${k}u) {\n${at4}${tail.replace(/\s*\n\s*/g, '\n' + at4)}\n${ind}}\n`;
        }
      } else {
        gen = `${ind}var ${flag}: bool = false;\n`;
        steps.forEach((st, k) => {
          if (k) gen += st.pre.map(l => ind + l.trim()).join('\n') + (st.pre.length ? '\n' : '');
          gen += `${ind}if (${k ? '!' + flag + ' && ' : ''}(${st.cond})) {\n${at4}${flag} = true;${st.then}}\n`;
        });
        if (final !== null) gen += `${ind}if (!${flag}) {${final}}\n`;
      }
      out += text.slice(at, m.index) + gen.replace(/\n$/, '');
      at = first.end;
      changed = true;
    }
    if (!changed) break;
    text = out + text.slice(at);
  }
  return text;
}

function splitDeepExpressions(wgsl, limit = 90) {
  const depthOf = line => { let d = 0, m = 0; for (const ch of line) { if (ch === '(') { d++; if (d > m) m = d; } else if (ch === ')') d--; } return m; };
  const lines = wgsl.split('\n'), out = [];
  let counter = 0;
  for (const original of lines) {
    if (original.length < 400 || /^\s*(\}\s*else|while|for|loop|continuing|break\s+if|switch|case|default)\b/.test(original) || depthOf(original) <= limit) { out.push(original); continue; }
    const indent = /^\s*/.exec(original)[0], hoisted = [];
    let line = original;
    for (let guard = 0; guard < 2000 && depthOf(line) > limit; guard++) {
      // Closing order: the first balanced group whose own nesting height reaches 60 is hoisted into a let.
      const stack = [];
      let target = null;
      for (let k = 0; k < line.length && !target; k++) {
        const ch = line[k];
        if (ch === '(') stack.push({start: k, h: 0});
        else if (ch === ')') {
          const frame = stack.pop(), h = frame.h + 1;
          if (stack.length) stack[stack.length - 1].h = Math.max(stack[stack.length - 1].h, h);
          if (h >= 60) target = [frame.start, k];
        }
      }
      if (!target) break;
      const name = `pk_deep_${counter++}`;
      hoisted.push(`${indent}let ${name} = ${line.slice(target[0], target[1] + 1)};`);
      line = line.slice(0, target[0]) + name + line.slice(target[1] + 1);
    }
    out.push(...hoisted, line);
  }
  return out.join('\n');
}

function toVulkan(essl, stage, ctx) {
  const SM = ctx.samplerMap || SAMPLERS;
  let s = essl.replace(/^#version 300 es/m, '#version 450').replace(/^\s*precision\s[^;]*;\s*$/gm, '');
  // iris_Globals -> vanilla Globals slot
  if (ctx.profile) {
    // No Globals UBO in this pipeline: those members come from the page-owned pkFrame block.
    s = s.replace(/layout\(std140\)\s*uniform iris_Globals\s*\{[^}]*\};?/, '');
    if (ctx.frameLayout) { ctx.frameUsed = ctx.frameUsed || new Map(); for (const n of GLOBALS_MEMBERS) { const fe = ctx.frameLayout.byName.get(n); if (fe) ctx.frameUsed.set(n, {fe, type: fe.type}); } }
  } else s = s.replace(/layout\(std140\)\s*uniform iris_Globals\s*\{/, 'layout(std140, set = 0, binding = 0) uniform pkGlobals {');
  if (ctx.glMode) s = s.replace(/layout\(std140\)\s*uniform iris_ChunkSection\s*\{/, 'layout(std140, set = 0, binding = 9) uniform iris_ChunkSection {'); // WebGL2: per-section UBO, bound by the game
  else s = s.replace(/^\s*layout\(std140\)\s*uniform iris_ChunkSection\s*\{[^}]*\};?/m, '');
  // block id table: no extra texture binding in the vanilla layout; embed a constant table
  const table = ctx.blockIds || [];
  const fn = `float iris_blockId() { int i = ((iris_UV2i.x >> 11) & 31) | (((iris_UV2i.y >> 8) & 255) << 5);
  if (i == 0 || i >= ${table.length + 1}) { return -1.0; }
  return IRIS_IDS[i - 1]; }`;
  const decl = table.length ? `const float IRIS_IDS[${table.length}] = float[${table.length}](${table.map(v => Number(v).toFixed(1)).join(', ')});\n` : 'const float IRIS_IDS[1] = float[1](-1.0);\n';
  s = s.replace(/uniform highp sampler2D iris_BlockIdTable;\n/, '');
  s = s.replace(/float iris_blockId\(\) \{[\s\S]*?return float\(b\.r \| \(b\.g << 8\) \| \(b\.b << 16\)\); \}/, decl + fn);
  // loose uniforms
  const consts = [];
  const declared = new Set();
  s = s.replace(/^[ \t]*uniform\s+(?:highp\s+|mediump\s+|lowp\s+)?(\w+)\s+([\w\s,]+?);[ \t]*$/gm, (line, type, names) => {
    if (/sampler/.test(type)) {
      const out = [];
      for (const n of names.split(',').map(x => x.trim())) {
        if (SM[n] !== undefined) out.push(`layout(set = 0, binding = ${SM[n]}) uniform ${type} ${n};`);
        else if (ctx.extraSamplers && EXTRA_SAMPLERS[n] !== undefined) { (ctx.extras = ctx.extras || new Map()).set(n, {name: n, index: EXTRA_SAMPLERS[n] - 8, shadow: false}); out.push(`layout(set = 0, binding = ${EXTRA_SAMPLERS[n]}) uniform ${type} ${n};`); }
        else if (ctx.extraSamplers && /^sampler2D$/.test(type) && (essl.match(new RegExp('\\b' + n + '\\b', 'g')) || []).length > 1 && (ctx.nextExtra = ctx.nextExtra || 12) <= 21) {
          // Samplers the pack passes to functions (colortexN, depthtexN...) cannot be stubbed call by call: bind a fallback texture.
          const slot = ctx.nextExtra++;
          (ctx.extras = ctx.extras || new Map()).set(n, {name: n, index: slot - 8, shadow: false});
          out.push(`layout(set = 0, binding = ${slot}) uniform ${type} ${n};`);
        }
        else { ctx.stubbed.add(n); }
      }
      return out.join('\n');
    }
    for (const n of names.split(',').map(x => x.trim())) {
      declared.add(n);
      if (ctx.extraSamplers && SHADOW_UBO.has(n)) { ctx.shadowUbo = true; continue; }
      let fe = ctx.frameLayout && ctx.frameLayout.byName.get(n);
      if (fe && AUX_ONLY.has(n) && !(ctx.profile && !ctx.profile.resources.some(r => ctx.profile.structs[r.type] && ctx.profile.structs[r.type].some(m => m.name === 'FogColor')))) fe = null;
      if (fe && (fe.type === type || (fe.type === 'int' && type === 'bool'))) { (ctx.frameUsed = ctx.frameUsed || new Map()).set(n, {fe, type}); ctx.derived.add(n); continue; }
      if (ctx.custom && ctx.custom.names.has(n)) { ctx.derived.add(n); continue; } // defined by the custom-uniform macros below
      const value = DERIVED[n] ?? DEFAULTS[n] ?? ZERO[type];
      if (DERIVED[n] === undefined && DEFAULTS[n] === undefined) ctx.defaulted.add(n); else ctx.derived.add(n);
      // Values derived from UBO members cannot be GLSL constants; use macros for them and constants otherwise.
      // Values built from UBO members (derived, or defaults such as the previous-frame matrices) cannot be GLSL constants.
      if (DERIVED[n] !== undefined || /ModelViewMat|ProjMat|iris_|FogColor/.test(value)) consts.push(`#define ${n} (${type}(${value}))`);
      else consts.push(`const ${type} ${n} = ${type}(${value});`);
    }
    return '';
  });
  for (const n of ctx.stubbed) s = stubSampler(s, n, 'vec4(1.0)');
  s = s.replace(/\bgl_VertexID\b/g, 'gl_VertexIndex').replace(/\bgl_InstanceID\b/g, 'gl_InstanceIndex');
  s = portabilityFixes(s);
  // Vulkan GLSL has no precision; mixed highp/mediump overloads of one function are rejected by glslang.
  s = s.replace(/\b(?:highp|mediump|lowp)\s+/g, '');
  // stage specifics
  if (stage === 'vertex') {
    if (ctx.profile) { s = s.replace(/^(#version[^\n]*\n)/, `$1${profileBlocks(ctx.profile)}`); s = remapAttributes(s, ctx.profile); }
    else s = s.replace(/(layout\(std140, set = 0, binding = 0\) uniform pkGlobals \{[^}]*\};)/, `$1\n${UBOS}`);
    // The translator's own `layout(location = N) out` numbers ignore matrix spans: renumber every varying here.
    s = s.replace(/^(\s*)layout\s*\(\s*location\s*=\s*\d+\s*\)\s*((?:flat|smooth|noperspective)\s+)?out\s+/gm, '$1$2out ');
    // WGSL entry points cannot carry matrices: ship matrix varyings as columns and rebuild them in the fragment stage.
    const matOut = [];
    s = s.replace(/^(\s*)((?:flat|smooth|noperspective)\s+)?out\s+(mat[234](?:x[234])?)\s+(\w+)\s*;/gm, (line, ws, q, type, name) => {
      const n = +type[3], rows = type.length > 4 ? +type[5] : n; matOut.push({name, type, n, rows, q: q || ''});
      return `${ws}${type} ${name};\n` + Array.from({length: n}, (_, k) => `${ws}${q || ''}out vec${rows} pk_${name}_${k};`).join('\n');
    });
    ctx.matVaryings = matOut;
    // bool varyings are not allowed either: ship them as flat ints.
    // Struct varyings are flattened to one varying per member.
    const structs = structDefs(s), structOut = [];
    if (structs.size) s = s.replace(new RegExp('^(\\s*)((?:flat|smooth|noperspective)\\s+)?out\\s+(' + [...structs.keys()].join('|') + ')\\s+(\\w+)\\s*;', 'gm'), (line, ws, q, type, name) => {
      structOut.push({name, members: structs.get(type)});
      return `${ws}${type} ${name};\n` + structs.get(type).map(m => `${ws}${q || 'flat '}out ${m.type} pk_${name}_${m.name};`).join('\n');
    });
    const boolOut = [];
    s = s.replace(/^(\s*)(?:(?:flat|smooth|noperspective)\s+)?out\s+bool\s+(\w+)\s*;/gm, (line, ws, name) => { boolOut.push(name); return `${ws}bool ${name};\n${ws}flat out int pk_b_${name};`; });
    if (matOut.length || boolOut.length || structOut.length) {
      const assigns = [...structOut.flatMap(o => o.members.map(m => `  pk_${o.name}_${m.name} = ${o.name}.${m.name};`)), ...matOut.flatMap(m => Array.from({length: m.n}, (_, k) => `  pk_${m.name}_${k} = ${m.name}[${k}];`)), ...boolOut.map(n => `  pk_b_${n} = ${n} ? 1 : 0;`)];
      s = s.replace(/\bvoid\s+main\s*\(\s*(?:void\s*)?\)/, 'void pk_main_m()') + `\nvoid main() {\n  pk_main_m();\n${assigns.join('\n')}\n}\n`;
    }
    const outs = varyings(s, 'out');
    ctx.outs = outs;
    const plan = planPack(outs, 14);
    ctx.plan = plan;
    s = s.replace(/^(\s*)(?:(flat|smooth|noperspective)\s+)?out\s+(\w+)\s+([\w, ]+?)\s*;/gm, (line, ws, q, type, names) => {
      if (line.includes('layout')) return line;
      return names.split(',').map(n => {
        n = n.trim();
        if (plan && plan.packed.has(n)) return `${ws}${type} ${n};`;
        const at = plan.loc.get(n);
        return `${ws}layout(location = ${at}) ${q ? q + ' ' : ''}out ${type} ${n};`;
      }).join('\n');
    });
    if (plan && plan.bins.length) {
      const decl = plan.bins.map((b, i) => `layout(location = ${b.loc}) ${b.flat ? 'flat ' : ''}out vec4 pk_${i};`).join('\n') + '\n';
      const after = plan.bins.map((b, i) => {
        const parts = []; let used = 0;
        for (const m of b.members) { parts.push(m.name); used += FLOATC[m.type]; }
        while (used < 4) { parts.push('0.0'); used++; }
        return `  pk_${i} = vec4(${parts.join(', ')});\n`;
      }).join('');
      s = s.replace(/^(#version[^\n]*\n)/, `$1${decl}`);
      s = wrapMain(s, '', after);
    }
  } else {
    if (ctx.fragSlots) {
      // MRT: FragDataK goes to the attachment slot of its DRAWBUFFERS entry; outputs without a slot become locals.
      s = s.replace(/^[ \t]*layout\s*\(\s*location\s*=\s*(\d+)\s*\)\s*out\s+(\w+)\s+(\w+)\s*;/gm, (line, k, type, n) =>
        ctx.fragSlots[+k] === undefined ? `${type} ${n};` : `layout(location = ${ctx.fragSlots[+k]}) out ${type} ${n};`);
    } else {
      s = s.replace(/^[ \t]*layout\s*\(\s*location\s*=\s*(\d+)\s*\)\s*out\s+(\w+)\s+(\w+)\s*;/gm, (line, k, type, n) => k === '0' ? line : `${type} ${n};`);
    }
    if (ctx.profile) s = s.replace(/^(#version[^\n]*\n)/, `$1${profileBlocks(ctx.profile)}`);
    else s = s.replace(/^(#version[^\n]*\n)/, `$1layout(std140, set = 0, binding = 0) uniform pkGlobals { ivec3 iris_CameraBlockPos; float iris_GlintAlpha; vec3 iris_CameraOffset; float iris_GameTime; vec2 iris_ScreenSize; int iris_MenuBlurRadius; int iris_UseRgss; };\n${UBOS}`);
    // Render targets are RGBA: widen float/vec2/vec3 color outputs (locals keep the pack's type, the wrapper pads).
    const widen = [];
    s = s.replace(/^[ \t]*layout\s*\(\s*location\s*=\s*(\d+)\s*\)\s*out\s+(float|vec2|vec3)\s+(\w+)\s*;/gm, (line, k, type, n) => { widen.push({k, type, n}); return `${type} ${n};\nlayout(location = ${k}) out vec4 pk_out_${k};`; });
    if (widen.length) {
      const pad = {float: n => `vec4(${n}, 0.0, 0.0, 1.0)`, vec2: n => `vec4(${n}, 0.0, 1.0)`, vec3: n => `vec4(${n}, 1.0)`};
      s = s.replace(/\bvoid\s+main\s*\(\s*(?:void\s*)?\)/, 'void pk_main_w()') + `\nvoid main() {\n  pk_main_w();\n${widen.map(w => `  pk_out_${w.k} = ${pad[w.type](w.n)};`).join('\n')}\n}\n`;
    }
    const plan = ctx.plan;
    s = s.replace(/^(\s*)layout\s*\(\s*location\s*=\s*\d+\s*\)\s*((?:flat|smooth|noperspective)\s+)?in\s+/gm, '$1$2in ');
    const matIn = [];
    s = s.replace(/^(\s*)((?:flat|smooth|noperspective)\s+)?in\s+(mat[234](?:x[234])?)\s+(\w+)\s*;/gm, (line, ws, q, type, name) => {
      const n = +type[3], rows = type.length > 4 ? +type[5] : n; matIn.push({name, n, type});
      return `${ws}${type} ${name};\n` + Array.from({length: n}, (_, k) => `${ws}${q || ''}in vec${rows} pk_${name}_${k};`).join('\n');
    });
    const structsF = structDefs(s), structIn = [];
    if (structsF.size) s = s.replace(new RegExp('^(\\s*)((?:flat|smooth|noperspective)\\s+)?in\\s+(' + [...structsF.keys()].join('|') + ')\\s+(\\w+)\\s*;', 'gm'), (line, ws, q, type, name) => {
      structIn.push({name, members: structsF.get(type)});
      return `${ws}${type} ${name};\n` + structsF.get(type).map(m => `${ws}${q || 'flat '}in ${m.type} pk_${name}_${m.name};`).join('\n');
    });
    const boolIn = [];
    s = s.replace(/^(\s*)(?:(?:flat|smooth|noperspective)\s+)?in\s+bool\s+(\w+)\s*;/gm, (line, ws, name) => { boolIn.push(name); return `${ws}bool ${name};\n${ws}flat in int pk_b_${name};`; });
    if (matIn.length || boolIn.length || structIn.length) {
      const pre = [...structIn.flatMap(o => o.members.map(m => `  ${o.name}.${m.name} = pk_${o.name}_${m.name};`)), ...matIn.map(m => `  ${m.name} = ${m.type}(${Array.from({length: m.n}, (_, k) => `pk_${m.name}_${k}`).join(', ')});`), ...boolIn.map(n => `  ${n} = pk_b_${n} != 0;`)];
      s = s.replace(/\bvoid\s+main\s*\(\s*(?:void\s*)?\)/, 'void pk_main_mf()') + `\nvoid main() {\n${pre.join('\n')}\n  pk_main_mf();\n}\n`;
    }
    s = s.replace(/^(\s*)(?:(flat|smooth|noperspective)\s+)?in\s+(\w+)\s+([\w, ]+?)\s*;/gm, (line, ws, q, type, names) => {
      if (line.includes('layout')) return line;
      return names.split(',').map(n => {
        n = n.trim();
        if (plan && plan.packed.has(n)) return `${ws}${type} ${n};`;
        const at = plan.loc.get(n);
        return at === undefined || at < 0 ? `${ws}${type} ${n};` : `${ws}layout(location = ${at}) ${q ? q + ' ' : ''}in ${type} ${n};`;
      }).join('\n');
    });
    if (plan && plan.bins.length) {
      const decl = plan.bins.map((b, i) => `layout(location = ${b.loc}) ${b.flat ? 'flat ' : ''}in vec4 pk_${i};`).join('\n') + '\n';
      const before = plan.bins.flatMap((b, i) => b.members.map(m => `  ${m.name} = pk_${i}.${swiz(m.at, FLOATC[m.type])};\n`)).join('');
      s = s.replace(/^(#version[^\n]*\n)/, `$1${decl}`);
      s = wrapMain(s, before, '');
    }
  }
  if (stage === 'fragment' && ctx.debugExpr) {
    // Replace the last assignment to FragData0 in the pack's main (diagnostics only).
    const all = [...s.matchAll(/iris_FragData0\s*=\s*[^;]+;/g)];
    const last = all[all.length - 1];
    if (last) s = s.slice(0, last.index) + `iris_FragData0 = ${ctx.debugExpr};` + s.slice(last.index + last[0].length);
    else { // packs that name their own output (Mellow: `out vec4 Color`): append the assignment at the end of main
      const out = /layout\s*\(\s*location\s*=\s*0\s*\)\s*out\s+vec4\s+(\w+)\s*;/.exec(s);
      const mainAt = s.search(/\bvoid\s+main\s*\(\s*(?:void\s*)?\)\s*\{/);
      const end = s.lastIndexOf('}');
      if (out && mainAt >= 0 && end > mainAt) s = s.slice(0, end) + `${out[1]} = ${ctx.debugExpr};\n` + s.slice(end);
    }
  }
  if (stage === 'fragment' && ctx.debug) {
    const dbg = {red: 'vec4(1.0, 0.0, 0.0, 1.0)', tex: 'vec4(texture(gtexture, texUV).rgb, 1.0)', fog: 'vec4(vec3(fogMix), 1.0)', light: 'vec4(lightUV, 0.0, 1.0)', col: 'vec4(color.rgb, 1.0)', ambient: 'vec4(getAmbientColor(lightUV.t, sunHeight).rgb, 1.0)'}[ctx.debug];
    s = s.replace('iris_FragData0 = albedo;', `iris_FragData0 = ${dbg};`);
    if (ctx.debug === 'red') s = s.replace(/if \(fogMix > 0\.999\) \{\s*discard;\s*\}/, '');
  }
  if (ctx.shadowUbo && stage !== 'shadowless') {
    consts.unshift('layout(std140, set = 0, binding = 7) uniform pkShadow { mat4 shadowModelView; mat4 shadowProjection; mat4 shadowModelViewInverse; mat4 shadowProjectionInverse; };');
  }
  if (ctx.frameLayout && ctx.frameUsed && ctx.frameUsed.size) {
    // Every program declares the whole block in the same order (naga writes WGSL with natural layout, so the buffer layout must not
    // depend on which members a program uses). Names the pack uses for something else become pk_<name> placeholders.
    const text = s + '\n' + consts.join('\n'), members = [], defs = [];
    for (const e of ctx.frameLayout.entries) {
      // GL links both stages into one program: member names must agree, so a uniform declared in either stage counts as used in both.
      const used = ctx.frameUsed.get(e.name) || (ctx.declUnion && ctx.declUnion.get(e.name) === e.type ? {fe: e, type: e.type} : undefined), mention = new RegExp('\\b' + e.name + '\\b').test(ctx.mentionText || text);
      const gated = AUX_ONLY.has(e.name) && !(ctx.profile && !ctx.profile.resources.some(r => ctx.profile.structs[r.type] && ctx.profile.structs[r.type].some(m => m.name === 'FogColor')));
      const globalsOwned = !ctx.profile && GLOBALS_MEMBERS.includes(e.name); // the Globals UBO declares these
      const real = !gated && !globalsOwned && (used || !mention), isBool = !!used && used.type === 'bool';
      const gname = real && !isBool ? e.name : 'pk_' + e.name;
      if (isBool) defs.push(`#define ${e.name} (pk_${e.name} != 0)`);
      members.push(`${e.type === 'bool' ? 'int' : e.type} ${gname};`);
    }
    consts.push(`layout(std140, set = 0, binding = 6) uniform pkFrame { ${members.join(' ')} };`, ...defs);
  }
  if (ctx.custom && !ctx.frameLayout) {
    // Builtins the custom expressions read that this stage did not declare, then the expression macros themselves.
    for (const [n, t] of Object.entries(ctx.custom.types || {})) {
      if (declared.has(n) || ctx.custom.names.has(n) || !new RegExp('\\b' + n + '\\b').test(ctx.custom.glsl)) continue;
      if (/^(mat|sampler)/.test(t) && DERIVED[n] === undefined && DEFAULTS[n] === undefined) continue;
      const value = DERIVED[n] ?? DEFAULTS[n] ?? ZERO[t];
      if (value === undefined) continue;
      if (DERIVED[n] !== undefined) consts.push(`#define ${n} (${t}(${value}))`);
      else consts.push(`const ${t} ${n} = ${t}(${value});`);
    }
    if (!ctx.frameLayout) consts.push(ctx.custom.glsl);

  }
  // consts go after the first line (#version)
  const nl = s.indexOf('\n') + 1;
  return s.slice(0, nl) + CELESTIAL + '\n' + consts.join('\n') + '\n' + s.slice(nl);
}

/** naga rejects infinite/NaN float literals that packs fold into constants (1.0 / 0.0, exp(1e9)...): clamp them in the SPIR-V. */
function clampNonFinite(bytes) {
  if (bytes.length % 4) return bytes;
  const w = new Uint32Array(bytes.buffer, bytes.byteOffset, bytes.length / 4), f32 = new Set();
  for (let at = 5; at < w.length;) {
    const op = w[at] & 0xffff, n = w[at] >>> 16;
    if (!n) break;
    if (op === 22 && w[at + 2] === 32) f32.add(w[at + 1]);
    else if (op === 43 && n >= 4 && f32.has(w[at + 1])) {
      const exp = (w[at + 3] >>> 23) & 255;
      if (exp === 255) w[at + 3] = (w[at + 3] & 0x7fffff) === 0 ? ((w[at + 3] & 0x80000000) | 0x7f7fffff) >>> 0 : 0;
    }
    at += n;
  }
  return bytes;
}

function glslToSpirv(api, source, stage, name) {
  const id = api.shadercBegin();
  api.shadercOption(id, 1, 0, 4194304); // Vulkan 1.0
  if (stage === "compute") api.shadercOption(id, 5, 1, 0); // inline opaque image parameters before translation
  const enc = new TextEncoder();
  const status = api.shadercCompile(id, enc.encode(source), ({vertex: 0, fragment: 1, compute: 2})[stage], enc.encode(name), enc.encode('main'));
  if (status !== 0) {
    const msg = api.shadercErrorMessage(id); api.shadercEnd(id);
    // The first failing lines of the generated GLSL make pack incompatibilities diagnosable from the error alone.
    const lines = source.split('\n'), ctx = [];
    for (const m of String(msg).matchAll(new RegExp(name.replace(/\./g, '\\.') + ':(\\d+)', 'g'))) {
      if (ctx.length >= 8) break; const n = +m[1];
      for (let k = ctx.length ? 0 : 4; k >= 0; k--) ctx.push(`  ${n - k}: ${(lines[n - k - 1] || '').trim().slice(0, 140)}`);
    }
    throw new Error(`shaderc ${name}: ${msg}${ctx.length ? '\n' + ctx.join('\n') : ''}`);
  }
  const out = new Uint8Array(api.shadercOutputLength(id)); api.shadercOutputCopy(id, out); api.shadercEnd(id);
  return clampNonFinite(out);
}

/**
 * SPIR-V -> ESSL 300 through SPIRV-Cross (the toolchain's spvc*). WebGL2 backend step: same pack program as the WebGPU path,
 * emitted as GLSL ES 3.00 instead of WGSL. Returns {source} or throws with the spvc error text.
 */
function spirvToEssl300(api, spirv, options = {}) {
  const COMMON = 0x1000000, GLSL = 0x2000000, gen = api.spvcGeneration();
  const check = (r, what) => { if (r !== 0) throw new Error(`spvc ${what}: ${api.spvcContextLastError(gen, ctx)}`); };
  let r = api.spvcContextCreate(gen); if (r !== 0) throw new Error('spvc context'); const ctx = api.spvcOut(0);
  try {
    const words = new Uint8Array(spirv.buffer, spirv.byteOffset, spirv.byteLength);
    r = api.spvcParseSpirv(gen, ctx, words, spirv.byteLength / 4); check(r, 'parse'); const ir = api.spvcOut(0);
    r = api.spvcCreateCompiler(gen, ctx, 1, ir, 1); check(r, 'compiler'); const comp = api.spvcOut(0);
    r = api.spvcCreateCompilerOptions(gen, comp); check(r, 'options'); const opt = api.spvcOut(0);
    api.spvcOptionsSetUint(gen, opt, 8 | GLSL, 300);              // GLSL_VERSION
    api.spvcOptionsSetBool(gen, opt, 9 | GLSL, 1);                // GLSL_ES
    api.spvcOptionsSetBool(gen, opt, 3 | COMMON, options.fixupDepth ? 1 : 0); // FIXUP_DEPTH_CONVENTION (Vulkan 0..1 -> GL -1..1)
    api.spvcOptionsSetBool(gen, opt, 4 | COMMON, options.flipY ? 1 : 0);
    r = api.spvcInstallCompilerOptions(gen, comp, opt); check(r, 'install');
    r = api.spvcCompile(gen, comp); check(r, 'compile');
    return {source: api.spvcCompiledSource(gen)};
  } finally { api.spvcContextDestroy(gen, ctx); }
}

/** Pack program for WebGL2: toVulkan -> shaderc -> SPIR-V -> ESSL 300 (vertex + fragment). */
function compilePairGl(tools, esslV, esslF, ctx = {}) {
  ctx.stubbed = new Set(); ctx.defaulted = new Set(); ctx.derived = new Set();
  ctx.glMode = true;
  ctx.declUnion = new Map(); ctx.mentionText = esslV + '\n' + esslF;
  for (const m of ctx.mentionText.matchAll(/^[ \t]*uniform\s+(?:highp\s+|mediump\s+|lowp\s+)?(\w+)\s+(\w+)\s*;/gm)) ctx.declUnion.set(m[2], m[1]);
  // Both stages of a GL program must declare pkFrame identically: a first pass collects every frame member either stage uses, the second one emits.
  toVulkan(esslV, 'vertex', ctx); toVulkan(esslF, 'fragment', ctx);
  const vk = {v: toVulkan(esslV, 'vertex', ctx), f: toVulkan(esslF, 'fragment', ctx)};
  const v = glslToSpirv(tools.api, vk.v, 'vertex', 'pack.vert'), f = glslToSpirv(tools.api, vk.f, 'fragment', 'pack.frag');
  // The game binds its UBOs by vanilla block name (Globals, Projection, TerrainUniform, Fog, ChunkSection): give ours those names.
  const vanillaNames = text => text.replace(/\bpkGlobals\b/g, 'Globals').replace(/\bpkProjection\b/g, 'Projection').replace(/\bpkTerrainUniform\b/g, 'TerrainUniform')
    .replace(/\bpkFog\b/g, 'Fog').replace(/\bpk(Projection|DynamicTransforms|CloudInfo|Fog)\b/g, '$1').replace(/\biris_ChunkSection\b/g, 'ChunkSection');
  const out = {vk, vertex: spirvToEssl300(tools.api, v, {fixupDepth: false, flipY: false}), fragment: spirvToEssl300(tools.api, f), ctx,
    extras: ctx.extras ? [...ctx.extras.values()] : [], frameUbo: !!(ctx.frameUsed && ctx.frameUsed.size)};
  out.vertex.source = vanillaNames(out.vertex.source); out.fragment.source = vanillaNames(out.fragment.source);
  return out;
}

function compilePair(tools, esslV, esslF, ctx = {}) {
  ctx.stubbed = new Set(); ctx.defaulted = new Set(); ctx.derived = new Set();
  const vk = {v: toVulkan(esslV, 'vertex', ctx), f: toVulkan(esslF, 'fragment', ctx)};
  const v = glslToSpirv(tools.api, vk.v, 'vertex', 'pack.vert'), f = glslToSpirv(tools.api, vk.f, 'fragment', 'pack.frag');
  const tv = tools.xlat.translate(v, [], {flipVertexY: true, layout: 'split', glDepthRemap: !!ctx.glDepthRemap});
  const tf = tools.xlat.translate(f, [], {flipVertexY: false, layout: 'split', glDepthRemap: false});
  // Literals beyond f32 range (inf folded by shaderc) are rejected by WGSL parsers: saturate them.
  for (const t of [tv, tf]) t.wgsl = t.wgsl.replace(/\b\d{39,}(?:\.\d*)?f\b/g, '3.4028234e38f');
  for (const t of [tv, tf]) t.wgsl = t.wgsl.replace(/(-?\d+(?:\.\d*)?(?:e[+-]?\d+))f?\b/gi, (m, num) => { const v = Number(num); return Number.isFinite(v) && Math.abs(v) <= 3.4028234e38 ? m : (v < 0 ? '-' : '') + '3.4028234e38f'; });
  for (const t of [tv, tf]) t.wgsl = splitDeepExpressions(flattenElseLadders(t.wgsl));
  // Pack-owned bindings (SPIR-V 8..) arrive as group 1 bindings >= 16: move them to group 2 starting at 0.
  for (const t of [tv, tf]) t.wgsl = t.wgsl.replace(/@group\(1\) @binding\((\d+)\)/g, (m, n) => +n >= 16 ? `@group(2) @binding(${n - 16})` : m).replace(/@group\(0\) @binding\(7\)/g, '@group(2) @binding(60)').replace(/@group\(0\) @binding\(6\)/g, '@group(2) @binding(61)');
  return {vk, vertex: tv, fragment: tf, ctx, extras: ctx.extras ? [...ctx.extras.values()] : [], shadowUbo: !!ctx.shadowUbo, frameUbo: !!(ctx.frameUsed && ctx.frameUsed.size)};
}

/** Color output locations of a WGSL fragment entry point (return type `@location(N) T` or a struct of such members). */
function fragmentOutputs(wgsl) {
  const i = wgsl.indexOf('@fragment');
  if (i < 0) return [];
  const m = /fn\s+main\s*\([^{]*?\)\s*->\s*([^{]+)\{/.exec(wgsl.slice(i));
  if (!m) return [];
  const ret = m[1].trim();
  const direct = /^@location\((\d+)\)/.exec(ret);
  if (direct) return [+direct[1]];
  const st = new RegExp('struct\\s+' + ret.replace(/\W/g, '') + '\\s*\\{([^}]*)\\}').exec(wgsl);
  if (!st) return [];
  return [...st[1].matchAll(/@location\((\d+)\)/g)].map(x => +x[1]);
}

// The stock job decoder only names the two raster stages. The opt-in module
// emits the compute entry point and storage-image declarations in WGSL.
function translateStage(xlat, spirv, stage) {
  const t = xlat.translate(spirv, [], {layout: 'flat', stage});
  const entry = /@compute\s+@workgroup_size\(([^)]+)\)\s+fn\s+(\w+)/.exec(t.wgsl);
  if (stage !== 'compute' || !entry) throw new Error('expected a compute entry point');
  return {...t, stage, entry: entry[2], localSize: entry[1].split(',').map(Number)};
}

function compileCompute(tools, files, path, options) {
  const compute = typeof module === 'object' && module.exports ? require('./compute-source.js') : root.GaiusShader2ComputeSource;
  return compute.compile(tools, files, path, options);
}

const exported = {compileCompute, translateStage, flattenElseLadders, splitDeepExpressions, flattenVaryings, flattenVaryings, profileFromGlsl, spirvToEssl300, compilePairGl, parseVanillaProfile, portabilityFixes, frameLayout, FRAME_TABLE, toVulkan, compilePair, glslToSpirv, varyings, stubSampler, fragmentOutputs};
if (typeof module === 'object' && module && module.exports) module.exports = exported;
else root.GaiusShader2Core = exported;
})(typeof globalThis !== 'undefined' ? globalThis : this);
