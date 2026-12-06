// Original Gaius code (MIT). Opt-in shader packs (GAIUS_SHADER2=1 builds): the page side of the pack compiler.
// Owns globalThis.GaiusShaderOverride (read by the game: active/program/tagRevision/blockTable/files/request) and runs
//   Java (translator, in-game)  ESSL 300  ->  GaiusShader2Core (this page)  ->  WGSL  ->  pipeline overrides.
// Requires GaiusShader2Core (pack-core.js), window.__gaiusShaderToolchain (shaderc) and GaiusWebGpu.translator.
(function (root) {
  "use strict";
  const PROGRAMS = {
    terrain: {base: ["gbuffers_terrain", "gbuffers_basic", "gbuffers_textured"], pipelines: ["solid_terrain_multidraw", "cutout_terrain_multidraw"]},
    water: {base: ["gbuffers_water", "gbuffers_terrain", "gbuffers_basic"], pipelines: ["translucent_terrain_multidraw"]},
  };
  // Non-terrain pack programs and the vanilla pipelines (by label) they replace. Each pipeline is compiled against its own interface.
  const AUX = {
    sky: {base: ["gbuffers_skybasic"], match: /^minecraft:pipeline\/sky$/},
    celestial: {base: ["gbuffers_skytextured"], match: /^minecraft:pipeline\/celestial$/},
    particles: {base: ["gbuffers_textured", "gbuffers_basic"], match: /^minecraft:pipeline\/(opaque|translucent)_particle$/},
    entities: {base: ["gbuffers_entities", "gbuffers_basic"], match: /^minecraft:pipeline\/(?!entity_outline)(entity_|item_entity_|armor_|eyes|energy_swirl)/},
    hand: {base: ["gbuffers_hand"], match: /^minecraft:pipeline\/(?!entity_outline)(entity_|item_entity_)/, suffix: "|hand"},
  };
  const O = {
    P: {}, files: {}, rev: -1, table: "", request: null, ready: false, log: [], errors: [],
    pending: null,
    active() { return this.rev >= 0; },
    program(name) { return this.P[name] || null; },
    tagRevision() { return this.rev; },
    blockTable() { return this.table; },
    onTranslated(name, vertex, fragment, notes, errors, comments) {
      if (this.pending) this.pending.deliver(name, vertex, fragment, notes, errors, comments);
    },
  };
  root.GaiusShaderOverride = O;

  function blockTable(properties) {
    const names = [], ids = [];
    for (const line of properties.split(/\r?\n/)) {
      const m = /^block\.(\d+)\s*=\s*(.*)$/.exec(line.trim()); if (!m) continue;
      ids.push(Number(m[1])); const idx = ids.length;
      for (const tok of m[2].split(/\s+/)) {
        if (!tok || tok[0] === "#" || tok[0] === "%" || /^\d/.test(tok)) continue;
        const parts = tok.split(":");
        names.push((parts.length >= 2 && !parts[1].includes("=") ? parts[0] + ":" + parts[1] : "minecraft:" + parts[0]) + "=" + idx);
      }
    }
    return {ids, table: names.join(";")};
  }

  /**
   * files: {path: text} of the pack ("shaders/..."). Resolves when the override programs are installed;
   * the caller then reloads resources (F3+T) so pipelines and the mesh table are rebuilt with them.
   */
  function normalise(files) {
    const out = {};
    const entries = files instanceof Map ? files.entries() : Object.entries(files);
    for (const [name, text] of entries) out[name.startsWith("shaders/") ? name : "shaders/" + name] = text;
    return out;
  }


  /** shaders.properties `program.[dim/]name.enabled = OPTION && !OTHER`: a program is skipped when the expression is false.
   *  An option counts as on when some shader file carries an uncommented `#define OPTION`; anything the evaluator does not understand keeps the program on. */
  function programEnabled(files, dim, name) {
    const props = files["shaders/shaders.properties"] || "";
    let expr = null;
    for (const m of props.matchAll(/^[ \t]*program\.(?:([\w-]+)\/)?([\w]+)\.enabled[ \t]*=[ \t]*(.+?)[ \t]*$/gm)) {
      if (m[2] === name && (!m[1] || m[1] === dim) && (expr === null || m[1] === dim)) expr = m[3];
    }
    if (expr === null) return true;
    const all = Object.values(files).filter(t => typeof t === "string").join("\n");
    const defined = n => new RegExp("^[ \\t]*#[ \\t]*define[ \\t]+" + n + "\\b", "m").test(all);
    const toks = expr.match(/&&|\|\||!|\(|\)|[A-Za-z_]\w*|\S/g) || [];
    let i = 0, unknown = false;
    const primary = () => {
      const t = toks[i++];
      if (t === "!") return !primary();
      if (t === "(") { const v = or(); if (toks[i] === ")") i++; else unknown = true; return v; }
      if (t && /^[A-Za-z_]/.test(t)) return defined(t);
      unknown = true; return true;
    };
    const and = () => { let v = primary(); while (toks[i] === "&&") { i++; const r = primary(); v = v && r; } return v; };
    const or = () => { let v = and(); while (toks[i] === "||") { i++; const r = and(); v = v || r; } return v; };
    const value = or();
    return unknown || i < toks.length ? true : value;
  }

  /** Minimal PNG reader (8/16 bit gray, gray+alpha, RGB, RGBA, palette; no interlace) -> RGBA8 the way the packs read their noise maps:
   *  gray -> (v,0,0,1), gray+alpha -> (v,a,0,1) (R8/RG8 textures), RGB(A) as is. */
  async function decodePng(bytes) {
    const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (dv.getUint32(0) !== 0x89504e47 || dv.getUint32(4) !== 0x0d0a1a0a) throw new Error("not a PNG");
    let w = 0, h = 0, depth = 8, type = 6, interlace = 0, plte = null; const idat = [];
    for (let at = 8; at + 8 <= bytes.length;) {
      const len = dv.getUint32(at), name = String.fromCharCode(bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]), body = bytes.subarray(at + 8, at + 8 + len);
      if (name === "IHDR") { w = dv.getUint32(at + 8); h = dv.getUint32(at + 12); depth = bytes[at + 16]; type = bytes[at + 17]; interlace = bytes[at + 20]; }
      else if (name === "PLTE") plte = body; else if (name === "IDAT") idat.push(body); else if (name === "IEND") break;
      at += 12 + len;
    }
    if (interlace || ![8, 16].includes(depth) && type !== 3 || !w || !h || w * h > 4096 * 4096) throw new Error("unsupported PNG (interlaced/bit depth)");
    const joined = new Uint8Array(idat.reduce((n, c) => n + c.length, 0)); let o = 0; for (const c of idat) { joined.set(c, o); o += c.length; }
    const raw = new Uint8Array(await new Response(new Blob([joined]).stream().pipeThrough(new DecompressionStream("deflate"))).arrayBuffer());
    const channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[type], bpp = Math.max(1, channels * depth / 8), stride = w * channels * depth / 8;
    const img = new Uint8Array(h * stride);
    for (let y = 0; y < h; y++) {
      const f = raw[y * (stride + 1)], src = y * (stride + 1) + 1, dst = y * stride;
      for (let x = 0; x < stride; x++) {
        const a = x >= bpp ? img[dst + x - bpp] : 0, b = y ? img[dst - stride + x] : 0, c = x >= bpp && y ? img[dst - stride + x - bpp] : 0;
        let p = 0;
        if (f === 2) p = b; else if (f === 1) p = a; else if (f === 3) p = (a + b) >> 1;
        else if (f === 4) { const pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c); p = pa <= pb && pa <= pc ? a : pb <= pc ? b : c; }
        img[dst + x] = (raw[src + x] + p) & 255;
      }
    }
    const rgba = new Uint8Array(w * h * 4), px = depth / 8;
    for (let i = 0; i < w * h; i++) {
      const at = i * channels * px, v = k => img[at + k * px];
      let r, g = 0, bl = 0, a = 255;
      if (type === 0) r = v(0); else if (type === 4) { r = v(0); g = v(1); } else if (type === 3) { const k = img[at] * 3; r = plte[k]; g = plte[k + 1]; bl = plte[k + 2]; }
      else { r = v(0); g = v(1); bl = v(2); if (type === 6) a = v(3); }
      rgba.set([r, g, bl, a], i * 4);
    }
    return {width: w, height: h, rgba};
  }

  // Pack-owned textures for bind group 2 (see glue-mrt extraGroup): a cleared shadow depth map and neutral color/noise maps.
  let extraRes = null;
  function ensureExtras() {
    const dev = root.GaiusWebGpu && root.GaiusWebGpu.device;
    if (!dev) return null;
    if (extraRes && extraRes.device === dev && extraRes.size === (O.shadowRes || 2048)) return extraRes;
    const size = O.shadowRes || 2048;
    const depth = dev.createTexture({label: "gaius pack shadowtex", size: [size, size], format: "depth32float", usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_SRC});
    const enc = dev.createCommandEncoder();
    enc.beginRenderPass({colorAttachments: [], depthStencilAttachment: {view: depth.createView(), depthLoadOp: "clear", depthClearValue: 1, depthStoreOp: "store"}}).end();
    dev.queue.submit([enc.finish()]);
    const solid = (r, g, b, label) => {
      const t = dev.createTexture({label, size: [1, 1], format: "rgba8unorm", usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST});
      dev.queue.writeTexture({texture: t}, Uint8Array.of(r, g, b, 255), {bytesPerRow: 4}, [1, 1]);
      return t;
    };
    const shadowColor = dev.createTexture({label: "gaius pack shadowcolor0", size: [size, size], format: "rgba8unorm", usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING});
    const white = solid(255, 255, 255, "gaius pack shadowcolor");
    let grey = solid(128, 128, 128, "gaius pack noisetex");
    if (O.noiseImage) {
      const n = O.noiseImage;
      grey = dev.createTexture({label: "gaius pack noisetex", size: [n.width, n.height], format: "rgba8unorm", usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST});
      dev.queue.writeTexture({texture: grey}, n.rgba, {bytesPerRow: n.width * 4}, [n.width, n.height]);
    }
    const cmp = dev.createSampler({compare: "less", minFilter: "linear", magFilter: "linear"});
    const nearest = dev.createSampler({minFilter: "nearest", magFilter: "nearest"});
    const linear = dev.createSampler({minFilter: "linear", magFilter: "linear", addressModeU: "repeat", addressModeV: "repeat"});
    const identity = new Float32Array(64); for (let m = 0; m < 4; m++) for (let i = 0; i < 4; i++) identity[m * 16 + i * 5] = 1;
    const shadowUbo = dev.createBuffer({label: "gaius pack shadow matrices", size: 256, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST});
    dev.queue.writeBuffer(shadowUbo, 0, identity);
    const shadowView = depth.createView({aspect: "depth-only"});
    const customUbo = O.frameLayout ? dev.createBuffer({label: "gaius pack frame uniforms", size: O.frameLayout.size, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST}) : null;
    extraRes = {device: dev, size, customUbo, depth, depthAttach: depth.createView(), colorAttach: shadowColor.createView(), shadowUbo, shadow: {view: shadowView, sampler: cmp},
      shadowtex0: {view: shadowView, sampler: cmp}, shadowtex1: {view: shadowView, sampler: cmp},
      shadowcolor0: {view: shadowColor.createView(), sampler: linear}, noisetex: {view: grey.createView(), sampler: linear, nearestRepeat: dev.createSampler({minFilter: "nearest", magFilter: "nearest", addressModeU: "repeat", addressModeV: "repeat"})}, color: {view: grey.createView(), sampler: linear},
      nearest};
    // sampler2D-typed shadowtex (Miniature) is bound with a non-filtering sampler: layout says so for non-shadow, non-color extras.
    extraRes.plain = {view: shadowView, sampler: nearest};
    return extraRes;
  }
  /** Per-frame values of the pkFrame UBO (builtin Iris uniforms the page owns + the pack's custom uniforms) the gbuffers programs read. */
  O.updateCustom = function (w, h) {
    const lay = O.frameLayout, post = root.GaiusShader2Post;
    if (!lay || !post || !post.frameValues) return;
    const res = ensureExtras();
    if (!res || !res.customUbo) return;
    const values = post.frameValues(post.namedFrame(O.frame), w, h);
    if (O.custom) {
      try { Object.assign(values, O.custom.evaluate(Object.assign({}, values, {frameTime: values.frameTime}))); } catch (error) { O.customError = String(error && error.message || error); }
    }
    const bytes = new ArrayBuffer(lay.size), f32 = new Float32Array(bytes), i32 = new Int32Array(bytes);
    for (const e of lay.entries) {
      let v = values[e.name]; if (v === undefined) v = e.default;
      const at = e.offset / 4, isInt = /^(int|uint|bool|ivec)/.test(e.type);
      const put = (i, x) => { (isInt ? i32 : f32)[at + i] = typeof x === "boolean" ? +x : (+x || 0); };
      if (Array.isArray(v) || ArrayBuffer.isView(v)) for (let i = 0; i < v.length && i < 4; i++) put(i, v[i]); else put(0, v);
    }
    res.device.queue.writeBuffer(res.customUbo, 0, bytes);
  };
  /** pkFrame contents for the WebGL2 path (same values as updateCustom, as an ArrayBuffer). */
  O.frameBytes = function (w, h) {
    const lay = O.frameLayout, post = root.GaiusShader2Post;
    if (!lay || !post || !post.frameValues) return null;
    const values = post.frameValues(post.namedFrame(O.frame), w, h);
    if (O.custom) { try { Object.assign(values, O.custom.evaluate(Object.assign({}, values, {frameTime: values.frameTime}))); } catch (error) { O.customError = String(error && error.message || error); } }
    const bytes = new ArrayBuffer(lay.size), f32 = new Float32Array(bytes), i32 = new Int32Array(bytes);
    for (const e of lay.entries) {
      let v = values[e.name]; if (v === undefined) v = e.default;
      const at = e.offset / 4, isInt = /^(int|uint|bool|ivec)/.test(e.type);
      const put = (i, x) => { (isInt ? i32 : f32)[at + i] = typeof x === "boolean" ? +x : (+x || 0); };
      if (Array.isArray(v) || ArrayBuffer.isView(v)) for (let i = 0; i < v.length && i < 4; i++) put(i, v[i]); else put(0, v);
    }
    return bytes;
  };
  O.extraResources = function () {
    const r = ensureExtras();
    if (!r) return null;
    return r;
  };

  async function load(files, options) {
    options = options || {};
    if (!options.debugExpr && root.__gaiusPackDebugExpr) options = Object.assign({}, options, {debugExpr: root.__gaiusPackDebugExpr}); // test hook (audit-modrinth-e2e DEBUG_EXPR)
    files = normalise(files);
    const core = root.GaiusShader2Core;
    const tools = {api: root.__gaiusShaderToolchain, xlat: root.GaiusWebGpu && root.GaiusWebGpu.translator};
    if (!core || !tools.api || (!tools.xlat && !options.gl)) throw new Error("pack runtime: toolchain not ready");
    if (root.GaiusShader2Compute) root.GaiusShader2Compute.stop();
    O.files = files; O.ready = false; O.errors = []; O.log = [];
    // Noise map (texture.<stage>.noisetex / texture.noise in shaders.properties), decoded from options.textures {"textures/x.png": bytes}.
    O.noiseImage = null;
    try {
      const m = /^\s*texture\.(?:\w+\.)?noise(?:tex)?\s*=\s*(\S+)/m.exec(files["shaders/shaders.properties"] || "");
      const bytes = m && options.textures && (options.textures.get ? options.textures.get(m[1]) : options.textures[m[1]]);
      if (bytes) { O.noiseImage = await decodePng(bytes); O.log.push("noisetex <- " + m[1] + " " + O.noiseImage.width + "x" + O.noiseImage.height); }
    } catch (error) { O.errors.push("noisetex: " + error.message); }
    extraRes = null;
    const bt = blockTable(files["shaders/block.properties"] || "");
    // Custom uniforms/variables of shaders.properties (Iris expressions): GLSL macros for gbuffers programs, JS evaluator for post programs.
    O.custom = null;
    const iris = root.GaiusIrisExpr, props = files["shaders/shaders.properties"];
    let postProperties = props || "";
    if (iris && props) {
      try {
        const predefined = {};
        for (const [path, text] of Object.entries(files)) {
          if (!/\.(glsl|h|inc|hsh|fsh|vsh)$/.test(path)) continue;
          for (const m of text.matchAll(/^[ \t]*#define[ \t]+(\w+)[ \t]+(-?\d+(?:\.\d+)?)\b/gm)) if (!(m[1] in predefined)) predefined[m[1]] = m[2];
        }
        const pre = iris.preprocessProperties(props, {predefined});
        postProperties = pre.text;
        const parsed = iris.parseProperties(pre.text);
        if (parsed.errors.length) O.errors.push("shaders.properties: " + parsed.errors.slice(0, 3).join("; "));
        if (parsed.items.length) {
          const g = iris.toGlsl(parsed.items, {builtins: {}});
          O.custom = {items: parsed.items, glsl: g.glsl, names: new Set(parsed.items.filter(i => i.kind === "uniform").map(i => i.name)), types: iris.BUILTIN_TYPES,
            unsupported: g.unsupported || [], definitions: g.definitions || [], evaluate: iris.compileJs(parsed.items)};
          if (O.custom.unsupported.length) O.log.push("custom uniforms degraded: " + O.custom.unsupported.length);
        }
      } catch (error) { O.errors.push("custom uniforms: " + error.message); }
    }
    O.frameLayout = core.frameLayout(O.custom ? O.custom.definitions : []);
    // Buffers whose programs read mip levels (const bool colortexNMipmapEnabled = true): page-owned targets get a mip chain.
    O.mipIds = new Set();
    for (const text of Object.values(files)) for (const m of text.matchAll(/colortex(\d+)MipmapEnabled\s*=\s*true/g)) O.mipIds.add(+m[1]);
    const dim = options.dimension || "world0";
    const wanted = [];
    for (const [kind, spec] of Object.entries(PROGRAMS)) {
      const base = spec.base.map(b => `shaders/${dim}/${b}`).concat(spec.base.map(b => `shaders/${b}`))
        .find(b => files[b + ".fsh"] !== undefined);
      if (base) wanted.push({name: kind, base});
    }
    if (!wanted.length) throw new Error("pack has no terrain program");
    // Post programs (prepare/deferred/composite*/final) are translated in the same request when the page can run them.
    const post = root.GaiusShader2Post, fullscreen = root.GaiusShader2Fullscreen;
    const postWanted = [];
    if (options.post !== false && post && fullscreen) {
      for (const n of post.ORDER) {
        const base = [`shaders/${dim}/${n}`, `shaders/${n}`].find(b => files[b + ".fsh"] !== undefined);
        if (base && programEnabled(files, dim, n)) postWanted.push({name: "fs:" + n, base, mode: "fullscreen"});
      }
    }
    const auxWanted = [];
    if (options.aux !== false) {
      for (const [kind, spec] of Object.entries(AUX)) {
        const base = spec.base.map(b => `shaders/${dim}/${b}`).concat(spec.base.map(b => `shaders/${b}`)).find(b => files[b + ".fsh"] !== undefined);
        if (base) auxWanted.push({name: "aux:" + kind, base, match: spec.match, suffix: spec.suffix || ""});
      }
    }
    // Shadow program (shadow.vsh/fsh): replayed by glue-mrt into the shadow depth map with the terrain draws of the previous frame.
    const shadowBase = options.shadow === false ? null : [`shaders/${dim}/shadow`, "shaders/shadow"].find(b => files[b + ".fsh"] !== undefined && files[b + ".vsh"] !== undefined);
    const shadowWanted = shadowBase ? [{name: "shadow", base: shadowBase}] : [];
    // WebGL2 (options.gl): terrain/water only, translated non-instanced and emitted as ESSL 300 (see WEBGL2-DESIGN.md).
    const requestList = options.gl ? wanted.concat(auxWanted, shadowWanted, postWanted) : wanted.concat(auxWanted, postWanted, shadowWanted);
    // colortex buffers (other than 0) the programs write: they become the world pass's extra attachments.
    // The DRAWBUFFERS comment usually sits in an #included file: expand includes textually (bounded).
    const expand = (path, depth) => {
      const text = files[path];
      if (text === undefined || depth > 8) return "";
      return text.replace(/^\s*#include\s+"([^"\n]+)"/gm, (_, inc) => expand(inc.startsWith("/") ? "shaders" + inc : path.slice(0, path.lastIndexOf("/") + 1) + inc, depth + 1));
    };
    const drawBuffers = text => {
      const m = /(?:DRAWBUFFERS|RENDERTARGETS)\s*:\s*([0-9A-Za-z, ]+)/.exec(text || "");
      if (!m) return [0];
      return m[1].includes(",") ? m[1].split(",").map(x => parseInt(x, 10)) : m[1].split("").map(c => parseInt(c, 36));
    };
    const results = await new Promise((resolve, reject) => {
      const got = {};
      const timer = setTimeout(() => reject(new Error("translation timed out (no chunk section compiled yet?)")), options.timeoutMs || 60000);
      O.pending = {deliver(name, vertex, fragment, notes, errors, comments) {
        if (!name) { clearTimeout(timer); reject(new Error(errors)); return; }
        got[name] = {vertex, fragment, notes, errors, comments};
        O.translated = got; // kept for diagnostics (audit-modrinth-e2e dumps the varyings when a pack fails)
        if (Object.keys(got).length === requestList.length) { clearTimeout(timer); O.pending = null; resolve(got); }
      }};
      O.request = {programs: requestList, instanced: !options.gl};
    });
    const worldBuffers = new Map(wanted.map(w => {
      // GL must route outputs from the final active directive, not from an inactive include branch.
      const comments = results[w.name].comments;
      const active = options.gl && fullscreen && typeof comments === "string"
        ? fullscreen.parseTargets("", comments.split("\n")) || [0] : null;
      return [w.name, active || drawBuffers(expand(w.base + ".fsh", 0))];
    }));
    const union = new Set();
    if (options.mrt !== false) for (const buffers of worldBuffers.values()) for (const b of buffers) if (b > 0) union.add(b);
    const mrtBuffers = [...union].sort((a, b) => a - b).slice(0, 3);
    const programs = {};
    if (options.gl) {
      O.glPrograms = {};
      const slotOf = b => b === 0 ? 0 : mrtBuffers.indexOf(b) + 1;
      for (const spec of wanted) {
        const r = results[spec.name];
        if (r.errors) O.errors.push(spec.name + ": " + r.errors);
        const fragSlots = {};
        worldBuffers.get(spec.name).forEach((b, k) => { const slot = slotOf(b); if (b === 0 || slot > 0) fragSlots[k] = slot; });
        const out = core.compilePairGl(tools, r.vertex, r.fragment, {blockIds: bt.ids, debugExpr: spec.name === "terrain" ? options.debugExpr || "" : "", custom: O.custom, extraSamplers: true, frameLayout: O.frameLayout, fragSlots: mrtBuffers.length ? fragSlots : undefined});
        if (spec.name === "terrain" && !worldBuffers.get(spec.name).includes(0)) {
          // The pack renders its scene into colortexN != 0 (MakeUp: colortex1); vanilla programs would keep writing colortex0, and the WebGL2 path
          // cannot reroute them yet. Refuse instead of showing a black world.
          O.glPrograms = null; O.gl = false;
          throw new Error("this pack renders its scene into colortex" + (worldBuffers.get(spec.name).find(b => b != null) ?? "N") + " - not supported on the WebGL2 backend yet, use WebGPU");
        }
        O.glPrograms[spec.name] = {vertex: out.vertex.source, fragment: out.fragment.source, extras: out.extras, frameUbo: out.frameUbo, shadowUbo: !!out.ctx.shadowUbo};
        O.log.push(spec.name + " (gl) <- " + spec.base);
      }
      // Aux programs (sky, celestial, particles, entities) for every vanilla GLSL pair the game linked so far, compiled against its own interface.
      O.glAux = new Map();
      const pairs = root.GaiusShader2Gl && root.GaiusShader2Gl.vanillaPairs ? root.GaiusShader2Gl.vanillaPairs() : [];
      const classify = profile => {
        const names = new Set(profile.inputs.map(i => i.name));
        if (profile.inputs.length === 1 && names.has("Position") && profile.structs.Fog && !profile.samplers.Sampler0) return "sky";
        if (names.has("Position") && names.has("UV0") && !names.has("Color") && !names.has("Normal") && profile.samplers.Sampler0 !== undefined) return "celestial";
        if (names.has("Normal") && names.has("UV1")) return "entities";
        if (names.has("Position") && names.has("UV0") && names.has("Color") && names.has("UV2") && !names.has("Normal")) return "particles";
        return null;
      };
      for (const pair of pairs) {
        let profile; try { profile = core.profileFromGlsl(pair.vertex, pair.fragment); } catch (error) { continue; }
        if (profile.structs.ChunkSection) continue; // terrain
        const kind = classify(profile), spec = kind && auxWanted.find(x => x.name === "aux:" + kind);
        if (!spec) continue;
        const r = results[spec.name];
        try {
          const out = core.compilePairGl(tools, r.vertex, r.fragment, {profile, blockIds: bt.ids, custom: O.custom, extraSamplers: true, frameLayout: O.frameLayout});
          O.glAux.set(pair.vertex, {vertex: out.vertex.source, fragment: out.fragment.source, extras: out.extras, frameUbo: out.frameUbo, samplers: profile.samplers});
        } catch (error) { O.errors.push(kind + " (gl): " + error.message.split("\n")[0]); }
      }
      O.log.push("aux (gl): " + O.glAux.size + " programs");
      O.glMrt = mrtBuffers.length ? {buffers: mrtBuffers} : null;
      O.glShadow = null;
      if (shadowWanted.length) {
        try {
          const r = results.shadow;
          const out = core.compilePairGl(tools, r.vertex, r.fragment, {blockIds: bt.ids, custom: O.custom, extraSamplers: true, frameLayout: O.frameLayout});
          const all = Object.values(files).join("\n");
          const dist = /const\s+float\s+shadowDistance\s*=\s*([0-9.]+)/.exec(all), res = /const\s+int\s+shadowMapResolution\s*=\s*(\d+)/.exec(all);
          O.glShadow = {vertex: out.vertex.source, fragment: out.fragment.source, extras: out.extras, halfPlane: dist ? +dist[1] : 128, resolution: Math.min(4096, Math.max(256, res ? +res[1] : 2048))};
          O.log.push("shadow (gl) <- " + shadowBase);
        } catch (error) { O.errors.push("shadow: " + error.message); }
      }
      O.glPost = [];
      if (postWanted.length && fullscreen) {
        for (const spec of postWanted) {
          const r = results[spec.name], n = spec.name.slice(3);
          try { O.glPost.push({name: n, compiled: fullscreen.compileFullscreen(tools, r.vertex, r.fragment, {final: n === "final", fragmentComments: (r.comments || "").split("\n"), rawFragment: "", gl: true, packPosition: true})}); }
          catch (error) { O.errors.push(spec.name + ": " + error.message); O.glPost = []; break; }
        }
        O.log.push("post chain (gl): " + O.glPost.map(s => s.name).join(" > "));
      }
      O.wantFrame = !!O.glShadow || O.glPost.length > 0; O.table = bt.table; O.rev = (O.rev < 0 ? 0 : O.rev) + 1; O.ready = true; O.gl = true;
      return {programs: Object.keys(O.glPrograms), log: O.log, errors: O.errors};
    }
    // One pack program -> WGSL (+ MRT variant). `extra` adds compile context (vanilla pipeline profile, sampler map) for aux pipelines.
    const buildProgram = (spec, r, extra) => {
      const out = core.compilePair(tools, r.vertex, r.fragment, {...(extra || {}), blockIds: bt.ids, debug: options.debug || "", debugExpr: spec.name === "terrain" ? options.debugExpr || "" : "", custom: O.custom, extraSamplers: true, frameLayout: O.frameLayout});
      const marker = "// gaius-pack " + (O.rev + 1) + "\n";
      const program = {vertexCode: marker + out.vertex.wgsl, vertexEntry: "main", fragmentCode: marker + out.fragment.wgsl, fragmentEntry: "main"};
      program.shadowUbo = !!out.shadowUbo;
      program.customUbo = !!out.frameUbo;
      program.noMain = !core.fragmentOutputs(out.fragment.wgsl).includes(0);
      if (out.ctx && out.ctx.defaulted && out.ctx.defaulted.size) O.log.push(spec.name + " uniforms without a value (zero): " + [...out.ctx.defaulted].join(","));
      program.extras = (out.extras || []).concat(0).slice(0, -1).map(e => ({name: e.name, index: e.index, shadow: !!e.shadow, color: !/^shadowtex/.test(e.name)}));
      if (mrtBuffers.length) {
        // Same program with its extra FragData outputs routed to the world pass's colortex attachments.
        const buffers = worldBuffers.get(spec.name) || drawBuffers(expand(spec.base + ".fsh", 0)); // aux (sky/entity...) programs are not in the world-pass map
        const slotOf = b => b === 0 ? 0 : mrtBuffers.indexOf(b) + 1;
        const fragSlots = {};
        buffers.forEach((b, k) => { const slot = slotOf(b); if (slot >= 0 && (b === 0 || slot > 0)) fragSlots[k] = slot; });
        const withMrt = core.compilePair(tools, r.vertex, r.fragment, {...(extra || {}), blockIds: bt.ids, debug: options.debug || "", debugExpr: spec.name === "terrain" ? options.debugExpr || "" : "", custom: O.custom, extraSamplers: true, frameLayout: O.frameLayout, fragSlots});
        program.mrtFragmentCode = marker + withMrt.fragment.wgsl;
        // The compiled output struct is the truth (outputs under #ifdef or unused ones may be absent from DRAWBUFFERS' count).
        const outs = core.fragmentOutputs(withMrt.fragment.wgsl);
        program.slots = outs.filter(slot => slot > 0);
        program.writesMain = outs.includes(0);
      }
      return program;
    };
    for (const spec of wanted) {
      const r = results[spec.name];
      if (r.errors) O.errors.push(spec.name + ": " + r.errors);
      const program = buildProgram(spec, r, null);
      for (const p of PROGRAMS[spec.name].pipelines) programs["minecraft:pipeline/" + p] = program;
      O.log.push(spec.name + " <- " + spec.base + " (" + (r.notes || "").split("\n").filter(Boolean).length + " notes)");
    }
    // Aux programs (sky, celestial, particles, entities): the pack program compiled against each vanilla pipeline's own interface.
    const vanilla = root.GaiusWebGpu && root.GaiusWebGpu.shaderMrt && root.GaiusWebGpu.shaderMrt.labelCodes || {};
    for (const spec of auxWanted) {
      const r = results[spec.name];
      if (r.errors) O.errors.push(spec.name + ": " + r.errors);
      let built = 0;
      for (const label of Object.keys(vanilla).filter(l => spec.match.test(l))) {
        const codes = vanilla[label];
        if (!codes.vertex || !codes.fragment || programs[label + spec.suffix]) continue;
        try {
          const profile = core.parseVanillaProfile(codes.vertex, codes.fragment);
          const tex = profile.resources.filter(x => x.group === 1 && /texture_2d/.test(x.type)).map(x => x.binding / 2);
          const samplerMap = {};
          if (tex.length > 0) Object.assign(samplerMap, {gtexture: tex[0], tex: tex[0], texture: tex[0]});
          if (tex.length > 1) samplerMap.lightmap = tex[1];
          programs[label + spec.suffix] = buildProgram(spec, r, {profile, samplerMap}); built++;
        } catch (error) { O.errors.push(label + ": " + error.message.split("\n")[0]); }
      }
      O.log.push(spec.name + " <- " + spec.base + " (" + built + " pipelines)");
    }
    O.shadow = null;
    if (shadowWanted.length) {
      try {
        const r = results.shadow;
        if (r.errors) O.errors.push("shadow: " + r.errors);
        const out = core.compilePair(tools, r.vertex, r.fragment, {blockIds: bt.ids, custom: O.custom, extraSamplers: true, frameLayout: O.frameLayout, glDepthRemap: true});
        const marker = "// gaius-pack " + (O.rev + 1) + "\n";
        const prog = {vertexCode: marker + out.vertex.wgsl, vertexEntry: "main", fragmentCode: marker + out.fragment.wgsl, fragmentEntry: "main", shadowUbo: !!out.shadowUbo, customUbo: !!out.frameUbo,
          extras: (out.extras || []).map(e => ({name: e.name, index: e.index, shadow: !!e.shadow, color: !/^shadowtex/.test(e.name)}))};
        prog.outputs = core.fragmentOutputs(out.fragment.wgsl);
        const all = Object.values(files).join("\n");
        const dist = /const\s+float\s+shadowDistance\s*=\s*([0-9.]+)/.exec(all), res = /const\s+int\s+shadowMapResolution\s*=\s*(\d+)/.exec(all);
        O.shadow = {program: prog, halfPlane: dist ? +dist[1] : 128, resolution: Math.min(4096, Math.max(256, res ? +res[1] : 2048))};
        O.shadowRes = O.shadow.resolution;
        programs["gaius:shadow"] = prog;
        O.log.push("shadow <- " + shadowBase + " (" + O.shadow.resolution + "px, +-" + O.shadow.halfPlane + ")");
      } catch (error) { O.errors.push("shadow: " + error.message); O.shadow = null; }
    }
    const compute = root.GaiusShader2Compute;
    if (compute && options.compute === true) {
      try {
        const device = root.GaiusWebGpu && root.GaiusWebGpu.device;
        if (!device) throw new Error('compute needs WebGPU');
        const errors = await compute.install(device, tools.api, files, dim, {defines: options.computeDefines});
        O.errors.push(...errors.map(message => 'compute ' + message));
      } catch (error) { O.errors.push('compute: ' + error.message); }
    }
    const stages = [];
    if (postWanted.length) {
      const postBlends = new Map([...postProperties.matchAll(/^[ \t]*blend\.(\w+)[ \t]*=[ \t]*([^#\r\n]+)/gm)]
        .map(([, name, value]) => [name, value.trim()]));
      for (const spec of postWanted) {
        const r = results[spec.name], n = spec.name.slice(3);
        try {
          const compiled = fullscreen.compileFullscreen(tools, r.vertex, r.fragment, {final: n === "final", fragmentComments: (r.comments || "").split("\n"), packPosition: true});
          if (compiled.stubbed.length) O.log.push(`${spec.name}: unsupported samplers read as zero: ${compiled.stubbed.join(", ")}`);
          const blend = post.blendState(postBlends.get(n));
          if (blend === null) O.log.push(`${spec.name}: unsupported blend mode: ${postBlends.get(n)}`);
          stages.push({name: n, compiled, blend: blend || undefined});
        } catch (error) { O.errors.push(spec.name + ": " + error.message); stages.length = 0; break; }
      }
      await post.setup(stages);
      O.wantFrame = stages.length > 0 || !!O.shadow; // ask the game to publish per-frame state (Shader2Pack.publishFrame)
      O.log.push("post chain: " + stages.map(s => s.name).join(" > ") + (stages.length ? "" : " (disabled)"));
    }
    if (O.shadow || compute?.ready()) O.wantFrame = true;
    O.P = programs; O.mrt = mrtBuffers.length ? {buffers: mrtBuffers} : null;
    if (O.mrt) {
      // Scene buffer other than colortex0: the first buffer the terrain program writes when it does not write buffer 0.
      const terrainProgram = programs["minecraft:pipeline/solid_terrain_multidraw"];
      if (terrainProgram && terrainProgram.writesMain === false && terrainProgram.slots && terrainProgram.slots.length) O.mrt.sceneSlot = Math.min.apply(null, terrainProgram.slots);
    } O.table = bt.table; O.rev = (O.rev < 0 ? 0 : O.rev) + 1; extraRes = null; O.ready = true;
    return {programs: Object.keys(programs), log: O.log, errors: O.errors};
  }
  function unload() { if (root.GaiusShader2Compute) root.GaiusShader2Compute.stop(); O.glAux = null; O.glPost = null; O.glPrograms = null; O.glMrt = null; O.glShadow = null; O.gl = false; O.shadow = null; O.wantFrame = false; if (root.GaiusShader2Post) root.GaiusShader2Post.stop(); O.P = {}; O.mrt = null; O.table = ""; O.rev = -1; O.ready = false; O.files = {}; }
  /** Installs the pack and asks the game to reload resources so pipelines and the mesh table are rebuilt. */
  async function apply(files, options) {
    const result = await load(files, options);
    O.reload = true;
    return result;
  }
  /** Removes the pack (vanilla pipelines and an untagged mesh table come back with the reload). */
  function off() { unload(); O.reload = true; }
  root.GaiusShader2Pack = {load, apply, off, unload, blockTable, state: () => ({ready: O.ready, rev: O.rev, programs: Object.keys(O.P), errors: O.errors, log: O.log})};
})(typeof globalThis !== "undefined" ? globalThis : this);
