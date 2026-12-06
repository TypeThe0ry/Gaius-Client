// Original Gaius code (MIT). GAIUS_SHADER2 opt-in fullscreen compiler, shared by Node and the page.
(function (root, factory) {
  if (typeof module === 'object' && module.exports) module.exports = factory(require('./pack-core.js'));
  else root.GaiusShader2Fullscreen = factory(root.GaiusShader2Core);
})(typeof globalThis !== 'undefined' ? globalThis : this, function (core) {
  'use strict';

  // Common Iris types grouped by GLSL type (matrices, camera, time, viewport, weather,
  // lighting and game state). Compilation uses the pack declaration as the source of truth.
  // pixelSize{,X,Y} and aspectRatioInverse are common pack-defined viewport conveniences.
  const uniformTypes = Object.freeze(Object.fromEntries(Object.entries({
    mat4: 'gbufferModelView gbufferModelViewInverse gbufferPreviousModelView gbufferProjection gbufferProjectionInverse gbufferPreviousProjection shadowModelView shadowModelViewInverse shadowProjection shadowProjectionInverse dhProjection dhProjectionInverse dhPreviousProjection iris_ModelViewMatrix iris_ModelViewMatrixInverse iris_ProjectionMatrix iris_ProjectionMatrixInverse iris_TextureMatrix0 iris_TextureMatrix1',
    mat3: 'iris_NormalMatrix',
    vec4: 'entityColor lightningBoltPosition',
    vec3: 'cameraPosition previousCameraPosition cameraPositionFract previousCameraPositionFract sunPosition moonPosition shadowLightPosition upPosition endFlashPosition fogColor skyColor eyePosition relativeEyePosition playerBodyVector playerLookVector vehicleLookVector relativeVehiclePosition currentSelectedBlockPos chunkOffset',
    ivec3: 'cameraPositionInt previousCameraPositionInt currentDate currentTime',
    vec2: 'pixelSize',
    ivec2: 'eyeBrightness eyeBrightnessSmooth atlasSize',
    ivec4: 'blendFunc',
    int: 'worldTime worldDay moonPhase frameCounter currentColorSpace isEyeInWater heldItemId heldItemId2 heldBlockLightValue heldBlockLightValue2 entityId blockEntityId vehicleId currentRenderedItemId currentSelectedBlockId renderStage fogMode fogShape textureFilteringMode biome_category biome_precipitation biome bedrockLevel heightLimit logicalHeightLimit dhRenderDistance',
    float: 'sunAngle shadowAngle frameTime frameTimeCounter viewWidth viewHeight aspectRatio near far rainStrength wetness eyeAltitude screenBrightness centerDepthSmooth blindness darknessFactor darknessLightFactor nightVision fogDensity fogStart fogEnd playerMood constantMood currentPlayerAir maxPlayerAir currentPlayerArmor maxPlayerArmor currentPlayerHealth maxPlayerHealth currentPlayerHunger maxPlayerHunger alphaTestRef ambientLight temperature rainfall pixelSizeX pixelSizeY aspectRatioInverse cloudHeight thunderStrength endFlashIntensity previousEndFlashIntensity dhNearPlane dhFarPlane',
    bool: 'hideGUI isSpectator isRightHanded vehicleInWater isRiding inSwimmingAnimation feetInWater isElytraFlying is_burning is_hurt is_invisible is_on_ground is_sneaking is_sprinting hasCeiling hasSkylight',
  }).flatMap(([type, names]) => names.split(' ').map(name => [name, type]))));

  const ALIASES = Object.freeze({gcolor: 0, gdepth: 1, gnormal: 2, composite: 3, gaux1: 4, gaux2: 5, gaux3: 6, gaux4: 7});
  const alignTo = (size, alignment) => Math.ceil(size / alignment) * alignment;
  const orderedIds = ids => [...new Set(ids)].sort((a, b) => a - b);
  const locationOf = text => Number(/\blocation\s*=\s*(\d+)/.exec(text)?.[1] ?? -1);

  function problem(category, reason) {
    return Object.assign(new Error(reason), {category});
  }

  function parseTargets(rawFragment = '', activeComments) {
    const comments = activeComments ?? Array.from(rawFragment.matchAll(/\/\*([\s\S]*?)\*\/|\/\/([^\n]*)/g), m => m[1] ?? m[2]);
    let targets;
    for (const comment of comments) {
      const directive = /^\s*(DRAWBUFFERS|RENDERTARGETS)\s*:\s*([^\r\n]*)/im.exec(comment);
      if (!directive) continue;
      const text = directive[2].trim();
      const tokens = directive[1].toUpperCase() === 'DRAWBUFFERS' ? [...text] : text.split(',').map(value => value.trim());
      if (!tokens.length || tokens.some(value => !/^(?:\d+|N)$/i.test(value))) {
        throw problem('其他', `Invalid ${directive[1]}: ${text}`);
      }
      targets = tokens.map(value => /^N$/i.test(value) ? null : Number(value));
      if (targets.some(id => id !== null && !Number.isSafeInteger(id))) throw problem('其他', `Invalid buffer ID: ${text}`);
    }
    return targets;
  }

  // Integrate an exponential density along a ray. Cancel the direction and density
  // divisors algebraically, then evaluate (exp(x) - 1) / x by its series near zero.
  // Match only the scalar return form with the same bare identifiers in both places.
  function stabilizeExponentialIntegral(source) {
    const id = String.raw`([A-Za-z_]\w*)`;
    const pattern = new RegExp(
      String.raw`\breturn\s*\(\s*${id}\s*/\s*${id}\s*\)\s*\*\s*` +
      String.raw`exp2\s*\(\s*-\s*${id}\s*\*\s*\2\s*\)\s*\*\s*` +
      String.raw`\(\s*1\.0\s*-\s*exp2\s*\(\s*-\s*${id}\s*\*\s*${id}\s*\*\s*\2\s*\)\s*\)\s*/\s*\5\s*;`, 'g');
    const code = source.replace(/\/\*[\s\S]*?\*\/|\/\/[^\n]*|^[ \t]*#[^\n]*/gm, text => text.replace(/[^\n]/g, ' '));
    const matches = [...code.matchAll(pattern)];
    if (!matches.length) return source;

    let name = 's2_fs_exponential_integral';
    while (new RegExp(`\\b${name}\\b`).test(code)) name += '_';
    for (const match of matches.reverse()) {
      const [text, density, falloff, height, distance, direction] = match;
      source = source.slice(0, match.index) + `return ${name}(${density}, ${falloff}, ${height}, ${distance}, ${direction});` + source.slice(match.index + text.length);
    }
    const helper = `
float ${name}(float density, float falloff, float height, float rayLength, float direction) {
  const float ln2 = 0.6931471805599453;
  float exponent = -rayLength * direction * falloff;
  float x = exponent * ln2;
  float ratio;
  if (abs(x) < 0.01) {
    ratio = 1.0 + x * (0.5 + x * (1.0 / 6.0 + x * (1.0 / 24.0)));
  } else {
    ratio = (exp2(exponent) - 1.0) / x;
  }
  return density * exp2(-height * falloff) * (rayLength * ln2) * ratio;
}
`;
    return source.replace(/^(#version[^\n]*\n)?/, prefix => prefix + helper);
  }

  // Scan translator output at global scope. Ignore function parameters and statements in function bodies.
  function parseStage(source) {
    const blank = match => match.replace(/[^\n]/g, ' ');
    const text = source.replace(/^\s*#version[^\n]*|^\s*precision[^;]*;/gm, blank)
      .replace(/\/\*[\s\S]*?\*\/|\/\/[^\n]*/g, blank);
    const declarations = [];
    const tokens = /^(?:[ \t]*#[^\n]*)|(?:\blayout\s*\(([^()]*)\)\s*)?((?:(?:flat|smooth|noperspective|centroid|sample|invariant|readonly|writeonly|coherent|restrict|volatile)\s+)*)(uniform|in|out|attribute|varying)\s+(?:(?:highp|mediump|lowp|readonly|writeonly|coherent|restrict|volatile)\s+)*(\w+)\s*([^;{}()]*)([;{])|[{}()]/gm;
    let braces = 0, parens = 0;
    for (const match of text.matchAll(tokens)) {
      const [token, qualifiers = '', modifiers, storage, type, names, end] = match;
      if (token === '{') braces++;
      else if (token === '}') braces--;
      else if (token === '(') parens++;
      else if (token === ')') parens--;
      else if (!braces && !parens && storage) {
        if (/^(?:[iu]?image)/.test(type)) throw problem('自定义 image', `Storage image type ${type}`);
        if (end === '{') throw problem('其他', `Unsupported ${storage} block ${type}`);
        const items = names.split(',').map(item => {
          const member = /^\s*([A-Za-z_]\w*)\s*(?:\[\s*([1-9]\d*)\s*\])?\s*$/.exec(item);
          if (!member) throw problem('翻译器缺口', `Unsupported ${storage} ${type} declaration: ${item.trim()}`);
          return {name: member[1], count: Number(member[2] ?? 0), type, qualifiers, modifiers: modifiers.trim()};
        });
        declarations.push({start: match.index, end: match.index + token.length, storage, items});
      } else if (storage && end === '{') braces++;
    }
    return {text, declarations};
  }

  function numericType(type) {
    if (/^(?:float|int|uint|bool)$/.test(type)) return {alignment: 4, size: 4};
    const vector = /^[biu]?vec([234])$/.exec(type);
    if (vector) {
      const components = Number(vector[1]);
      return {alignment: components === 2 ? 8 : 16, size: 4 * components};
    }
    const matrix = /^mat([234])(?:x([234]))?$/.exec(type);
    if (matrix) return {alignment: 16, size: 16 * Number(matrix[1]), matrixStride: 16};
    throw problem('其他', `Unsupported PackFrame type: ${type}`);
  }

  function frameLayout(members) {
    let size = 0;
    const uniforms = members.map(({name, type, count}) => {
      const shape = numericType(type);
      const arrayStride = count ? alignTo(shape.size, 16) : 0;
      const offset = alignTo(size, count ? 16 : shape.alignment);
      size = offset + (count ? count * arrayStride : shape.size);
      return {name, type, offset, ...(count ? {count, arrayStride} : {}),
        ...(shape.matrixStride ? {matrixStride: shape.matrixStride} : {})};
    });
    return {uniforms, size: alignTo(size, 16)};
  }

  // WGSL has natural stride 8 for two-row matrices, and its arrays cannot carry a
  // SPIR-V ArrayStride decoration. Use storage types whose natural layout matches std140.
  function frameStorage({type, count}) {
    const shortMatrix = /^mat([234])x2$|^(mat2)$/.exec(type);
    if (shortMatrix) return {type: `mat${shortMatrix[1] ?? 2}x4`, columns: Number(shortMatrix[1] ?? 2)};
    if (!count || numericType(type).alignment >= 16) return {type};
    const lanes = type.endsWith('2') ? 2 : 1;
    const prefix = /^(?:int|ivec)/.test(type) ? 'i' : /^(?:uint|uvec|bool|bvec)/.test(type) ? 'u' : '';
    return {type: `${prefix}vec4`, lanes};
  }

  function frameValue(item, storage, index = '') {
    const value = `s2_fs_frame.${item.name}${index}`;
    if (storage.columns) {
      const columns = Array.from({length: storage.columns}, (_, column) => `${value}[${column}].xy`);
      return `${item.type}(${columns.join(', ')})`;
    }
    if (!storage.lanes) return value;
    const components = storage.lanes === 1 ? `${value}.x` : `${value}.xy`;
    if (item.type === 'bool') return `(${components} != 0u)`;
    if (item.type === 'bvec2') return `notEqual(${components}, uvec2(0u))`;
    return components;
  }

  function frameHeader(uniforms, usedNames) {
    if (!uniforms.length) return {header: '', init: ''};
    const storage = uniforms.map(frameStorage);
    const unpack = storage.some((item, index) => item.type !== uniforms[index].type);
    const fields = uniforms.map((item, index) => `  layout(offset = ${item.offset}) ${itemDecl({...item, type: storage[index].type})};`);
    const members = uniforms.map((item, index) => ({item, storage: storage[index]})).filter(({item}) => usedNames.has(item.name));
    const block = `layout(std140, set = 0, binding = 0) uniform PackFrame {\n${fields.join('\n')}\n}${unpack ? ' s2_fs_frame' : ''};\n`;
    if (!unpack) return {header: block, init: ''};
    const globals = members.map(({item}) => itemDecl(item) + ';');
    const init = members.map(({item, storage}) => {
      if (!item.count) return `${item.name} = ${frameValue(item, storage)};`;
      return `for (int s2_fs_i = 0; s2_fs_i < ${item.count}; ++s2_fs_i) ${item.name}[s2_fs_i] = ${frameValue(item, storage, '[s2_fs_i]')};`;
    });
    return {header: block + globals.join('\n'), init: init.join('\n  ')};
  }

  function classifySampler(name, customSamplers) {
    if (customSamplers.has(name)) return {source: 'custom'};
    const color = /^colortex(\d+)$/.exec(name);
    if (color || Object.hasOwn(ALIASES, name)) return {source: 'colortex', id: color ? Number(color[1]) : ALIASES[name]};
    const depth = /^depthtex(\d+)$/.exec(name);
    if (depth) return {source: 'depthtex', id: Number(depth[1])};
    return {source: 'other'};
  }

  function sameType(a, b) {
    return a.type === b.type && a.count === b.count;
  }

  function itemDecl(item) {
    return `${item.type} ${item.name}${item.count ? `[${item.count}]` : ''}`;
  }

  function defaultAttribute({name, type, count}, isVarying) {
    // These names cover both legacy attributes and Iris' normalized post vertex inputs.
    const uv = /^(?:iris_UV0|vaUV0|iris_TexCoord_?0|tex_?coord\w*|texUV|uv\d*)$/i.test(name);
    if (!count && uv) {
      if (type === 'vec2') return 's2_fs_uv';
      if (type === 'vec3') return 'vec3(s2_fs_uv, 0.0)';
      if (type === 'vec4') return 'vec4(s2_fs_uv, 0.0, 1.0)';
    }
    if (!count && !isVarying) {
      if (/^(?:iris_Position|vaPosition)$/.test(name) && type === 'vec3') return 'vec3(s2_fs_uv, 0.0)';
      if (/^(?:iris_Color|vaColor)$/.test(name) && type === 'vec4') return 'vec4(1.0)';
      if (/^(?:iris_Normal|vaNormal)$/.test(name) && type === 'vec3') return 'vec3(0.0, 0.0, 1.0)';
    }
    if (count) throw problem('其他', `No fullscreen default for array ${name}`);
    numericType(type);
    return `${type}(0)`;
  }

  function collect(stage, storage) {
    return stage.declarations.filter(decl => decl.storage === storage).flatMap(decl => decl.items);
  }

  function varyingLayout(items) {
    let location = 0;
    return items.map(item => {
      const matrix = /^mat([234])(?:x([234]))?$/.exec(item.type);
      if (item.count || (!matrix && !/^(?:float|int|uint|[iu]?vec[234])$/.test(item.type))) {
        throw problem('其他', `Unsupported fullscreen varying: ${itemDecl(item)}`);
      }
      const interpolation = /^(?:int|uint|[iu]vec)/.test(item.type) || /\bflat\b/.test(item.modifiers) ? 'flat'
        : /\bnoperspective\b/.test(item.modifiers) ? 'noperspective' : '';
      const sampling = /\b(?:centroid|sample)\b/.exec(item.modifiers)?.[0];
      const modifiers = [sampling, interpolation].filter(Boolean).join(' ');
      const firstLocation = location;
      const columns = matrix && Array.from({length: Number(matrix[1])}, (_, column) => ({
        name: `s2_fs_varying_${firstLocation}_${column}`, type: `vec${matrix[2] ?? matrix[1]}`,
        count: 0, modifiers, location: location++,
      }));
      if (!columns) location++;
      return {...item, location: firstLocation, modifiers, columns};
    });
  }

  function interfaceDecl(item, storage) {
    return `layout(location = ${item.location}) ${item.modifiers ? `${item.modifiers} ` : ''}${storage} ${itemDecl(item)};`;
  }

  function varyingDecl(item, storage) {
    if (!item.columns) return interfaceDecl(item, storage);
    return [itemDecl(item) + ';', ...item.columns.map(column => interfaceDecl(column, storage))].join('\n');
  }

  function outputLayout(items, targets) {
    const explicit = new Set(items.map(item => locationOf(item.qualifiers)).filter(location => location >= 0));
    const occupied = new Set();
    let next = 0;
    return items.map(item => {
      let location = locationOf(item.qualifiers);
      if (location < 0) {
        while (explicit.has(next) || occupied.has(next)) next++;
        location = next++;
      }
      if (occupied.has(location)) throw problem('翻译器缺口', `Duplicate fragment output location ${location}`);
      if (location >= 8 || item.count || /\bindex\s*=/.test(item.qualifiers)) throw problem('其他', `Unsupported fragment output ${itemDecl(item)}`);
      occupied.add(location);
      return {...item, location, enabled: targets ? targets[location] != null : true};
    });
  }

  function rewrite(stage, replacements) {
    let at = 0, text = '';
    for (const decl of stage.declarations) {
      text += stage.text.slice(at, decl.start) + decl.items.map(item => replacements(decl.storage, item)).join('\n');
      at = decl.end;
    }
    return text + stage.text.slice(at);
  }

  function mapByName(items) {
    return new Map(items.map(item => [item.name, item]));
  }

  /**
   * tools = {api, xlat}. Load pack-core.js before this script in the page.
   * opts.rawFragment contains the original .fsh; opts.fragmentComments may instead
   * supply active comment bodies (including includes) from the preprocessor.
   * opts.customSamplers names pack texture overrides for this pass. opts.final marks
   * presentation output, which never flips a colortex. UBO offsets are in bytes.
   * A plain sampler2D depth input needs a float texture view (e.g. a depth copy).
   */
  function compileFullscreen(tools, esslVertex, esslFragment, opts = {}) {
    if (opts.compute) throw problem('需要 compute', 'Program has a compute stage');
    const stubbed = new Set();
    // Substitute direct reads from unsupported resources. Use the declaration parser so
    // multiple samplers in one declaration get the same fallback as separate uniforms.
    const prepare = text => {
      const translated = core.portabilityFixes(text);
      const shader = parseStage(translated);
      const removed = shader.declarations.filter(decl => {
        const [{type}] = decl.items;
        return decl.storage === 'uniform' && /^(?:sampler3D|sampler2DArray|samplerCube|[iu]sampler\w+)$/.test(type)
          && decl.items.every(item => !item.count);
      }).reverse();
      let source = translated;
      for (const {start, end} of removed) source = source.slice(0, start) + source.slice(end);
      for (const {items} of removed) for (const {name, type} of items) {
        const zero = type.startsWith('i') ? 'ivec4(0)' : type.startsWith('u') ? 'uvec4(0u)' : 'vec4(0.0)';
        source = core.stubSampler(source, name, zero);
        stubbed.add(name);
      }
      return source;
    };
    const vertex = parseStage(esslVertex?.trim() ? core.flattenVaryings(prepare(esslVertex), 'vertex') : prepare(esslVertex ?? ''));
    // Render targets are RGBA: widen float/vec2/vec3 color outputs the same way the gbuffers compiler does.
    const widenOutputs = text => {
      const widen = [];
      text = text.replace(/^[ \t]*layout\s*\(\s*location\s*=\s*(\d+)\s*\)\s*out\s+(?:highp\s+|mediump\s+|lowp\s+)?(float|vec2|vec3)\s+(\w+)\s*;/gm, (line, k, type, n) => { widen.push({k, type, n}); return `${type} ${n};\nlayout(location = ${k}) out vec4 pk_out_${k};`; });
      if (!widen.length) return text;
      const pad = {float: n => `vec4(${n}, 0.0, 0.0, 1.0)`, vec2: n => `vec4(${n}, 0.0, 1.0)`, vec3: n => `vec4(${n}, 1.0)`};
      return text.replace(/\bvoid\s+main\s*\(\s*(?:void\s*)?\)/, 'void pk_main_w()') + `\nvoid main() {\n  pk_main_w();\n${widen.map(w => `  pk_out_${w.k} = ${pad[w.type](w.n)};`).join('\n')}\n}\n`;
    };
    const fragment = parseStage(widenOutputs(core.flattenVaryings(prepare(stabilizeExponentialIntegral(esslFragment)), 'fragment')));
    // Each directive entry is indexed by shader output location, independent of buffer ID.
    const targets = parseTargets(opts.rawFragment, opts.fragmentComments);
    if (targets?.length > 8) throw problem('其他', 'More than eight color output slots');
    const output = outputLayout(collect(fragment, 'out'), targets);
    const outputByName = mapByName(output);
    const writes = targets ?? Array.from({length: Math.max(-1, ...output.map(item => item.location)) + 1},
      (_, location) => output.some(item => item.location === location) ? location : null);
    const presentation = !!opts.final;

    const resources = new Map();
    for (const item of [...collect(vertex, 'uniform'), ...collect(fragment, 'uniform')]) {
      if (resources.has(item.name) && !sameType(resources.get(item.name), item)) {
        throw problem('翻译器缺口', `Conflicting uniform declarations for ${item.name}`);
      }
      resources.set(item.name, item);
    }
    const samplerDecls = [...resources.values()].filter(item => /^[iu]?sampler/.test(item.type));
    const members = [...resources.values()].filter(item => !/^[iu]?sampler/.test(item.type));
    const frame = frameLayout(members);
    const customSamplers = new Set(opts.customSamplers);
    const samplers = samplerDecls.map(({name, type, count}, index) => {
      if (count || !/^(?:[iu]?sampler2D|sampler2DShadow)$/.test(type)) {
        throw problem('其他', `Unsupported sampler ${type} ${name}`);
      }
      const slot = index + 1; // Descriptor 0 in SPIR-V is reserved for PackFrame.
      return {name, type, group: 1, slot, textureBinding: 2 * slot, samplerBinding: 2 * slot + 1,
        ...classifySampler(name, customSamplers)};
    });
    const samplerByName = mapByName(samplers);
    const stageHeader = stage => {
      const declarations = collect(stage, 'uniform');
      const textures = declarations.map(item => samplerByName.get(item.name)).filter(Boolean)
        .map(item => `layout(set = 0, binding = ${item.slot}) uniform ${item.type} ${item.name};`);
      const {header, init} = frameHeader(frame.uniforms, new Set(declarations.map(item => item.name)));
      return {text: ['#version 450', header, ...new Set(textures)].join('\n') + '\n', init};
    };
    const vertexHeader = stageHeader(vertex), fragmentHeader = stageHeader(fragment);

    // Varyings the fragment never reads are dropped (WebGPU allows at most 16 inter-stage locations).
    const usedIn = item => (fragment.text || '').split(new RegExp('\\b' + item.name + '\\b')).length > 2;
    const linked = varyingLayout(collect(fragment, 'in').filter(usedIn));
    // WebGPU allows 16 inter-stage locations: pack small float varyings into shared vec4 slots when a program needs more.
    const packSlots = [];
    if (linked.reduce((n, item) => n + (item.columns ? item.columns.length : 1), 0) > 15) {
      const width = {float: 1, vec2: 2, vec3: 3, vec4: 4};
      for (const item of linked) {
        const w = !item.columns && width[item.type];
        if (!w) continue;
        // Components are laid out back to back, so two vec3 share a vec4 and a half.
        const parts = [];
        for (let k = 0; k < w; k++) {
          let slot = packSlots.find(x => x.modifiers === item.modifiers && x.used < 4);
          if (!slot) packSlots.push(slot = {modifiers: item.modifiers, used: 0, items: []});
          parts.push({slot, comp: 'xyzw'[slot.used++], src: w === 1 ? '' : '.' + 'xyzw'[k]});
        }
        item.packed = true; item.parts = parts;
      }
      let location = 0;
      for (const item of linked) { if (item.packed) continue; if (item.columns) { item.location = location; for (const column of item.columns) column.location = location++; } else item.location = location++; }
      packSlots.forEach((slot, i) => { slot.name = `s2_pk_${i}`; slot.location = location++; });
    }
    const packDecl = storage => packSlots.map(slot => `layout(location = ${slot.location}) ${slot.modifiers ? slot.modifiers + ' ' : ''}${storage} vec4 ${slot.name};`).join('\n');
    const linkedByName = mapByName(linked);
    const vertexOutputs = mapByName(collect(vertex, 'out'));
    for (const varying of linked) {
      const peer = vertexOutputs.get(varying.name);
      if (peer && !sameType(peer, varying)) throw problem('翻译器缺口', `Varying type mismatch for ${varying.name}`);
    }
    const attributes = collect(vertex, 'in');
    const vertexBody = rewrite(vertex, (storage, item) => {
      if (storage === 'uniform') return '';
      const varying = linkedByName.get(item.name);
      return storage === 'out' && varying && !varying.packed ? varyingDecl(varying, 'out') : `${itemDecl(item)};`;
    });
    const fragmentBody = rewrite(fragment, (storage, item) => {
      if (storage === 'uniform') return '';
      if (storage === 'in') return linkedByName.has(item.name) && !linkedByName.get(item.name).packed ? varyingDecl(linkedByName.get(item.name), 'in') : `${itemDecl(item)};`;
      const color = outputByName.get(item.name);
      return color.enabled ? interfaceDecl(color, 'out') : `${itemDecl(item)};`;
    });
    const packMain = /\bvoid\s+main\s*\(\s*(?:void\s*)?\)\s*\{/;
    if (esslVertex?.trim() && !packMain.test(vertexBody)) throw problem('翻译器缺口', 'Translated vertex shader has no main');
    const matrices = linked.filter(item => item.columns);
    const missing = linked.filter(item => !vertexOutputs.has(item.name));
    // Post vertex programs can restrict writes to one tile of an attachment. Give them
    // the four corners of a unit quad and preserve their clip position when requested.
    const packPosition = !!opts.packPosition && !!esslVertex?.trim();
    const vertexUV = packPosition ? 'vec2(float((gl_VertexIndex ^ (gl_VertexIndex >> 1)) & 1), float(gl_VertexIndex >> 1))'
      : 'vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2))';
    const vkVertex = vertexHeader.text + packDecl('out') + '\n' + missing.map(item => item.packed ? `${itemDecl(item)};` : varyingDecl(item, 'out')).join('\n') + '\n' +
      vertexBody.replace(packMain, 'void s2_fs_pack_vertex() {') + `
void main() {
  ${vertexHeader.init}
  vec2 s2_fs_uv = ${vertexUV};
  ${attributes.map(item => `${item.name} = ${defaultAttribute(item, false)};`).join('\n  ')}
  ${missing.map(item => `${item.name} = ${defaultAttribute(item, true)};`).join('\n  ')}
  ${esslVertex?.trim() ? 's2_fs_pack_vertex();' : ''}
  ${matrices.flatMap(item => item.columns.map((column, index) => `${column.name} = ${item.name}[${index}];`)).join('\n  ')}
  ${packSlots.map(slot => `${slot.name} = vec4(0.0);`).join('\n  ')}
  ${linked.filter(item => item.packed).flatMap(item => item.parts.map(x => `${x.slot.name}.${x.comp} = ${item.name}${x.src};`)).join('\n  ')}
  ${packPosition ? 'gl_Position.z = 0.0;' : 'gl_Position = vec4(s2_fs_uv * 2.0 - 1.0, 0.0, 1.0);'}
}
`;
    const unpack = linked.filter(item => item.packed).flatMap(item => item.parts.map(x => `\n  ${item.name}${x.src} = ${x.slot.name}.${x.comp};`));
    const restoreMatrices = matrices.map(item => `\n  ${item.name} = ${item.type}(${item.columns.map(column => column.name).join(', ')});`);
    const vkFragment = fragmentHeader.text + packDecl('in') + '\n' + fragmentBody.replace(packMain, match =>
      `${match}\n  ${fragmentHeader.init}${restoreMatrices.join('')}${unpack.join('')}`);
    function compile(source, stage, flipVertexY) {
      const spirv = core.glslToSpirv(tools.api, source, stage, stage === 'vertex' ? 'fullscreen.vert' : 'fullscreen.frag');
      // WebGL2 (opts.gl): GLSL ES 300 through SPIRV-Cross; no Y flip (GL texture and window origins are both bottom-left).
      if (opts.gl) return {source: core.spirvToEssl300(tools.api, spirv).source};
      try {
        return tools.xlat.translate(spirv, [], {flipVertexY, layout: 'split', glDepthRemap: false});
      } catch (error) {
        throw problem('翻译器缺口', `shaderxlat ${stage}: ${error.message}`);
      }
    }
    const compiledVertex = compile(vkVertex, 'vertex', true);
    const compiledFragment = compile(vkFragment, 'fragment', false);
    const stages = {vertex: compiledVertex, fragment: compiledFragment};
    const active = (group, binding) => opts.gl ? [] : Object.entries(stages).filter(([, shader]) => shader.bindings.some(slot =>
      slot.group === group && slot.binding === binding && slot.used)).map(([stage]) => stage);
    for (const sampler of samplers) {
      if (opts.gl) { // A fullscreen vertex shader can sample colortex and depth as well.
        const declaration = new RegExp('uniform\\s+(?:\\w+\\s+)?\\w*sampler\\w*\\s+' + sampler.name + '\\b');
        sampler.textureStages = Object.entries(stages).filter(([, shader]) => declaration.test(shader.source)).map(([stage]) => stage);
        sampler.samplerStages = [];
        continue;
      }
      sampler.textureStages = active(1, sampler.textureBinding);
      sampler.samplerStages = active(1, sampler.samplerBinding);
      // A texelFetch-only sampler may have a texture binding and no sampler binding in layout:auto.
    }
    const sampled = samplers.filter(item => item.textureStages.length);
    const ids = source => orderedIds(sampled.filter(item => item.source === source).map(item => item.id));
    const reads = {colortex: ids('colortex'), depthtex: ids('depthtex'),
      other: sampled.filter(item => item.source === 'other' || item.source === 'custom').map(item => item.name)};
    const flip = presentation ? [] : reads.colortex.filter(id => writes.includes(id));
    const layout = {
      vertexCount: packPosition ? 4 : 3, packPosition, presentation, writes, varyings: linked.map(({name, type, location, columns}) => ({name, type, location, locations: columns?.length ?? 1})),
      packFrame: {name: 'PackFrame', group: 0, binding: 0, byteLength: frame.size, stages: active(0, 0)},
      samplers,
    };
    return {vertex: compiledVertex, fragment: compiledFragment, reads, writes, flip, uniforms: frame.uniforms, layout, stubbed: [...stubbed]};
  }

  return {compileFullscreen, parseTargets, uniformTypes, frameLayout};
});
