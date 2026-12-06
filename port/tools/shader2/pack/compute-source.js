// Original Gaius code (MIT). Opt-in compute GLSL, shared by Node and the page.
(function (root, factory) {
  if (typeof module === 'object' && module.exports) module.exports = factory(require('./pack-core.js'), require('./iris-expr.js'), require('./fs-compile.js'));
  else root.GaiusShader2ComputeSource = factory(root.GaiusShader2Core, root.GaiusIrisExpr, root.GaiusShader2Fullscreen);
})(globalThis, function (core, expr, fullscreen) {
  'use strict';
  const formats = {rgba8: ['rgba8', 'rgba8unorm', 4], rgba16f: ['rgba16f', 'rgba16float', 8], rgba16ui: ['rgba16ui', 'rgba16uint', 8],
    rgba32f: ['rgba32f', 'rgba32float', 16], r32f: ['r32f', 'r32float', 4], r32ui: ['r32ui', 'r32uint', 4], r32i: ['r32i', 'r32sint', 4],
    r8ui: ['r32ui', 'r32uint', 4], r16ui: ['r32ui', 'r32uint', 4]};
  const macros = {MC_VERSION: 260300, MC_GL_VERSION: 460, MC_GLSL_VERSION: 460, IS_IRIS: '', IRIS_VERSION: 10900,
    MC_HAND_DEPTH: 0.125, MC_NORMAL_MAP: '', MC_SPECULAR_MAP: '', IRIS_FEATURE_CUSTOM_IMAGES: ''};
  const comment = /\/\*[\s\S]*?\*\/|\/\/[^\n]*/g;
  const ident = /^[A-Za-z_]\w*$/;

  function expand(files, path, stack = [], budget = {chars: 0}) {
    if (stack.includes(path) || stack.length >= 32 || !Object.hasOwn(files, path)) return `\n#error Invalid compute include ${path}\n`;
    const text = files[path].replace(/\r\n?/g, '\n').replace(comment, m => m.replace(/[^\n]/g, ' '));
    budget.chars += text.length;
    if (budget.chars > 4 * 1024 * 1024) throw new Error('compute source exceeds include budget');
    return text.replace(/^[ \t]*#\s*include\s+"([^"\n]+)"[ \t]*$/gm, (_, inc) => {
      const base = inc.startsWith('/') ? 'shaders' + inc : path.slice(0, path.lastIndexOf('/') + 1) + inc;
      const parts = [];
      for (const p of base.split('/')) {
        if (p === '..') parts.pop();
        else if (p && p !== '.') parts.push(p);
      }
      return '\n' + expand(files, parts[0] === 'shaders' ? parts.join('/') : '', [...stack, path], budget) + '\n';
    });
  }

  // An unformatted storage-image function parameter is illegal in the downstream
  // IR. Specialize the simple write-only helpers that take a global image first.
  function specializeImageHelpers(source, imageNames) {
    const helpers = [...source.matchAll(/\bvoid\s+(\w+)\s*\(\s*writeonly\s+[iu]?image\w+\s+(\w+)\s*(,([^()]*?))?\)\s*\{/g)].reverse();
    for (const m of helpers) {
      const [, fn, image, , tail = ''] = m;
      let end = m.index + m[0].length, depth = 1;
      while (end < source.length && depth) {
        const c = source[end++];
        if (c === '{') depth++;
        else if (c === '}') depth--;
      }
      if (depth) throw new Error('unclosed compute helper: ' + fn);
      const body = source.slice(m.index + m[0].length, end - 1);
      if (new RegExp(`\\b${fn}\\s*\\(`).test(body)) throw new Error('recursive compute image helper: ' + fn);
      const pattern = new RegExp(`\\b${fn}\\s*\\(\\s*(\\w+)\\s*(,|\\))`, 'g');
      const names = new Set();
      const rest = source.slice(end).replace(pattern, (_, n, sep) => {
        if (!imageNames.has(n)) throw new Error('compute image helper argument is not a global image: ' + n);
        names.add(n);
        return `gaius_${fn}_${n}(${sep === ')' ? ')' : ''}`;
      });
      const variants = [...names].map(n => `void gaius_${fn}_${n}(${tail}) {${body.replace(new RegExp(`\\b${image}\\b`, 'g'), n)}}`);
      source = source.slice(0, m.index) + variants.join('\n') + rest;
    }
    return source;
  }

  function imagesFrom(text, defines) {
    const p = expr.preprocessProperties(text || '', {defines});
    if (p.errors.length) throw new Error('compute image properties: ' + p.errors[0].message);
    const out = new Map();
    for (const line of p.text.split('\n')) {
      const m = /^\s*image\.(\w+)\s*[:=]\s*(.+)$/.exec(line);
      if (!m) continue;
      const [sampler, , glFormat, , clear, relative, ...dims] = m[2].trim().split(/\s+/);
      const format = formats[glFormat?.toLowerCase()];
      const size = dims.map(t => Number(defines[t] ?? t));
      out.set(m[1], {name: m[1], sampler, format, size, clear: clear === 'true', relative: relative === 'true'});
    }
    return out;
  }

  function compile(tools, files, path, options = {}) {
    if (!tools.xlat) throw new Error('compute translator not loaded');
    const defines = {...macros, ...options.defines};
    const replaced = new Set(Object.keys(options.defines || {}));
    for (const [name, value] of Object.entries(defines)) {
      if (!ident.test(name) || (value != null && !/^[\w.\-+ \t]*$/.test(String(value)))) throw new Error('invalid compute macro: ' + name);
      if (value == null || value === false) delete defines[name];
      else if (value === true) defines[name] = '';
    }
    const raw = expand(files, path).replace(/^\s*#\s*version[^\n]*/gm, '').replace(/^[ \t]*#\s*define[ \t]+(\w+)[^\n]*/gm,
      (line, name) => replaced.has(name) ? '' : line);
    const pp = expr.preprocessProperties(raw, {defines, keepDefines: true});
    if (pp.errors.length) throw new Error('compute preprocessor: ' + pp.errors[0].message);
    const properties = files['shaders/shaders.properties'] || '';
    if (options.honorProgramEnabled) {
      const named = path.slice(8, -4);
      const keys = new Set([named, named.split('/').pop()]);
      const active = expr.preprocessProperties(properties, {defines: pp.defines});
      for (const line of active.text.split('\n')) {
        const flag = /^\s*program\.([^=]+?)\.enabled\s*=\s*(.+)\s*$/.exec(line);
        if (!flag || !keys.has(flag[1])) continue;
        const checked = expr.preprocessProperties(`#if ${flag[2]}\nenabled\n#endif`, {defines: pp.defines});
        if (checked.errors.length) throw new Error('invalid compute program enable expression: ' + flag[2]);
        if (checked.text.trim() !== 'enabled') return null;
      }
    }
    const images = imagesFrom(properties, pp.defines);
    const members = [], slots = [], defaults = Object.create(null);
    let source = pp.text;
    // Read the active dispatch declaration rather than the first inactive quality tier.
    const group = /\bconst\s+(ivec3|vec2)\s+(workGroups(?:Render)?)\s*=\s*(?:ivec3|vec2)\s*\(([^()]*)\)\s*;/.exec(source);
    let dispatch = {relative: true, counts: [1, 1]};
    if (group) {
      const relative = group[2] === 'workGroupsRender';
      const count = group[1] === 'vec2' ? 2 : 3;
      const counts = group[3].split(',').map(x => { const k = x.trim(); return Number(pp.defines[k] ?? k); });
      if (counts.length === 1) while (counts.length < count) counts.push(counts[0]);
      if (counts.length !== count || counts.some(x => !Number.isFinite(x) || x <= 0 || (!relative && !Number.isSafeInteger(x)))) throw new Error('unsupported compute dispatch: ' + group[0]);
      dispatch = {relative, counts};
    } else if (/\bconst\s+\w+\s+workGroups(?:Render)?\s*=/.test(source)) throw new Error('unsupported compute dispatch declaration');
    const qualifiers = '(?:(?:readonly|writeonly|coherent|restrict|volatile|highp|mediump|lowp)\\s+)*';
    const uniforms = new RegExp(`(?:layout\\s*\\(([^()]*?)\\)\\s*)?(${qualifiers})\\buniform\\s+(${qualifiers})(\\w+)\\s+([^;{}()]+);`, 'g');
    const uses = source.replace(uniforms, '').replace(/^[ \t]*#[^\n]*/gm, '');
    source = source.replace(uniforms, (_, layout = '', pre, post, type, list) => list.split(',').map(item => {
      const m = /^\s*(\w+)\s*(?:\[\s*(\d+)\s*\])?(?:=\s*(true|false|[+-]?\d+(?:\.\d+)?))?\s*$/.exec(item);
      if (!m) throw new Error('unsupported compute uniform: ' + item);
      const [, name, count, init] = m;
      if (init !== undefined) defaults[name] = init === 'true' ? 1 : init === 'false' ? 0 : Number(init);
      if (/^[iu]?(?:sampler|image)/.test(type)) {
        if (count) throw new Error('compute resource array: ' + name);
        if (slots.length >= 64) throw new Error('too many compute resources');
        const slot = slots.length + 1;
        const storage = /^[iu]?image/.test(type);
        slots.push({slot, name, storage});
        if (!storage) return `layout(set=0,binding=${slot}) uniform ${type} ${name};`;
        const explicit = layout.split(',').map(x => x.trim().toLowerCase()).find(x => Object.hasOwn(formats, x));
        const format = images.get(name)?.format || formats[explicit];
        if (!format) throw new Error('unsupported or missing storage format: ' + name);
        const directStores = new RegExp(`\\bimage(?:Store|Size)\\s*\\(\\s*${name}\\b`, 'g');
        const onlyStores = !new RegExp(`\\b${name}\\b`).test(uses.replace(directStores, ''));
        const access = /\breadonly\b/.test(pre + post) ? 'readonly ' : (/\bwriteonly\b/.test(pre + post) || onlyStores) ? 'writeonly ' : '';
        return `layout(${format[0]},set=0,binding=${slot}) ${access}uniform ${type} ${name};`;
      }
      if (!/^(?:bool|int|uint|float|[biu]?vec[234]|mat[234])$/.test(type) || count || type.startsWith('bvec')) throw new Error('unsupported numeric compute uniform: ' + name);
      members.push({name, type, count: 0});
      return '';
    }).join('\n'));
    const frame = fullscreen.frameLayout(members);
    const uniformBlock = members.length ? `layout(std140,set=0,binding=0) uniform PackFrame {\n${members.map(m => `${m.type === 'bool' ? 'int' : m.type} ${m.type === 'bool' ? 'pk_' : ''}${m.name};`).join('\n')}\n};\n${members.filter(m => m.type === 'bool').map(m => `#define ${m.name} (pk_${m.name} != 0)`).join('\n')}` : '';
    const vk = ['#version 450', '#define texture2DLod textureLod', '#define texture3DLod textureLod', '#define texture2D texture', '#define texture3D texture', ...Object.entries(defines).map(([n, value]) => `#define ${n} ${value}`),
      ...[...source.matchAll(/^[ \t]*#extension[^\n]*/gm)].map(m => m[0]), uniformBlock, source.replace(/^[ \t]*#extension[^\n]*/gm, '')].join('\n');
    const lowered = specializeImageHelpers(vk, new Set(slots.filter(s => s.storage).map(s => s.name)));
    const spirv = core.glslToSpirv(tools.api, lowered, 'compute', 'pack.comp');
    const t = core.translateStage(tools.xlat, spirv, 'compute');
    t.wgsl = core.splitDeepExpressions(core.flattenElseLadders(t.wgsl, 24, {phiTails: true}));
    const storage = new Map([...t.wgsl.matchAll(/@group\(0\) @binding\((\d+)\)\s+var\s+\w+:\s*texture_storage_(\w+)<(\w+),\s*(\w+)>/g)].map(m => [+m[1], {dim: m[2], format: m[3], access: m[4]}]));
    const bindings = t.bindings.filter(b => b.used).map(b => {
      if (b.type === 'uniform' && b.binding === 0) return b;
      const slot = slots.find(s => s.slot === b.uniform);
      if (!slot) throw new Error('unsupported compute binding ' + b.binding);
      if (slot.storage) {
        const info = storage.get(b.binding);
        if (!info) throw new Error('missing storage reflection: ' + slot.name);
        return {...b, ...info, type: 'storage-texture', name: slot.name};
      }
      if (b.type !== 'sampler' && b.type !== 'texture') throw new Error('unsupported compute resource: ' + slot.name);
      return {...b, name: slot.name};
    });
    return {...t, vk: lowered, bindings, dispatch, images, defaults, layout: {uniforms: frame.uniforms, packFrame: {byteLength: frame.size}}};
  }
  return {compile, macros};
});
