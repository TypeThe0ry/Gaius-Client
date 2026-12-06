// Original Gaius code (MIT). Opt-in shader packs (GAIUS_SHADER2=1 builds), WebGL2 backend, step 1: terrain/water programs.
// Wraps the game's WebGL2 context (window.__gaiusWebGL, used by org.lwjgl.opengl.BrowserOpenGL): when a program is linked whose
// vertex source is the vanilla terrain shader, the pack's ESSL 300 program (GaiusShaderOverride.glPrograms, built by
// GaiusShader2Pack.load(files, {gl: true})) is linked instead. The game keeps binding its UBOs by vanilla block name
// (Globals, Projection, TerrainUniform, Fog, ChunkSection); the page owns the pkFrame block (binding point 15).
// If the pack program fails to compile/link the vanilla program is restored, so a broken pack never blanks the world.
(function (root) {
  "use strict";
  const FRAME_BINDING = 15;
  const SHADOW_BINDING = 14;
  const SHADOW_BATCH_BINDING = 13;
  const BATCH_BYTES = 256 * 16;
  const MAX_RECORDED = 4000;
  const state = {pairs: [], pairSeen: new Set(), installed: false, programs: new WeakMap(), shaders: new WeakMap(), swapped: new Set(), ubo: {}, unitTex: {}, activeUnit: 0, rec: [], frame: 0,
    mrtFbos: new Map(), currentPack: null, stats: {calls: {shaderSource: 0, attach: 0, link: 0}, probe: [], linked: 0, fallbacks: 0, errors: [], recorded: 0, replayed: 0, mrtAttached: 0}};
  const note = text => { if (state.stats.errors.length < 8) state.stats.errors.push(String(text).slice(0, 400)); };

  // The game's GL shaders are SPIRV-Cross output (names of blocks/functions are mangled), so terrain is recognised by structure:
  // the ChunkSection block {ivec3, float} plus the BLOCK vertex inputs (ivec2 light + vec2 uv + vec4 color + vec3 position).
  function isTerrain(vertex) {
    return /uniform\s+\w+\s*\{\s*(?:highp\s+)?ivec3\s+\w+\s*;\s*(?:highp\s+)?float\s+\w+\s*;\s*\}/.test(vertex) && /in\s+(?:highp\s+)?ivec2\s/.test(vertex) && /in\s+(?:highp\s+)?vec3\s/.test(vertex);
  }
  function isTranslucent(fragment) { return /TRANSLUCENT|OIT_ACCUM|translucent/i.test(fragment); }

  function install(gl) {
    if (state.installed || !gl || typeof gl.shaderSource !== "function") return false;
    state.installed = true; state.gl = gl;
    const orig = {
      shaderSource: gl.shaderSource.bind(gl), compileShader: gl.compileShader.bind(gl), attachShader: gl.attachShader.bind(gl),
      bindAttribLocation: gl.bindAttribLocation.bind(gl), linkProgram: gl.linkProgram.bind(gl), useProgram: gl.useProgram.bind(gl),
      drawElements: gl.drawElements.bind(gl), drawElementsInstanced: gl.drawElementsInstanced.bind(gl), bindBufferBase: gl.bindBufferBase.bind(gl),
      bindBufferRange: gl.bindBufferRange.bind(gl), bindTexture: gl.bindTexture.bind(gl), activeTexture: gl.activeTexture.bind(gl),
    };
    state.orig = orig;
    gl.shaderSource = function (shader, source) { state.stats.calls.shaderSource++; state.shaders.set(shader, {source}); return orig.shaderSource(shader, source); };
    gl.attachShader = function (program, shader) {
      const p = state.programs.get(program) || {shaders: [], attribs: new Map()}; state.programs.set(program, p);
      p.shaders.push(shader); return orig.attachShader(program, shader);
    };
    gl.bindAttribLocation = function (program, index, name) {
      const p = state.programs.get(program) || {shaders: [], attribs: new Map()}; state.programs.set(program, p);
      p.attribs.set(name, index); return orig.bindAttribLocation(program, index, name);
    };
    gl.linkProgram = function (program) {
      state.stats.calls.link++;
      const o = root.GaiusShaderOverride, rec = state.programs.get(program);
      if (!o || !o.gl || !o.glPrograms || !rec) return orig.linkProgram(program);
      const vs = rec.shaders.find(s => gl.getShaderParameter(s, gl.SHADER_TYPE) === gl.VERTEX_SHADER);
      const fs = rec.shaders.find(s => gl.getShaderParameter(s, gl.SHADER_TYPE) === gl.FRAGMENT_SHADER);
      const vsrc = vs && state.shaders.get(vs), fsrc = fs && state.shaders.get(fs);
      if (vsrc && (state.stats.samples = state.stats.samples || []).length < 3 && /in\s+(?:highp\s+)?ivec2\s/.test(vsrc.source)) state.stats.samples.push({vertex: vsrc.source.slice(0, 1800), terrain: isTerrain(vsrc.source)});
      if (state.stats.probe.length < 12) state.stats.probe.push({vs: !!vsrc, fs: !!fsrc, terrain: !!(vsrc && isTerrain(vsrc.source)), chunk: !!(vsrc && /ChunkSection/.test(vsrc.source)), head: vsrc ? vsrc.source.slice(0, 90).replace(/\n/g, " ") : "", hasPack: !!(o && o.glPrograms)});
      if (vsrc && fsrc && !state.pairSeen.has(vsrc.source)) { state.pairSeen.add(vsrc.source); state.pairs.push({vertex: vsrc.source, fragment: fsrc.source}); }
      const aux = vsrc && fsrc && !isTerrain(vsrc.source) && o.glAux && o.glAux.get(vsrc.source);
      if (aux) { aux.terrain = false; swap(program, rec, vs, fs, vsrc, fsrc, aux); return; }
      if (!vsrc || !fsrc || !isTerrain(vsrc.source)) return orig.linkProgram(program);
      const water = isTranslucent(fsrc.source) && !!o.glPrograms.water, pack = o.glPrograms[water ? "water" : "terrain"];
      if (pack) pack.terrain = !water;
      if (!pack) return orig.linkProgram(program);
      swap(program, rec, vs, fs, vsrc, fsrc, pack);
    };
    // Binding tables the shadow replay restores.
    gl.bindBufferBase = function (target, index, buffer) { if (target === gl.UNIFORM_BUFFER) state.ubo[index] = {buffer, offset: 0, size: 0}; return orig.bindBufferBase(target, index, buffer); };
    gl.bindBufferRange = function (target, index, buffer, offset, size) { if (target === gl.UNIFORM_BUFFER) state.ubo[index] = {buffer, offset, size}; return orig.bindBufferRange(target, index, buffer, offset, size); };
    gl.activeTexture = function (unit) { state.activeUnit = unit - gl.TEXTURE0; return orig.activeTexture(unit); };
    gl.bindTexture = function (target, texture) { if (target === gl.TEXTURE_2D) state.unitTex[state.activeUnit] = texture; return orig.bindTexture(target, texture); };
    gl.useProgram = function (program) {
      orig.useProgram(program);
      const pack = program && state.swapped.has(program) ? state.programs.get(program) : null;
      if (pack) packProgramActive(program, pack); else { if (state.currentPack) mrtOff(); state.currentPack = null; }
    };
    gl.drawElements = function (mode, count, type, offset) {
      if (state.currentPack && state.currentPack.terrain) record("e", [mode, count, type, offset]);
      return orig.drawElements(mode, count, type, offset);
    };
    gl.drawElementsInstanced = function (mode, count, type, offset, instances) {
      if (state.currentPack && state.currentPack.terrain) record("i", [mode, count, type, offset, instances]);
      return orig.drawElementsInstanced(mode, count, type, offset, instances);
    };
    const multiDraw = gl.getExtension("WEBGL_multi_draw");
    if (multiDraw?.multiDrawElementsWEBGL) {
      const draw = multiDraw.multiDrawElementsWEBGL.bind(multiDraw);
      orig.multiDrawElements = draw;
      multiDraw.multiDrawElementsWEBGL = function (mode, counts, countStart, type, offsets, offsetStart, count) {
        const pack = state.currentPack;
        if (pack?.terrain && root.GaiusShaderOverride?.glShadow) {
          try { recordMulti(pack, mode, counts, countStart, type, offsets, offsetStart, count); }
          catch (error) { note("record shadow batch: " + error.message); }
        }
        return draw(mode, counts, countStart, type, offsets, offsetStart, count);
      };
    }
    gl.__gaiusPackGl = state;
    return true;
  }

  // The game's shaders are SPIRV-Cross output: uniform blocks are named _uniform_00_NN and the game finds them by those names.
  // Map our vanilla-named blocks (Globals, Projection, ...) onto them by the members the vanilla block declares.
  const BLOCK_BY_FIRST_MEMBER = {CameraBlockPos: "Globals", ProjMat: "Projection", ModelViewMat: "TerrainUniform", FogColor: "Fog", ChunkPosition: "ChunkSection", ColorModulator: "DynamicTransforms"};
  function blockNameMap(...sources) {
    const map = {};
    for (const src of sources) {
      for (const m of src.matchAll(/layout\s*\(\s*std140\s*\)\s*uniform\s+(\w+)\s*\{\s*(?:highp\s+)?\w+\s+(\w+)\s*;/g)) {
        const canon = BLOCK_BY_FIRST_MEMBER[m[2]]; if (canon && !map[canon]) map[canon] = m[1];
      }
    }
    return map;
  }
  // Sampler uniforms are mangled the same way (_uniform_00_05...) and the game sets their texture units by those names: reuse them
  // for the pack's lightmap and block atlas. A missing vanilla name also skips the game's texture binding.
  const SAMPLER_DECLARATION = /\buniform\s+(?:highp\s+|mediump\s+|lowp\s+)?sampler2D\s+(\w+)\s*;/g;
  function renameSamplers(text, vanillaVertex, vanillaFragment) {
    const lightmap = [...vanillaVertex.matchAll(SAMPLER_DECLARATION)][0]?.[1];
    const atlas = [...vanillaFragment.matchAll(SAMPLER_DECLARATION)][0]?.[1];
    if (lightmap) text = text.replace(/\blightmap\b/g, lightmap);
    if (atlas) {
      // Both pack sampler names refer to the same atlas. Keep one declaration per stage.
      let declared = false;
      text = text.replace(SAMPLER_DECLARATION, (declaration, name) => {
        if (name !== "gtexture" && name !== "tex") return declaration;
        if (declared) return "";
        declared = true;
        return declaration;
      });
      if (declared) text = text.replace(/\b(?:gtexture|tex)\b/g, atlas);
    }
    return text;
  }
  function renameBlocks(text, map) {
    for (const [canon, mangled] of Object.entries(map)) text = text.replace(new RegExp("(uniform\\s+)" + canon + "\\b", "g"), "$1" + mangled);
    return text;
  }
  // The game batches terrain sections with ANGLE_multi_draw: the chunk position then comes from GaiusChunkSections[gl_DrawID]
  // (uniform gaius_BatchMode != 0) instead of the per-draw ChunkSection block. Give the pack vertex program the same lookup.
  function addBatchMode(text) {
    const m = /layout\s*\(\s*std140\s*\)\s*uniform\s+ChunkSection\s*\{\s*(?:highp\s+)?ivec3\s+(\w+)\s*;\s*(?:highp\s+)?float\s+(\w+)\s*;\s*\}\s*(\w+)\s*;/.exec(text);
    if (!m) return text;
    const [decl, a, b, inst] = m;
    let body = text.replace(decl, "@@DECL@@").split(inst + "." + a).join("gaius_chunkPosition()").split(inst + "." + b).join("gaius_chunkVisibility()");
    const helpers = decl + "\nlayout(std140) uniform GaiusChunkSections { highp ivec4 gaius_ChunkSections[256]; };\nuniform highp int gaius_BatchMode;\n" +
      "highp ivec3 gaius_chunkPosition() { return gaius_BatchMode != 0 ? gaius_ChunkSections[gl_DrawID].xyz : ivec3(" + inst + "." + a + "); }\n" +
      "highp float gaius_chunkVisibility() { return gaius_BatchMode != 0 ? intBitsToFloat(gaius_ChunkSections[gl_DrawID].w) : float(" + inst + "." + b + "); }\n";
    return body.replace("@@DECL@@", helpers).replace(/^(#version[^\n]*\n)/, "$1#extension GL_ANGLE_multi_draw : require\n");
  }
  const ATTRIBUTE_LOCATION = {iris_Position: 0, iris_Color: 1, iris_UV0: 2, iris_UV2: 3, iris_UV2i: 3};

  function swap(program, rec, vs, fs, vsrc, fsrc, pack) {
    const gl = state.gl, orig = state.orig;
    try {
      const names = blockNameMap(vsrc.source, fsrc.source); rec.blockNames = names;
      try {
        orig.shaderSource(vs, renameSamplers(renameBlocks(addBatchMode(pack.vertex), names), vsrc.source, fsrc.source)); orig.compileShader(vs);
        orig.shaderSource(fs, renameSamplers(renameBlocks(pack.fragment, names), vsrc.source, fsrc.source)); orig.compileShader(fs);
        // Pack attributes (iris_Position...) take the vertex-format locations of the vanilla block format.
        for (const [name, index] of Object.entries(ATTRIBUTE_LOCATION)) orig.bindAttribLocation(program, index, name);
        orig.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS) || !gl.getShaderParameter(vs, gl.COMPILE_STATUS) || !gl.getShaderParameter(fs, gl.COMPILE_STATUS)) {
          throw new Error("pack program rejected: " + (gl.getShaderInfoLog(vs) || "") + (gl.getShaderInfoLog(fs) || "") + (gl.getProgramInfoLog(program) || ""));
        }
      } finally {
        // Relinking another program must see the game's source on these shared shader objects.
        orig.shaderSource(vs, vsrc.source); orig.compileShader(vs);
        orig.shaderSource(fs, fsrc.source); orig.compileShader(fs);
      }
      const block = gl.getUniformBlockIndex(program, "pkFrame");
      rec.frameUbo = block !== gl.INVALID_INDEX;
      if (rec.frameUbo) gl.uniformBlockBinding(program, block, FRAME_BINDING);
      // Default units for samplers that have no matching vanilla uniform name.
      const previous = gl.getParameter(gl.CURRENT_PROGRAM);
      orig.useProgram(program);
      for (const [name, unit] of [["gtexture", 0], ["tex", 0], ["texture", 0], ["lightmap", 2]]) {
        const at = gl.getUniformLocation(program, name); if (at) gl.uniform1i(at, unit);
      }
      orig.useProgram(previous);
      rec.terrain = pack.terrain !== false; rec.extras = pack.extras || []; rec.pack = pack;
      rec.slots = colorOutputs(gl, program, pack.fragment);
      const sb = gl.getUniformBlockIndex(program, "pkShadow");
      rec.shadowUbo = sb !== gl.INVALID_INDEX;
      if (rec.shadowUbo) gl.uniformBlockBinding(program, sb, SHADOW_BINDING);
      orig.useProgram(program);
      for (const e of rec.extras) { const at = gl.getUniformLocation(program, e.name); if (at) gl.uniform1i(at, 8 + e.index); }
      orig.useProgram(previous);
      state.swapped.add(program); state.stats.linked++;
    } catch (error) {
      note(error && error.message || error);
      state.stats.fallbacks++;
      for (const [name, index] of rec.attribs) orig.bindAttribLocation(program, index, name);
      orig.linkProgram(program);
    }
  }

  function colorOutputs(gl, program, source) {
    const slots = new Set();
    for (const match of source.matchAll(/\bout\s+(?:(?:highp|mediump|lowp)\s+)?\w+\s+(\w+)\s*;/g)) {
      const slot = gl.getFragDataLocation(program, match[1]);
      if (slot >= 0) slots.add(slot);
    }
    return slots;
  }

  // ---- draw recording / MRT / pack textures / shadow replay ------------------------------------------------------------
  function record(kind, args, batchOffset) {
    if (state.rec.length >= MAX_RECORDED) return;
    const gl = state.gl;
    state.rec.push({kind, args, batchOffset, program: state.currentPackProgram, vao: gl.getParameter(gl.VERTEX_ARRAY_BINDING), elementBuffer: gl.getParameter(gl.ELEMENT_ARRAY_BUFFER_BINDING),
      ubo: Object.assign({}, state.ubo),
      tex0: state.unitTex[0] || null, tex2: state.unitTex[2] || null});
    state.stats.recorded++;
  }

  function recordMulti(pack, mode, counts, countStart, type, offsets, offsetStart, count) {
    if (count <= 0 || count > 256 || state.rec.length >= MAX_RECORDED) return;
    const gl = state.gl, program = state.currentPackProgram;
    if (pack.batchBinding === undefined) {
      const block = gl.getUniformBlockIndex(program, "GaiusChunkSections");
      pack.batchBinding = block === gl.INVALID_INDEX ? -1 : gl.getActiveUniformBlockParameter(program, block, gl.UNIFORM_BLOCK_BINDING);
    }
    const source = state.ubo[pack.batchBinding];
    if (!source?.buffer || source.size < BATCH_BYTES) return;
    const read = gl.getParameter(gl.COPY_READ_BUFFER_BINDING), write = gl.getParameter(gl.COPY_WRITE_BUFFER_BINDING);
    try {
      if (!state.batchBuffer) {
        state.batchBuffer = gl.createBuffer();
        const alignment = gl.getParameter(gl.UNIFORM_BUFFER_OFFSET_ALIGNMENT);
        state.batchStride = Math.ceil(BATCH_BYTES / alignment) * alignment;
        gl.bindBuffer(gl.COPY_WRITE_BUFFER, state.batchBuffer);
        gl.bufferData(gl.COPY_WRITE_BUFFER, state.batchStride * MAX_RECORDED, gl.DYNAMIC_DRAW);
      }
      const destination = state.rec.length * state.batchStride;
      gl.bindBuffer(gl.COPY_READ_BUFFER, source.buffer);
      gl.bindBuffer(gl.COPY_WRITE_BUFFER, state.batchBuffer);
      gl.copyBufferSubData(gl.COPY_READ_BUFFER, gl.COPY_WRITE_BUFFER, source.offset, destination, count * 16);
      // The game reuses both the section UBO ring and the JavaScript draw arrays.
      record("m", [mode, new Int32Array(counts.subarray(countStart, countStart + count)), 0, type,
        new Int32Array(offsets.subarray(offsetStart, offsetStart + count)), 0, count], destination);
      state.stats.recordedMulti = (state.stats.recordedMulti || 0) + count;
    } finally {
      gl.bindBuffer(gl.COPY_READ_BUFFER, read);
      gl.bindBuffer(gl.COPY_WRITE_BUFFER, write);
    }
  }

  function resources(o) {
    const gl = state.gl, r = state.res || (state.res = {});
    const size = o.glShadow ? o.glShadow.resolution : 1024;
    if (!r.depth || r.size !== size) {
      const prevTex = gl.getParameter(gl.TEXTURE_BINDING_2D);
      const mk = (internal, w, h) => { const t = gl.createTexture(); state.orig.bindTexture(gl.TEXTURE_2D, t); gl.texStorage2D(gl.TEXTURE_2D, 1, internal, w, h);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST); return t; };
      r.size = size; r.depth = mk(gl.DEPTH_COMPONENT32F, size, size); r.color = mk(gl.RGBA8, size, size);
      r.grey = mk(gl.RGBA8, 1, 1); gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, Uint8Array.of(128, 128, 128, 255));
      state.orig.bindTexture(gl.TEXTURE_2D, prevTex);
      r.fbo = gl.createFramebuffer(); const prev = gl.getParameter(gl.DRAW_FRAMEBUFFER_BINDING);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, r.fbo);
      gl.framebufferTexture2D(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, r.color, 0);
      gl.framebufferTexture2D(gl.DRAW_FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, r.depth, 0);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, prev);
      if (r.prog) gl.deleteProgram(r.prog);
      r.prog = r.progFor = r.progPack = null;
    }
    if (!r.shadowBuf) {
      // Keep the uploaded matrices alive while old pack programs finish drawing during reload.
      r.projBuf = gl.createBuffer(); r.termBuf = gl.createBuffer(); r.shadowBuf = gl.createBuffer();
    }
    const noise = o.gl ? o.noiseImage : null;
    if (r.noiseImage !== noise) {
      if (noise) uploadNoise(gl, r, noise);
      r.noiseImage = noise;
    }
    return r;
  }

  function uploadNoise(gl, r, image) {
    const {bindTexture} = state.orig;
    const previousTexture = gl.getParameter(gl.TEXTURE_BINDING_2D);
    const previousBuffer = gl.getParameter(gl.PIXEL_UNPACK_BUFFER_BINDING);
    const unpack = [gl.UNPACK_ROW_LENGTH, gl.UNPACK_SKIP_PIXELS, gl.UNPACK_SKIP_ROWS,
      gl.UNPACK_FLIP_Y_WEBGL, gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, gl.UNPACK_ALIGNMENT]
      .map(param => [param, gl.getParameter(param)]);
    if (!r.noise) r.noise = gl.createTexture();
    try {
      gl.bindBuffer(gl.PIXEL_UNPACK_BUFFER, null);
      for (const [param] of unpack) gl.pixelStorei(param, param === gl.UNPACK_ALIGNMENT ? 4 : 0);
      bindTexture(gl.TEXTURE_2D, r.noise);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, image.width, image.height, 0, gl.RGBA, gl.UNSIGNED_BYTE, image.rgba);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT);
    } finally {
      for (const [param, value] of unpack) gl.pixelStorei(param, value);
      gl.bindBuffer(gl.PIXEL_UNPACK_BUFFER, previousBuffer);
      bindTexture(gl.TEXTURE_2D, previousTexture);
    }
  }

  function textureFor(name, r) {
    if (/^shadowtex/.test(name)) return r.depth;
    if (name === "shadowcolor0") return r.color;
    if (name === "noisetex" && r.noiseImage) return r.noise;
    return r.grey;
  }

  /** A pack program became current: bind its extra textures (units 8+), attach MRT targets, expose the shadow block. */
  function packProgramActive(program, rec) {
    const gl = state.gl, o = root.GaiusShaderOverride, orig = state.orig;
    state.currentPack = rec; state.currentPackProgram = program;
    const r = resources(o), keep = state.activeUnit;
    for (const e of rec.extras || []) { orig.activeTexture(gl.TEXTURE0 + 8 + e.index); orig.bindTexture(gl.TEXTURE_2D, textureFor(e.name, r)); }
    orig.activeTexture(gl.TEXTURE0 + keep);
    if (rec.frameUbo || rec.shadowUbo) {
      const previous = gl.getParameter(gl.UNIFORM_BUFFER_BINDING);
      if (rec.frameUbo) {
        if (!state.frameBuffer || state.frameLayout !== o.frameLayout) updateFrameBuffer(o);
        if (state.frameBuffer) orig.bindBufferBase(gl.UNIFORM_BUFFER, FRAME_BINDING, state.frameBuffer);
      }
      if (rec.shadowUbo) {
        if (!r.shadowInitialized) {
          const post = root.GaiusShader2Post;
          const m = post.shadowMatrices(post.namedFrame(o.frame), o.glShadow?.halfPlane);
          gl.bindBuffer(gl.UNIFORM_BUFFER, r.shadowBuf);
          gl.bufferData(gl.UNIFORM_BUFFER, m.ubo, gl.DYNAMIC_DRAW);
          r.shadowInitialized = true;
        }
        orig.bindBufferBase(gl.UNIFORM_BUFFER, SHADOW_BINDING, r.shadowBuf);
      }
      gl.bindBuffer(gl.UNIFORM_BUFFER, previous);
    }
    mrtOff();
    if (o.glMrt) mrtOn(o.glMrt.buffers.length, rec.slots);
  }

  function mrtOn(count, slots) {
    const gl = state.gl, ext = gl.getExtension("EXT_color_buffer_float");
    const fbo = gl.getParameter(gl.DRAW_FRAMEBUFFER_BINDING);
    if (!ext || !fbo) return;
    const vp = gl.getParameter(gl.VIEWPORT), w = vp[2], h = vp[3];
    let m = state.mrtFbos.get(fbo);
    if (!m || m.w !== w || m.h !== h || m.count !== count) {
      const prevTex = gl.getParameter(gl.TEXTURE_BINDING_2D), textures = [];
      for (let i = 0; i < count; i++) {
        const t = gl.createTexture(); state.orig.bindTexture(gl.TEXTURE_2D, t); gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA16F, w, h);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.framebufferTexture2D(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT1 + i, gl.TEXTURE_2D, t, 0);
        textures.push(t);
      }
      state.orig.bindTexture(gl.TEXTURE_2D, prevTex);
      m = {w, h, count, textures, frame: -1}; state.mrtFbos.set(fbo, m);
      const o = root.GaiusShaderOverride; if (o) o.glMrtTextures = textures;
    }
    const attachments = Array.from({length: count + 1}, (_, i) => gl.COLOR_ATTACHMENT0 + i);
    const original = Array.from({length: gl.getParameter(gl.MAX_DRAW_BUFFERS)}, (_, i) => gl.getParameter(gl.DRAW_BUFFER0 + i));
    while (original.length > 1 && original.at(-1) === gl.NONE) original.pop();
    if (m.frame !== state.frame) {
      gl.drawBuffers(attachments);
      for (let i = 0; i < count; i++) gl.clearBufferfv(gl.COLOR, 1 + i, [0, 0, 0, 0]);
      m.frame = state.frame;
    }
    gl.drawBuffers(attachments.map((attachment, i) => slots.has(i) ? attachment : gl.NONE));
    state.mrtActive = {fbo, original};
    state.stats.mrtAttached++;
  }
  function mrtOff() {
    const active = state.mrtActive;
    if (!active) return;
    const gl = state.gl, bound = gl.getParameter(gl.DRAW_FRAMEBUFFER_BINDING);
    if (bound !== active.fbo) gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, active.fbo);
    gl.drawBuffers(active.original);
    if (bound !== active.fbo) gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, bound);
    state.mrtActive = null;
  }

  function buildShadowProgram(o, r, sample) {
    const gl = state.gl, orig = state.orig, g = o.glShadow;
    const vs = gl.createShader(gl.VERTEX_SHADER), fs = gl.createShader(gl.FRAGMENT_SHADER), p = gl.createProgram();
    const rec = state.programs.get(sample), names = (rec && rec.blockNames) || {}, inv = {};
    for (const [canon, mangled] of Object.entries(names)) inv[mangled] = canon;
    orig.shaderSource(vs, renameBlocks(state.batchBuffer ? addBatchMode(g.vertex) : g.vertex, names)); gl.compileShader(vs); orig.shaderSource(fs, renameBlocks(g.fragment, names)); gl.compileShader(fs);
    orig.attachShader(p, vs); orig.attachShader(p, fs);
    for (const [name, index] of Object.entries(ATTRIBUTE_LOCATION)) orig.bindAttribLocation(p, index, name);
    orig.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) { note("shadow program: " + (gl.getShaderInfoLog(vs) || "") + (gl.getShaderInfoLog(fs) || "") + (gl.getProgramInfoLog(p) || "")); return null; }
    // Same block bindings as the terrain program the game configured.
    const blocks = {};
    for (let i = 0, n = gl.getProgramParameter(sample, gl.ACTIVE_UNIFORM_BLOCKS); i < n; i++) { const nm = gl.getActiveUniformBlockName(sample, i); blocks[inv[nm] || nm] = gl.getActiveUniformBlockParameter(sample, i, gl.UNIFORM_BLOCK_BINDING); }
    for (let i = 0, n = gl.getProgramParameter(p, gl.ACTIVE_UNIFORM_BLOCKS); i < n; i++) {
      const raw = gl.getActiveUniformBlockName(p, i), name = inv[raw] || raw;
      if (name === "pkFrame") gl.uniformBlockBinding(p, i, FRAME_BINDING);
      else if (name === "pkShadow") gl.uniformBlockBinding(p, i, SHADOW_BINDING);
      else if (name === "GaiusChunkSections") gl.uniformBlockBinding(p, i, SHADOW_BATCH_BINDING);
      else if (blocks[name] !== undefined) gl.uniformBlockBinding(p, i, blocks[name]);
    }
    const previous = gl.getParameter(gl.CURRENT_PROGRAM);
    orig.useProgram(p);
    for (const [name, unit] of [["gtexture", 0], ["tex", 0], ["texture", 0], ["lightmap", 2]]) { const at = gl.getUniformLocation(p, name); if (at) gl.uniform1i(at, unit); }
    for (const e of g.extras || []) { const at = gl.getUniformLocation(p, e.name); if (at) gl.uniform1i(at, 8 + e.index); }
    orig.useProgram(previous);
    r.batchMode = gl.getUniformLocation(p, "gaius_BatchMode");
    r.shadowColorOutput = colorOutputs(gl, p, g.fragment).has(0);
    r.shadowBlocks = Object.fromEntries(Array.from({length: gl.getProgramParameter(p, gl.ACTIVE_UNIFORM_BLOCKS)}, (_, i) => {
      const raw = gl.getActiveUniformBlockName(p, i);
      return [inv[raw] || raw, {binding: gl.getActiveUniformBlockParameter(p, i, gl.UNIFORM_BLOCK_BINDING),
        bytes: gl.getActiveUniformBlockParameter(p, i, gl.UNIFORM_BLOCK_DATA_SIZE)}];
    }));
    return p;
  }

  function replay() {
    const gl = state.gl, o = root.GaiusShaderOverride, orig = state.orig, post = root.GaiusShader2Post, recs = state.rec;
    state.rec = [];
    if (!recs.length || !o || !o.glShadow || !post || !post.shadowMatrices) return;
    const r = resources(o), sample = recs[0].program;
    if (r.progFor !== sample || r.progPack !== o.glShadow || r.progBatch !== state.batchBuffer) {
      if (r.prog) gl.deleteProgram(r.prog);
      r.prog = buildShadowProgram(o, r, sample);
      r.progFor = sample; r.progPack = o.glShadow; r.progBatch = state.batchBuffer;
    }
    if (!r.prog) return;
    const m = post.shadowMatrices(post.namedFrame(o.frame), o.glShadow.halfPlane);
    r.shadowMatrices = m;
    const proj = new Float32Array(Math.max(16, (r.shadowBlocks.Projection?.bytes || 0) / 4)); proj.set(m.proj);
    const term = new Float32Array(Math.max(24, (r.shadowBlocks.TerrainUniform?.bytes || 0) / 4)); term.set(m.view, 0);
    const previousUbo = gl.getParameter(gl.UNIFORM_BUFFER_BINDING);
    gl.bindBuffer(gl.UNIFORM_BUFFER, r.projBuf); gl.bufferData(gl.UNIFORM_BUFFER, proj, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.UNIFORM_BUFFER, r.termBuf); gl.bufferData(gl.UNIFORM_BUFFER, term, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.UNIFORM_BUFFER, r.shadowBuf); gl.bufferData(gl.UNIFORM_BUFFER, m.ubo, gl.DYNAMIC_DRAW);
    r.shadowInitialized = true;
    // Save state the replay touches.
    const saved = {fbo: gl.getParameter(gl.DRAW_FRAMEBUFFER_BINDING), vp: gl.getParameter(gl.VIEWPORT), prog: gl.getParameter(gl.CURRENT_PROGRAM), vao: gl.getParameter(gl.VERTEX_ARRAY_BINDING),
      scissor: gl.isEnabled(gl.SCISSOR_TEST), blend: gl.isEnabled(gl.BLEND), cull: gl.isEnabled(gl.CULL_FACE), depth: gl.isEnabled(gl.DEPTH_TEST), depthFunc: gl.getParameter(gl.DEPTH_FUNC),
      depthMask: gl.getParameter(gl.DEPTH_WRITEMASK), colorMask: gl.getParameter(gl.COLOR_WRITEMASK), unit: state.activeUnit, tex0: state.unitTex[0] || null, tex2: state.unitTex[2] || null};
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, r.fbo); gl.drawBuffers([gl.COLOR_ATTACHMENT0]);
    gl.viewport(0, 0, r.size, r.size);
    gl.disable(gl.SCISSOR_TEST); gl.disable(gl.BLEND); gl.disable(gl.CULL_FACE); gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.depthMask(true); gl.colorMask(true, true, true, true);
    gl.clearBufferfv(gl.DEPTH, 0, [1]); gl.clearBufferfv(gl.COLOR, 0, [0, 0, 0, 0]);
    // A shadow fragment can discard masked fragments without writing shadowcolor0.
    if (!r.shadowColorOutput) gl.drawBuffers([gl.NONE]);
    orig.useProgram(r.prog);
    const extraUnits = new Map();
    for (const e of o.glShadow.extras || []) {
      const unit = 8 + e.index;
      orig.activeTexture(gl.TEXTURE0 + unit);
      extraUnits.set(unit, gl.getParameter(gl.TEXTURE_BINDING_2D));
      orig.bindTexture(gl.TEXTURE_2D, e.name === "noisetex" ? textureFor(e.name, r) : r.grey); // Avoid sampling the attachments being written.
    }
    const overrides = new Map();
    for (const [name, buffer] of [["Projection", r.projBuf], ["TerrainUniform", r.termBuf], ["pkShadow", r.shadowBuf], ["pkFrame", state.frameBuffer]]) {
      if (r.shadowBlocks[name] && buffer) overrides.set(r.shadowBlocks[name].binding, buffer);
    }
    const batch = r.shadowBlocks.GaiusChunkSections;
    const touched = [...overrides.keys()];
    if (batch) touched.push(batch.binding);
    const savedUbos = touched.map(i => [i, gl.getIndexedParameter(gl.UNIFORM_BUFFER_BINDING, i),
      gl.getIndexedParameter(gl.UNIFORM_BUFFER_START, i), gl.getIndexedParameter(gl.UNIFORM_BUFFER_SIZE, i)]);
    for (const [index, buffer] of overrides) orig.bindBufferBase(gl.UNIFORM_BUFFER, index, buffer);
    if (batch) orig.bindBufferRange(gl.UNIFORM_BUFFER, batch.binding, state.batchBuffer, 0, BATCH_BYTES);
    const validBuffers = new Map(), validTextures = new Map(), validVaos = new Map();
    const isLive = (seen, object, test) => {
      if (!object) return false;
      if (!seen.has(object)) seen.set(object, test.call(gl, object));
      return seen.get(object);
    };
    const liveTexture = texture => isLive(validTextures, texture, gl.isTexture) ? texture : null;
    for (const c of recs) {
      if (c.kind === "m" && !batch) continue;
      if ((c.vao && !isLive(validVaos, c.vao, gl.isVertexArray)) ||
          !isLive(validBuffers, c.elementBuffer, gl.isBuffer) || (c.tex0 && !liveTexture(c.tex0))) continue;
      for (const [index, b] of Object.entries(c.ubo)) {
        if (overrides.has(+index) || +index === batch?.binding) continue;
        if (b.size) orig.bindBufferRange(gl.UNIFORM_BUFFER, +index, b.buffer, b.offset, b.size); else orig.bindBufferBase(gl.UNIFORM_BUFFER, +index, b.buffer);
      }
      orig.activeTexture(gl.TEXTURE0); orig.bindTexture(gl.TEXTURE_2D, liveTexture(c.tex0));
      orig.activeTexture(gl.TEXTURE0 + 2); orig.bindTexture(gl.TEXTURE_2D, liveTexture(c.tex2));
      gl.bindVertexArray(c.vao);
      // The game can replace a VAO's physical index buffer between draw and replay.
      const currentElement = gl.getParameter(gl.ELEMENT_ARRAY_BUFFER_BINDING);
      if (currentElement !== c.elementBuffer) gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, c.elementBuffer);
      try {
        if (batch) gl.uniform1i(r.batchMode, c.kind === "m" ? 1 : 0);
        if (c.kind === "m") {
          orig.bindBufferRange(gl.UNIFORM_BUFFER, batch.binding, state.batchBuffer, c.batchOffset, BATCH_BYTES);
          orig.multiDrawElements(...c.args);
          state.stats.replayedMulti = (state.stats.replayedMulti || 0) + c.args[6];
        } else if (c.kind === "e") orig.drawElements(...c.args);
        else orig.drawElementsInstanced(...c.args);
        state.stats.replayed++;
      } finally {
        if (currentElement !== c.elementBuffer) gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, currentElement);
      }
    }
    // Restore.
    for (const [index, b] of Object.entries(state.ubo)) { if (b.size) orig.bindBufferRange(gl.UNIFORM_BUFFER, +index, b.buffer, b.offset, b.size); else orig.bindBufferBase(gl.UNIFORM_BUFFER, +index, b.buffer); }
    for (const [index, buffer, offset, size] of savedUbos) {
      if (size) orig.bindBufferRange(gl.UNIFORM_BUFFER, index, buffer, offset, size);
      else orig.bindBufferBase(gl.UNIFORM_BUFFER, index, buffer);
    }
    gl.bindBuffer(gl.UNIFORM_BUFFER, previousUbo);
    for (const [unit, texture] of extraUnits) { orig.activeTexture(gl.TEXTURE0 + unit); orig.bindTexture(gl.TEXTURE_2D, texture); }
    orig.activeTexture(gl.TEXTURE0); orig.bindTexture(gl.TEXTURE_2D, liveTexture(saved.tex0));
    orig.activeTexture(gl.TEXTURE0 + 2); orig.bindTexture(gl.TEXTURE_2D, liveTexture(saved.tex2));
    orig.activeTexture(gl.TEXTURE0 + saved.unit);
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, saved.fbo); gl.viewport(...saved.vp); orig.useProgram(saved.prog); gl.bindVertexArray(saved.vao);
    (saved.scissor ? gl.enable : gl.disable).call(gl, gl.SCISSOR_TEST); (saved.blend ? gl.enable : gl.disable).call(gl, gl.BLEND);
    (saved.cull ? gl.enable : gl.disable).call(gl, gl.CULL_FACE); (saved.depth ? gl.enable : gl.disable).call(gl, gl.DEPTH_TEST);
    gl.depthFunc(saved.depthFunc); gl.depthMask(saved.depthMask); gl.colorMask(...saved.colorMask);
  }

  // ---- post chain (prepare skipped / deferred / composite* / final) on WebGL2 ----------------------------------------------
  const POST_BINDING = 12;
  const BLIT_VS = "#version 300 es\nvoid main(){ vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }\n";
  const BLIT_FS = "#version 300 es\nprecision highp float;\nuniform sampler2D src;\nout vec4 o;\nvoid main(){ o = texelFetch(src, ivec2(gl_FragCoord.xy), 0); }\n";
  const RAW_DEPTH_FS = "#version 300 es\nprecision highp float;\nuniform highp sampler2D src;\nout vec4 o;\nvoid main(){ float z = texelFetch(src, ivec2(gl_FragCoord.xy), 0).r; o = vec4(z, z, z, 1.0); }\n";
  const SHADOW_READ_FS = "#version 300 es\nprecision highp float;\nuniform highp sampler2D src;\nout vec4 o;\nvoid main(){ float z = texelFetch(src, ivec2(gl_FragCoord.xy * vec2(textureSize(src, 0)) / 128.0), 0).r; o = vec4(z, z, z, 1.0); }\n";
  // Recover view Z from the GL window depth, then project it with the same
  // conventional projection the pack receives in gbufferProjection.
  const PACK_DEPTH_FS = `#version 300 es
precision highp float;
uniform highp sampler2D src;
uniform vec4 sceneZ, packZ;
out vec4 o;
void main() {
  float d = texelFetch(src, ivec2(gl_FragCoord.xy), 0).r;
  float ndc = d * 2.0 - 1.0;
  float denom = ndc * sceneZ.y - sceneZ.x;
  float depth = 1.0;
  bool reversed = sceneZ.x * sceneZ.w - sceneZ.y * sceneZ.z > 0.0;
  if ((reversed ? d > 0.0 : d < 1.0) && abs(denom) > 1e-8) {
    float z = (sceneZ.z - ndc * sceneZ.w) / denom;
    depth = clamp((packZ.x * z + packZ.z) / (packZ.y * z + packZ.w) * 0.5 + 0.5, 0.0, 1.0);
  }
  o = vec4(depth, depth, depth, 1.0);
}
`;

  function readColor(fbo, attachment, w, h, stride = 8) {
    const gl = state.gl, read = gl.getParameter(gl.READ_FRAMEBUFFER_BINDING), pbo = gl.getParameter(gl.PIXEL_PACK_BUFFER_BINDING);
    const pack = [gl.PACK_ROW_LENGTH, gl.PACK_SKIP_PIXELS, gl.PACK_SKIP_ROWS].map(p => [p, gl.getParameter(p)]);
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, fbo);
    const buffer = gl.getParameter(gl.READ_BUFFER);
    try {
      gl.readBuffer(attachment);
      const status = gl.checkFramebufferStatus(gl.READ_FRAMEBUFFER);
      if (status !== gl.FRAMEBUFFER_COMPLETE) return {status};
      const float = gl.getFramebufferAttachmentParameter(gl.READ_FRAMEBUFFER, attachment, gl.FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE) === gl.FLOAT;
      const pixels = float ? new Float32Array(w * h * 4).fill(NaN) : new Uint8Array(w * h * 4);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
      for (const [p] of pack) gl.pixelStorei(p, 0);
      gl.readPixels(0, 0, w, h, gl.RGBA, float ? gl.FLOAT : gl.UNSIGNED_BYTE, pixels);
      const min = [Infinity, Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity, -Infinity], sum = [0, 0, 0, 0];
      const at = (x, y, c) => pixels[(y * w + x) * 4 + c] / (float ? 1 : 255);
      const bands = [0, 0, 0], bandCount = [0, 0, 0];
      let n = 0, invalid = 0, zero = 0, edge = 0, belowClear = 0;
      for (let y = 0; y < h; y += stride) for (let x = 0; x < w; x += stride) {
        const rgba = sum.map((_, c) => at(x, y, c));
        if (!rgba.every(Number.isFinite)) { invalid++; continue; }
        rgba.forEach((v, c) => { min[c] = Math.min(min[c], v); max[c] = Math.max(max[c], v); sum[c] += v; });
        if (rgba.slice(0, 3).every(v => v === 0)) zero++;
        if (rgba[0] < 0.9999) belowClear++;
        const band = Math.floor(y * 3 / h);
        bands[band] += (rgba[0] + rgba[1] + rgba[2]) / 3; bandCount[band]++;
        if (x + 1 < w) edge += Math.abs(rgba[0] - at(x + 1, y, 0));
        n++;
      }
      const centerRows = [];
      for (let y = Math.max(0, (h >> 1) - 3); y < Math.min(h, (h >> 1) + 4); y++) {
        const rgb = [0, 0, 0];
        let valid = 0;
        for (let x = 0; x < w; x++) {
          const pixel = rgb.map((_, c) => at(x, y, c));
          if (!pixel.every(Number.isFinite)) continue;
          pixel.forEach((v, c) => { rgb[c] += v; });
          valid++;
        }
        centerRows.push({y, mean: rgb.map(v => valid ? v / valid : null), invalid: w - valid});
      }
      return {w, h, n, invalid, zero, belowClear, min, max, centerRows, mean: sum.map(v => v / n), edge: edge / n,
        bands: bands.map((v, i) => v / bandCount[i]), samples: [0.2, 0.5, 0.8].map(y => sum.map((_, c) => at(w >> 1, Math.floor(y * h), c)))};
    } finally {
      for (const [p, v] of pack) gl.pixelStorei(p, v);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo);
      gl.readBuffer(buffer); gl.bindFramebuffer(gl.READ_FRAMEBUFFER, read);
    }
  }

  function program(vsSrc, fsSrc, label) {
    const gl = state.gl, orig = state.orig;
    const vs = gl.createShader(gl.VERTEX_SHADER), fs = gl.createShader(gl.FRAGMENT_SHADER), p = gl.createProgram();
    orig.shaderSource(vs, vsSrc); gl.compileShader(vs); orig.shaderSource(fs, fsSrc); gl.compileShader(fs);
    orig.attachShader(p, vs); orig.attachShader(p, fs); orig.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) { note(label + ": " + (gl.getShaderInfoLog(vs) || "") + (gl.getShaderInfoLog(fs) || "") + (gl.getProgramInfoLog(p) || "")); return null; }
    return p;
  }

  function target(post, id, w, h) {
    const gl = state.gl;
    let t = post.targets.get(id);
    const o = root.GaiusShaderOverride, slot = o?.glMrt?.buffers.indexOf(id) ?? -1;
    const external = slot >= 0 ? o.glMrtTextures?.[slot] || null : null;
    // Pack reloads and world framebuffer recreation can replace the MRT texture without a resize.
    if (t && t.w === w && t.h === h && t.external === external) return t;
    if (t) {
      for (const fbo of t.fbos) gl.deleteFramebuffer(fbo);
      for (const tex of t.textures) if (tex !== t.external) gl.deleteTexture(tex);
    }
    const previousTex = gl.getParameter(gl.TEXTURE_BINDING_2D);
    const make = () => { const tex = gl.createTexture(); state.orig.bindTexture(gl.TEXTURE_2D, tex); gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA16F, w, h);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE); return tex; };
    const textures = [external || make(), make()];
    state.orig.bindTexture(gl.TEXTURE_2D, previousTex);
    t = {w, h, textures, fbos: textures.map(() => gl.createFramebuffer()), cur: 0, external};
    const previous = gl.getParameter(gl.DRAW_FRAMEBUFFER_BINDING);
    textures.forEach((tex, i) => { gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, t.fbos[i]); gl.framebufferTexture2D(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0); });
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, previous);
    post.targets.set(id, t);
    return t;
  }

  function packDepth(post, source, width, height, projection, packProjection) {
    if (!projection || projection.length !== 8 || !projection.every(Number.isFinite) ||
        projection[4] * projection[7] === projection[5] * projection[6]) return source;
    const gl = state.gl, orig = state.orig;
    if (!post.packDepthProgram) post.packDepthProgram = program(BLIT_VS, PACK_DEPTH_FS, "pack depth");
    if (!post.packDepthProgram) return source;
    let t = post.packDepth;
    if (!t || t.width !== width || t.height !== height) {
      if (t) { gl.deleteFramebuffer(t.fbo); gl.deleteTexture(t.texture); }
      t = post.packDepth = {width, height, texture: gl.createTexture(), fbo: gl.createFramebuffer()};
      orig.bindTexture(gl.TEXTURE_2D, t.texture);
      gl.texStorage2D(gl.TEXTURE_2D, 1, gl.R32F, width, height);
      for (const p of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, p, gl.NEAREST);
      for (const p of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, p, gl.CLAMP_TO_EDGE);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, t.fbo);
      gl.framebufferTexture2D(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t.texture, 0);
      gl.drawBuffers([gl.COLOR_ATTACHMENT0]);
      if (gl.checkFramebufferStatus(gl.DRAW_FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) {
        gl.deleteFramebuffer(t.fbo); gl.deleteTexture(t.texture); post.packDepth = null;
        note("pack depth framebuffer incomplete");
        return source;
      }
    }
    const p = post.packDepthProgram;
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, t.fbo);
    orig.useProgram(p); orig.activeTexture(gl.TEXTURE0); orig.bindTexture(gl.TEXTURE_2D, source);
    gl.bindSampler(0, post.depthSampler);
    gl.uniform1i(gl.getUniformLocation(p, "src"), 0);
    gl.uniform4f(gl.getUniformLocation(p, "sceneZ"), ...projection.slice(4));
    gl.uniform4f(gl.getUniformLocation(p, "packZ"), ...packProjection.slice(10, 12), ...packProjection.slice(14, 16));
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.bindSampler(0, null);
    return t.texture;
  }

  function endLevel(colorTex, depthTex, width, height, projection) {
    const gl = state.gl, o = root.GaiusShaderOverride, orig = state.orig, postMod = root.GaiusShader2Post;
    if (!gl || !o || !o.gl || !colorTex || !postMod || !postMod.frameValuesFor) return;
    mrtOff();
    if (!state.readbackPending && !o.glPost?.length) return;
    const post = state.post || (state.post = {targets: new Map(), progs: new Map(), vao: gl.createVertexArray(), ubo: gl.createBuffer(), sceneFbo: gl.createFramebuffer(), sceneTex: null});
    if (!gl.getExtension("EXT_color_buffer_float")) return;
    if (!post.depthSampler) {
      const sampler = post.depthSampler = gl.createSampler();
      for (const p of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.samplerParameteri(sampler, p, gl.NEAREST);
      for (const p of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.samplerParameteri(sampler, p, gl.CLAMP_TO_EDGE);
      gl.samplerParameteri(sampler, gl.TEXTURE_COMPARE_MODE, gl.NONE);
      post.noiseSampler = gl.createSampler();
      for (const p of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.samplerParameteri(post.noiseSampler, p, gl.NEAREST);
      for (const p of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.samplerParameteri(post.noiseSampler, p, gl.REPEAT);
    }
    const capture = state.readbackPending ? {frame: state.frame, projection, stages: []} : null;
    state.readbackPending = false;
    const saved = {draw: gl.getParameter(gl.DRAW_FRAMEBUFFER_BINDING), read: gl.getParameter(gl.READ_FRAMEBUFFER_BINDING), vp: gl.getParameter(gl.VIEWPORT), prog: gl.getParameter(gl.CURRENT_PROGRAM),
      vao: gl.getParameter(gl.VERTEX_ARRAY_BINDING), scissor: gl.isEnabled(gl.SCISSOR_TEST), blend: gl.isEnabled(gl.BLEND), cull: gl.isEnabled(gl.CULL_FACE), depth: gl.isEnabled(gl.DEPTH_TEST),
      depthMask: gl.getParameter(gl.DEPTH_WRITEMASK), colorMask: gl.getParameter(gl.COLOR_WRITEMASK), unit: state.activeUnit, ubo: state.ubo[POST_BINDING] || null,
      genericUbo: gl.getParameter(gl.UNIFORM_BUFFER_BINDING), units: [], samplers: []};
    for (let u = 0; u < 16; u++) {
      orig.activeTexture(gl.TEXTURE0 + u);
      saved.units.push(gl.getParameter(gl.TEXTURE_BINDING_2D));
      const sampler = gl.getParameter(gl.SAMPLER_BINDING);
      if (sampler) { saved.samplers.push([u, sampler]); gl.bindSampler(u, null); }
    }
    orig.activeTexture(gl.TEXTURE0 + saved.unit);
    try {
      const r = resources(o);
      gl.bindVertexArray(post.vao);
      gl.disable(gl.SCISSOR_TEST); gl.disable(gl.BLEND); gl.disable(gl.CULL_FACE); gl.disable(gl.DEPTH_TEST); gl.colorMask(true, true, true, true);
      gl.viewport(0, 0, width, height);
      // The scene color texture is also the presentation target of `final`.
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, post.sceneFbo); gl.framebufferTexture2D(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, colorTex, 0);
      if (capture) {
        capture.world = {scene: readColor(post.sceneFbo, gl.COLOR_ATTACHMENT0, width, height), mrt: {}};
        if (saved.draw) {
          gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, saved.draw);
          const type = gl.getFramebufferAttachmentParameter(gl.DRAW_FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE);
          const attached = type === gl.TEXTURE && gl.getFramebufferAttachmentParameter(gl.DRAW_FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.FRAMEBUFFER_ATTACHMENT_OBJECT_NAME);
          capture.world.depthAttachment = {type, sameAsInput: !!attached && attached === depthTex};
          gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, post.sceneFbo);
        }
        if (r.shadowMatrices) {
          if (!post.shadowRead) post.shadowRead = program(BLIT_VS, SHADOW_READ_FS, "shadow readback");
          if (post.shadowRead) {
            const t = target(post, -2, 128, 128);
            gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, t.fbos[0]); gl.drawBuffers([gl.COLOR_ATTACHMENT0]);
            gl.viewport(0, 0, 128, 128);
            orig.useProgram(post.shadowRead); orig.activeTexture(gl.TEXTURE0); orig.bindTexture(gl.TEXTURE_2D, r.depth);
            gl.uniform1i(gl.getUniformLocation(post.shadowRead, "src"), 0); gl.drawArrays(gl.TRIANGLES, 0, 3);
            capture.shadow = {size: r.size, view: Array.from(r.shadowMatrices.view), projection: Array.from(r.shadowMatrices.proj), blocks: r.shadowBlocks,
              colorOutput: r.shadowColorOutput, compareMode: gl.getTexParameter(gl.TEXTURE_2D, gl.TEXTURE_COMPARE_MODE),
              compareFunc: gl.getTexParameter(gl.TEXTURE_2D, gl.TEXTURE_COMPARE_FUNC),
              depth: readColor(t.fbos[0], gl.COLOR_ATTACHMENT0, 128, 128, 1)};
            gl.viewport(0, 0, width, height);
          }
        }
        for (let i = 0; i < (o.glMrtTextures || []).length; i++) {
          const id = o.glMrt.buffers[i], t = target(post, id, width, height);
          capture.world.mrt[id] = readColor(t.fbos[0], gl.COLOR_ATTACHMENT0, width, height);
        }
        if (depthTex) {
          if (!post.rawDepth) post.rawDepth = program(BLIT_VS, RAW_DEPTH_FS, "raw depth");
          if (post.rawDepth) {
            const t = target(post, -1, width, height);
            gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, t.fbos[0]); gl.drawBuffers([gl.COLOR_ATTACHMENT0]);
            orig.useProgram(post.rawDepth); orig.activeTexture(gl.TEXTURE0); orig.bindTexture(gl.TEXTURE_2D, depthTex);
            capture.world.depthInput = Object.fromEntries(["MIN_FILTER", "MAG_FILTER", "BASE_LEVEL", "MAX_LEVEL", "COMPARE_MODE"].map(name => [name, gl.getTexParameter(gl.TEXTURE_2D, gl["TEXTURE_" + name])]));
            gl.bindSampler(0, post.depthSampler);
            gl.uniform1i(gl.getUniformLocation(post.rawDepth, "src"), 0); gl.drawArrays(gl.TRIANGLES, 0, 3);
            gl.bindSampler(0, null);
            capture.world.rawDepth = readColor(t.fbos[0], gl.COLOR_ATTACHMENT0, width, height);
          }
        }
      }
      // colortex0 := scene color.
      if (!post.blit) post.blit = program(BLIT_VS, BLIT_FS, "blit");
      if (!post.blit) return;
      const t0 = target(post, 0, width, height);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, t0.fbos[t0.cur]); gl.drawBuffers([gl.COLOR_ATTACHMENT0]);
      orig.useProgram(post.blit); orig.activeTexture(gl.TEXTURE0); orig.bindTexture(gl.TEXTURE_2D, colorTex);
      gl.uniform1i(gl.getUniformLocation(post.blit, "src"), 0); gl.drawArrays(gl.TRIANGLES, 0, 3);
      if (capture) capture.colortex0 = readColor(t0.fbos[t0.cur], gl.COLOR_ATTACHMENT0, width, height);
      orig.activeTexture(gl.TEXTURE0); orig.bindTexture(gl.TEXTURE_2D, r.grey); // never leave the scene color bound while rendering into it (feedback loop)
      for (const t of post.targets.values()) if (t.external) t.cur = 0;
      const values = postMod.frameValuesFor(width, height, projection);
      if (r.shadowMatrices) {
        const ubo = r.shadowMatrices.ubo;
        [values.shadowModelView, values.shadowProjection, values.shadowModelViewInverse, values.shadowProjectionInverse] =
          [ubo.subarray(0, 16), ubo.subarray(16, 32), ubo.subarray(32, 48), ubo.subarray(48, 64)];
      }
      const stages = (o.glPost || []).filter(x => x.name !== "prepare").slice(0, state.postLimit);
      const depth = depthTex && stages.some(s => s.compiled.reads.depthtex.length)
        ? packDepth(post, depthTex, width, height, projection, values.gbufferProjection) : depthTex;
      if (capture && depth !== depthTex) capture.world.packDepth = readColor(post.packDepth.fbo, gl.COLOR_ATTACHMENT0, width, height);
      for (const stage of stages) {
        const c = stage.compiled, L = c.layout;
        let linked = post.progs.get(stage);
        if (linked === undefined) {
          const prog = program(c.vertex.source, c.fragment.source, "post " + stage.name);
          linked = prog ? {prog, slots: colorOutputs(gl, prog, c.fragment.source)} : null;
          post.progs.set(stage, linked);
        }
        if (!linked || !linked.slots.size) continue;
        const {prog, slots} = linked;
        orig.useProgram(prog);
        for (let u = 0; u < 16; u++) { orig.activeTexture(gl.TEXTURE0 + u); orig.bindTexture(gl.TEXTURE_2D, r.grey); }
        const writes = L.writes.map((id, i) => slots.has(i) ? id : null), flips = [];
        if (L.presentation ? !slots.has(0) : !writes.some(id => id != null)) continue;
        if (L.presentation) { gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, post.sceneFbo); gl.drawBuffers([gl.COLOR_ATTACHMENT0]); }
        else {
          // One framebuffer per written target: attach each written buffer to its own attachment slot of a scratch FBO.
          if (!post.multi) post.multi = gl.createFramebuffer();
          gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, post.multi);
          const draw = [];
          for (let i = 0; i < (post.multiCount || 0); i++) gl.framebufferTexture2D(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT0 + i, gl.TEXTURE_2D, null, 0);
          post.multiCount = writes.length;
          writes.forEach((id, i) => {
            if (id === null || id === undefined) { draw.push(gl.NONE); return; }
            const t = target(post, id, width, height), idx = c.flip.includes(id) ? 1 - t.cur : t.cur;
            gl.framebufferTexture2D(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT0 + i, gl.TEXTURE_2D, t.textures[idx], 0); draw.push(gl.COLOR_ATTACHMENT0 + i); if (c.flip.includes(id)) flips.push(t);
          });
          gl.drawBuffers(draw);
        }
        // PackFrame block.
        const bytes = postMod.fillUniforms({packFrame: L.packFrame, uniforms: c.uniforms, packPosition: L.packPosition}, values);
        gl.bindBuffer(gl.UNIFORM_BUFFER, post.ubo); gl.bufferData(gl.UNIFORM_BUFFER, new Uint8Array(bytes), gl.DYNAMIC_DRAW);
        orig.bindBufferBase(gl.UNIFORM_BUFFER, POST_BINDING, post.ubo);
        const blk = gl.getUniformBlockIndex(prog, "PackFrame"); if (blk !== gl.INVALID_INDEX) gl.uniformBlockBinding(prog, blk, POST_BINDING);
        // Samplers on units 0..: colortex, depthtex (scene depth), pack textures.
        let unit = 0;
        for (const s of L.samplers) {
          if (!s.textureStages.length) continue;
          let tex = r.grey;
          if (s.source === "colortex") { const t = target(post, s.id, width, height); tex = t.textures[t.cur]; }
          else if (s.source === "depthtex" && depth) tex = depth;
          else if (s.source === "other") tex = textureFor(s.name, r);
          orig.activeTexture(gl.TEXTURE0 + unit); orig.bindTexture(gl.TEXTURE_2D, tex);
          if (s.source === "depthtex" && depth) gl.bindSampler(unit, post.depthSampler);
          if (s.source === "other" && s.name === "noisetex") gl.bindSampler(unit, post.noiseSampler);
          const at = gl.getUniformLocation(prog, s.name); if (at) gl.uniform1i(at, unit);
          unit++;
        }
        gl.drawArrays(L.packPosition ? gl.TRIANGLE_FAN : gl.TRIANGLES, 0, L.vertexCount || 3);
        for (let u = 0; u < unit; ++u) gl.bindSampler(u, null);
        for (const t of flips) t.cur = 1 - t.cur;
        if (capture) {
          const outputs = {};
          if (L.presentation) outputs.scene = readColor(post.sceneFbo, gl.COLOR_ATTACHMENT0, width, height);
          else writes.forEach((id, i) => { if (id != null) outputs[id] = readColor(post.multi, gl.COLOR_ATTACHMENT0 + i, width, height); });
          capture.stages.push({name: stage.name, outputs});
        }
        state.stats.postPasses = (state.stats.postPasses || 0) + 1;
      }
      state.stats.postFrames = (state.stats.postFrames || 0) + 1;
    } catch (error) { note("post: " + (error && error.message || error)); if (capture) capture.error = String(error); }
    finally {
      if (capture) state.readback = capture;
      for (const [u, texture] of saved.units.entries()) { orig.activeTexture(gl.TEXTURE0 + u); orig.bindTexture(gl.TEXTURE_2D, texture); }
      for (const [u, sampler] of saved.samplers) gl.bindSampler(u, sampler);
      orig.activeTexture(gl.TEXTURE0 + saved.unit);
      if (saved.ubo) { if (saved.ubo.size) orig.bindBufferRange(gl.UNIFORM_BUFFER, POST_BINDING, saved.ubo.buffer, saved.ubo.offset, saved.ubo.size); else orig.bindBufferBase(gl.UNIFORM_BUFFER, POST_BINDING, saved.ubo.buffer); }
      else orig.bindBufferBase(gl.UNIFORM_BUFFER, POST_BINDING, null);
      gl.bindBuffer(gl.UNIFORM_BUFFER, saved.genericUbo);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, saved.draw); gl.bindFramebuffer(gl.READ_FRAMEBUFFER, saved.read); gl.viewport(...saved.vp);
      orig.useProgram(saved.prog); gl.bindVertexArray(saved.vao);
      (saved.scissor ? gl.enable : gl.disable).call(gl, gl.SCISSOR_TEST); (saved.blend ? gl.enable : gl.disable).call(gl, gl.BLEND);
      (saved.cull ? gl.enable : gl.disable).call(gl, gl.CULL_FACE); (saved.depth ? gl.enable : gl.disable).call(gl, gl.DEPTH_TEST);
      gl.depthMask(saved.depthMask); gl.colorMask(...saved.colorMask);
    }
  }

  function updateFrameBuffer(o) {
    const gl = state.gl, bytes = o.frameBytes?.(gl.drawingBufferWidth, gl.drawingBufferHeight);
    if (!bytes) return;
    if (!state.frameBuffer) state.frameBuffer = gl.createBuffer();
    const previous = gl.getParameter(gl.UNIFORM_BUFFER_BINDING);
    gl.bindBuffer(gl.UNIFORM_BUFFER, state.frameBuffer);
    gl.bufferData(gl.UNIFORM_BUFFER, new Uint8Array(bytes), gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.UNIFORM_BUFFER, previous);
    state.frameLayout = o.frameLayout;
  }

  // pkFrame: one page-owned UBO updated every animation frame (Iris builtin + custom uniforms, same values as the WebGPU path).
  function tick() {
    const gl = state.gl, o = root.GaiusShaderOverride;
    if (gl && o && o.gl && o.frameBytes && state.swapped.size) {
      try { updateFrameBuffer(o); } catch (error) { note(error && error.message || error); }
    }
    if (state.swapped.size) { try { replay(); } catch (error) { note("replay: " + (error && error.message || error)); state.rec = []; } }
    state.frame++;
    root.requestAnimationFrame(tick);
  }

  let attempts = 0;
  function connect() {
    if (install(root.__gaiusWebGL)) { root.requestAnimationFrame(tick); return; }
    if (++attempts < 3000) setTimeout(connect, 50);
  }
  root.GaiusShader2Gl = {vanillaPairs: () => state.pairs, endLevel, state: () => ({installed: state.installed, swapped: state.swapped.size, ...state.stats}),
    requestReadback: () => { state.readback = null; state.readbackPending = true; }, readback: () => state.readback,
    postStages: () => (root.GaiusShaderOverride?.glPost || []).filter(x => x.name !== "prepare").map(x => x.name),
    setPostLimit: limit => { state.postLimit = limit; },
    install, FRAME_BINDING};
  connect();
})(typeof globalThis !== "undefined" ? globalThis : this);
