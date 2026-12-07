// Original Gaius code (MIT). Opt-in shader packs (GAIUS_SHADER2 sites only): patches a STAGED site's WebGPU glue and
// quality runtime so the world render pass gets extra color attachments (colortex6/7...) for shader pack MRT.
//   node glue-mrt.mjs SITE_DIR
// The repository's glue and runtime are not modified; default sites stay byte-identical.
import {readFileSync, writeFileSync, readdirSync} from 'node:fs';
const [site, alternateGlue] = process.argv.slice(2);
const find = (dir, re) => dir + '/' + readdirSync(dir).find(f => re.test(f));
// Staged runtime files are unhashed (gpu-glue.js); the hashed pages layout and test sites carry gpu-glue.<hash>.js.
const gluePath = alternateGlue || find(site + '/runtime/webgpu', /^gpu-glue(\..*)?\.js$/);
const qualityPath = find(site + '/runtime/quality', /^quality-runtime(\..*)?\.js$/);

function once(text, anchor, replacement, what) {
  const parts = text.split(anchor);
  if (parts.length !== 2) throw new Error(`${what}: anchor found ${parts.length - 1} times`);
  return parts[0] + replacement + parts[1];
}

let glue = readFileSync(gluePath, 'utf8');
if (glue.includes('G.shaderMrt')) throw new Error('glue already patched');
const module = `
  // ---- opt-in shader packs: MRT in the world pass (GAIUS_SHADER2 sites) -------------------------------------
  var mrt = {n: 0, w: 0, h: 0, textures: [], views: [], mainView: null, first: false, inWorld: false, passN: 0, device: null, variants: 0};
  G.shaderMrt = mrt;
  function mrtRelease() {
    for (var i = 0; i < mrt.textures.length; i++) { try { mrt.textures[i].destroy(); } catch (e) {} }
    mrt.textures = []; mrt.views = [];
  }
  mrt.beginLevel = function (width, height) {
    var o = root.GaiusShaderOverride;
    var buffers = o && o.mrt && o.mrt.buffers;
    mrt.mainView = null; mrt.passN = 0;
    shadowBegin(o); mrt.passIndex = 0;
    var compute = root.GaiusShader2Compute, post = root.GaiusShader2Post;
    if (compute && compute.ready() && post && G.device) {
      var enc = G.externalEncoder();
      if (enc) {
        var values = post.frameValues(post.namedFrame(o && o.frame), width, height);
        compute.phase("begin", enc, width, height, values);
        compute.phase("prepare", enc, width, height, values);
      }
      mrt.computeSize = [width, height];
    }
    if (o && o.updateCustom && o.ready) o.updateCustom(width, height);
    if (!buffers || !buffers.length || !G.device) { mrt.n = 0; mrt.inWorld = false; if (mrt.textures.length) mrtRelease(); return; }
    var n = Math.min(buffers.length, 3);
    if (mrt.textures.length !== n || mrt.w !== width || mrt.h !== height || mrt.device !== G.device) {
      mrtRelease();
      for (var i = 0; i < n; i++) {
        var mips = o.mipIds && o.mipIds.has(buffers[i]) ? Math.floor(Math.log2(Math.max(width, height))) + 1 : 1;
        var t = G.device.createTexture({label: "gaius pack colortex" + buffers[i], size: [width, height], format: "rgba16float", mipLevelCount: mips,
          usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_SRC});
        mrt.textures.push(t);
        var v = t.createView({baseMipLevel: 0, mipLevelCount: 1});
        viewExtents.set(v, {width: width, height: height});
        mrt.views.push(v);
      }
      mrt.w = width; mrt.h = height; mrt.device = G.device;
      if (o.mrt) o.mrt.textures = mrt.textures;
    }
    mrt.n = n; mrt.first = true; mrt.inWorld = true;
  };
  mrt.endLevel = function () { mrt.inWorld = false; mrt.passN = 0; sh.replay(); };
  /** Called by passBegin right after the descriptor's color count is set; appends colortexN attachments. */
  // Shader modules built from a pack program start with "// gaius-pack"; a pipeline may use the override's MRT fragment only when its vertex module is one.
  // Pack-owned textures (shadow maps, noise) live in bind group 2 of override pipelines (see pack-core EXTRA_SAMPLERS).
  mrt.extraLayouts = new Map();
  mrt.extraLayout = function (entry) {
    var o = root.GaiusShaderOverride, prog = o && o.P && o.P[entry.label];
    if (!prog || !((prog.extras && prog.extras.length) || prog.shadowUbo || prog.customUbo) || !entry.vs || !mrt.packModules.has(entry.vs)) return null;
    var key = entry.label + "|" + JSON.stringify(prog.extras) + (prog.shadowUbo ? "|ubo" : "") + (prog.customUbo ? "|cu" : "");
    var layout = mrt.extraLayouts.get(key);
    if (!layout) {
      var entries = [];
      if (prog.shadowUbo) entries.push({binding: 60, visibility: 3, buffer: {type: "uniform"}});
      if (prog.customUbo) entries.push({binding: 61, visibility: 3, buffer: {type: "uniform"}});
      (prog.extras || []).forEach(function (e) {
        entries.push({binding: 2 * e.index, visibility: 3, texture: {sampleType: e.shadow ? "depth" : e.color ? "float" : "unfilterable-float", viewDimension: "2d"}});
        entries.push({binding: 2 * e.index + 1, visibility: 3, sampler: {type: e.shadow ? "comparison" : e.color ? "filtering" : "non-filtering"}});
      });
      var bgl = G.device.createBindGroupLayout({entries: entries});
      layout = G.device.createPipelineLayout({bindGroupLayouts: [entry.layouts.groups[0], entry.layouts.groups[1], bgl]});
      mrt.extraLayouts.set(key, layout);
    }
    entry.packExtra = prog.extras || [];
    entry.packShadowUbo = !!prog.shadowUbo;
    entry.packCustomUbo = !!prog.customUbo;
    return layout;
  };
  mrt.extraGroup = function (entry) {
    var o = root.GaiusShaderOverride, res = o && o.extraResources && o.extraResources();
    if (!res || !entry.pipeline) return null;
    if (entry.extraGroupRes === res && entry.extraGroup) return entry.extraGroup;
    var list = [];
    if (entry.packShadowUbo) list.push({binding: 60, resource: {buffer: res.shadowUbo}});
    if (entry.packCustomUbo && res.customUbo) list.push({binding: 61, resource: {buffer: res.customUbo}});
    entry.packExtra.forEach(function (e) {
      var r = res[e.name];
      if (!r) {
        // colortexN / gauxN (gaux1..4 = colortex4..7) the pack's prepare/composite programs write: bind the page's buffer.
        var pt = root.GaiusShader2Post && root.GaiusShader2Post.targets && root.GaiusShader2Post.targets();
        var mm = /^colortex(\d+)$/.exec(e.name) || /^gaux([1-4])$/.exec(e.name);
        if (mm && pt) { var tid = e.name.indexOf("gaux") === 0 ? 3 + (+mm[1]) : +mm[1]; var tt = pt.get(tid); if (tt && !tt.external) r = {view: tt.views[tt.cur]}; /* an MRT attachment of the same pass cannot also be sampled */ }
      }
      // The shadow program renders into the shadow map: it must not also sample it (same synchronization scope).
      if (entry.label === "gaius:shadow" && /^shadow(tex|color)/.test(e.name)) r = null;
      r = r || res.color;
      list.push({binding: 2 * e.index, resource: r.view});
      list.push({binding: 2 * e.index + 1, resource: e.shadow ? res.shadow.sampler : e.color ? res.color.sampler : res.plain.sampler});
    });
    entry.extraGroup = G.device.createBindGroup({layout: entry.pipeline.getBindGroupLayout(2), entries: list});
    entry.extraGroupRes = res;
    return entry.extraGroup;
  };
  /** Pack programs whose fragment stage has no location-0 output (they only write colortexN > 0) must not write the main target. */
  mrt.fixTargets = function (entry, targets) {
    var o = root.GaiusShaderOverride, prog = o && o.P && o.P[entry.label];
    if (prog && prog.noMain && entry.vs && mrt.packModules.has(entry.vs) && targets[0]) targets[0].writeMask = 0;
  };
  mrt.dbg = {passes: 0, notInWorld: 0, noDepth: 0, noView: 0, noExtent: 0, extentMismatch: [], otherView: 0, attached: 0};
  mrt.packModules = new WeakSet();
  mrt.labelCodes = {}; // pipeline label -> {vertex, fragment} WGSL of the vanilla pipeline (profiles for aux pack programs)
  mrt.codes = new WeakMap(); // module record -> WGSL text (the glue's own record may drop it)
  var baseCreateShaderModule = G.createShaderModule;
  G.createShaderModule = function (code, label) {
    var handle = baseCreateShaderModule(code, label);
    mrt.dbg.modules = (mrt.dbg.modules || 0) + 1;
    if (typeof code === "string") mrt.codes.set(get(handle), code);
    if (typeof code === "string" && label && code.indexOf("// gaius-pack") !== 0) { var lc = mrt.labelCodes[label] || (mrt.labelCodes[label] = {}); if (code.indexOf("@vertex") >= 0) lc.vertex = code; else if (code.indexOf("@fragment") >= 0) lc.fragment = code; }
    if (typeof code === "string" && code.indexOf("// gaius-pack") === 0) { mrt.packModules.add(get(handle)); mrt.dbg.packModules = (mrt.dbg.packModules || 0) + 1; }
    return handle;
  };
  mrt.views2 = new Map(); mrt.curView = null;
  mrt.attach = function (colorCount) {
    mrt.passN = 0; mrt.curView = null; sh.cur = null; mrt.handPass = false;
    var g = mrt.dbg; g.passes++;
    if (!mrt.inWorld || mrt.n === 0 || colorCount < 1) { g.notInWorld++; return; }
    if (depthAttachment === null) { g.noDepth++; return; }
    var c0 = colorAttachments[0];
    if (!c0 || !c0.view) { g.noView++; return; }
    mrt.curView = c0.view;
    var extent = viewExtents.get(c0.view);
    if (!extent) { g.noExtent++; return; }
    if (extent.width !== mrt.w || extent.height !== mrt.h) { if (g.extentMismatch.length < 4) g.extentMismatch.push([extent.width, extent.height]); return; }
    g.attached++;
    var o2 = root.GaiusShaderOverride;
    mrt.passIndex = (mrt.passIndex || 0) + 1;
    mrt.handPass = mrt.passIndex > 1 && depthAttachment.depthLoadOp === "clear";
    for (var i = 0; i < mrt.n; i++) {
      colorAttachments[colorCount + i] = {view: mrt.views[i], loadOp: mrt.first && !(o2 && o2.preparedIds && o2.preparedIds.has(o2.mrt.buffers[i])) ? "clear" : "load", storeOp: "store", clearValue: {r: 0, g: 0, b: 0, a: 0}};
    }
    colorAttachments.length = colorCount + mrt.n;
    mrt.first = false; mrt.passN = mrt.n;
  };
  /** The pipeline entry to use inside an MRT pass: the same pipeline with n extra color targets. */
  mrt.variant = function (entry, n) {
    var o = root.GaiusShaderOverride;
    // Hand pass (a second depth-clearing pass over the world target): entity pipelines use the pack's gbuffers_hand program.
    var handProg = mrt.handPass && o && o.P && o.P[entry.label + "|hand"];
    var vkey = handProg ? "h" + n : n;
    var cached = entry.mrtVariants && entry.mrtVariants[vkey];
    if (cached) return cached;
    if (!entry.recoveryDesc) return entry;
    var program = handProg || (o && o.P && o.P[entry.label]);
    // Only a pipeline already built from the override (same vertex module) may use the override's MRT fragment.
    var inPack = !!handProg || (!!program && mrt.packModules.has(get(entry.recoveryVsHandle)));
    (mrt.dbg.vlog = mrt.dbg.vlog || []).push([entry.label, !!program, inPack, entry.recoveryVsHandle, !!get(entry.recoveryVsHandle)]);
    if (program && !inPack) program = null;
    var slots = program && program.slots || [];
    var d = JSON.parse(JSON.stringify(entry.recoveryDesc));
    // A program whose DRAWBUFFERS has no buffer 0 leaves the main color target unwritten (WebGPU requires writeMask 0 then).
    if (program && program.mrtFragmentCode && program.writesMain === false && d.targets[0]) d.targets[0].mask = 0;
    for (var i = 0; i < n; i++) d.targets.push({format: "rgba16float", mask: slots.indexOf(i + 1) >= 0 ? 15 : 0, blend: null});
    // Packs whose scene buffer is not colortex0 (e.g. MakeUp: colortex1): vanilla-drawn sky, clouds, entities... write their single
    // color output into that buffer instead of the main color, keeping their blend state.
    var sceneSlot = o && o.mrt && o.mrt.sceneSlot | 0;
    var fsCode = null;
    if (!program && sceneSlot > 0 && sceneSlot <= n && d.targets[0]) {
      var rec = get(entry.recoveryFsHandle);
      var code = rec && (mrt.codes.get(rec) || rec.code);
      if ((mrt.dbg.sceneTry = mrt.dbg.sceneTry || []).length < 3) mrt.dbg.sceneTry.push([entry.label, typeof code === "string" ? code.length : typeof code, typeof code === "string" ? code.slice(Math.max(0, code.indexOf("@fragment")), Math.max(0, code.indexOf("@fragment")) + 150) : null, code && code.indexOf("@fragment")]);
      if (typeof code === "string" && /->\\s*@location\\(0\\)/.test(code)) {
        (mrt.dbg.sceneLabels = mrt.dbg.sceneLabels || []).push(entry.label);
        fsCode = code.replace(/->\\s*@location\\(0\\)/, "-> @location(" + sceneSlot + ")");
        var main = d.targets[0];
        d.targets[sceneSlot] = {format: "rgba16float", mask: main.mask, blend: main.blend || null};
        d.targets[0] = {format: main.format, mask: 0, blend: null};
      }
    }
    var handVs = null;
    if (handProg) { handVs = {shaderModule: true, code: handProg.vertexCode, label: entry.label + " hand vs", module: null, validation: null}; mrt.packModules.add(handVs); }
    var clone = {pipeline: null, groups: entry.groups, layouts: entry.layouts, label: handProg ? entry.label + "|hand" : entry.label, valid: true, validating: false,
      validation: null, validationError: "", state: "pending", released: false, depthFormat: entry.depthFormat, desc: d,
      vs: handVs || get(entry.recoveryVsHandle),
      fs: program && program.mrtFragmentCode ? {shaderModule: true, code: program.mrtFragmentCode, label: entry.label + " mrt", module: null, validation: null} : fsCode ? {shaderModule: true, code: fsCode, label: entry.label + " scene", module: null, validation: null} : get(entry.recoveryFsHandle), recoveryDesc: entry.recoveryDesc,
      recoveryVsHandle: entry.recoveryVsHandle, recoveryFsHandle: entry.recoveryFsHandle};
    createPipelineNow(clone);
    entry.mrtVariants = entry.mrtVariants || {};
    entry.mrtVariants[vkey] = clone;
    mrt.variants++;
    return clone;
  };


  // ---- shadow pass: terrain draws of the world pass are recorded and replayed into the pack's shadow map ------------
  // The replay runs right after the world pass (same command encoder) with the pack's shadow program, one frame behind:
  // the world pass samples the previous replay and the PackShadow UBO is rewritten at the next beginLevel to match.
  var sh = {on: false, world: false, rec: [], cur: null, pipelines: new Map(), groups: new Map(), bufDevice: null, projBuf: null, termBuf: null, pending: null,
    stats: {frames: 0, recorded: 0, replayed: 0, skippedCount: 0, noEncoder: 0, noPipeline: 0, passes: 0, errors: []}};
  mrt.shadow = sh;
  function shadowBegin(o) {
    sh.stats.frames++;
    sh.on = !!(o && o.shadow && o.ready && G.device);
    sh.world = sh.on; sh.rec.length = 0; sh.cur = null;
    if (!sh.on) return;
    var res = o.extraResources && o.extraResources();
    if (res && sh.pending) { G.device.queue.writeBuffer(res.shadowUbo, 0, sh.pending); sh.pending = null; }
  }
  function shadowEligible(entry) {
    return !!entry && sh.world && (entry.label === "minecraft:pipeline/solid_terrain_multidraw" || entry.label === "minecraft:pipeline/cutout_terrain_multidraw");
  }
  function shadowCapture(kind, a, b, c, d, e) {
    if (!currentPipelineValid || sh.rec.length > 4000) return;
    var g0 = boundGroups[0] | 0;
    if (!g0 || (boundGroupCounts[0] | 0) !== 4) { sh.stats.skippedCount++; return; }
    var vb = [];
    for (var i = 0; i < boundVertexBuffers.length; i++) vb.push(boundVertexBuffers[i] ? [boundVertexBuffers[i] | 0, boundVertexOffsets[i] | 0, boundVertexSizes[i] | 0] : null);
    sh.rec.push({kind: kind, entry: sh.cur, vb: vb, ib: [boundIndexBufferHandle | 0, boundIndexWide, boundIndexOffset | 0],
      g0: g0, o0: boundGroupOffsets[0], o3: boundGroupOffsets[3], g1: boundGroups[1] | 0, g1n: boundGroupCounts[1] | 0,
      g1o: [boundGroupOffsets[16], boundGroupOffsets[17], boundGroupOffsets[18], boundGroupOffsets[19]], args: [a, b, c, d, e]});
    sh.stats.recorded++;
  }
  function shadowPipeline(entry) {
    var c = sh.pipelines.get(entry);
    if (c !== undefined) return c;
    var o = root.GaiusShaderOverride, prog = o && o.P && o.P["gaius:shadow"];
    if (!entry.recoveryDesc || !prog) { sh.pipelines.set(entry, null); return null; }
    var d = JSON.parse(JSON.stringify(entry.recoveryDesc));
    d.label = "gaius pack shadow";
    d.vsEntry = prog.vertexEntry; d.fsEntry = prog.fragmentEntry;
    d.targets = [{format: "rgba8unorm", mask: 15, blend: null}];
    d.cull = false;
    d.depth = {write: true, compare: "less", bias: 0, slope: 0};
    var vs = {shaderModule: true, code: prog.vertexCode, label: "gaius pack shadow vs", module: null, validation: null};
    var fs = {shaderModule: true, code: prog.fragmentCode, label: "gaius pack shadow fs", module: null, validation: null};
    mrt.packModules.add(vs);
    var clone = {pipeline: null, groups: entry.groups, layouts: entry.layouts, label: "gaius:shadow", valid: true, validating: false,
      validation: null, validationError: "", state: "pending", released: false, depthFormat: "depth32float", desc: d, vs: vs, fs: fs,
      recoveryDesc: null, recoveryVsHandle: 0, recoveryFsHandle: 0};
    createPipelineNow(clone);
    sh.pipelines.set(entry, clone);
    return clone;
  }
  // Group 0 of the terrain pipelines with Projection (binding 1) and TerrainUniform (binding 2) replaced by the shadow camera's buffers.
  function shadowGroup0(handle, entry) {
    var key = handle, cached = sh.groups.get(key);
    if (cached) return cached;
    var rec = resourceRecords[handle];
    if (!rec || !rec.entries) return null;
    var list = [];
    for (var i = 0; i < rec.entries.length; i++) {
      var e = rec.entries[i];
      if (e.kind === "buffer") {
        if (e.binding === 1) list.push({binding: 1, resource: {buffer: sh.projBuf, offset: 0, size: Math.min(e.size, 4096)}});
        else if (e.binding === 2) list.push({binding: 2, resource: {buffer: sh.termBuf, offset: 0, size: Math.min(e.size, 4096)}});
        else list.push({binding: e.binding, resource: {buffer: get(e.bufferHandle), offset: e.offset, size: e.size}});
      } else if (e.kind === "view") list.push({binding: e.binding, resource: get(e.viewHandle)});
      else if (e.kind === "sampler") list.push({binding: e.binding, resource: get(e.samplerHandle)});
    }
    var group = G.device.createBindGroup({layout: entry.layouts.groups[0], entries: list});
    sh.groups.set(key, group);
    return group;
  }
  sh.replay = function () {
    var rec = sh.rec;
    sh.rec = []; sh.cur = null; sh.world = false;
    var o = root.GaiusShaderOverride;
    if (!sh.on || !rec.length || !o || !o.shadow || !G.device) return;
    var res = o.extraResources && o.extraResources(), post = root.GaiusShader2Post;
    if (!res || !post || !post.shadowMatrices) return;
    var enc = G.externalEncoder();
    if (!enc) { sh.stats.noEncoder++; return; }
    if (sh.bufDevice !== G.device) {
      sh.bufDevice = G.device; sh.groups.clear(); sh.pipelines.clear();
      sh.projBuf = G.device.createBuffer({label: "gaius pack shadow ProjMat", size: 4096, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST});
      sh.termBuf = G.device.createBuffer({label: "gaius pack shadow ModelViewMat", size: 4096, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST});
    }
    var m = post.shadowMatrices(post.namedFrame(o.frame), o.shadow.halfPlane);
    G.device.queue.writeBuffer(sh.projBuf, 0, m.proj);
    G.device.queue.writeBuffer(sh.termBuf, 0, m.view);
    sh.pending = m.ubo;
    var p = enc.beginRenderPass({colorAttachments: [{view: res.colorAttach, loadOp: "clear", storeOp: "store", clearValue: {r: 0, g: 0, b: 0, a: 0}}],
      depthStencilAttachment: {view: res.depthAttach, depthLoadOp: "clear", depthClearValue: 1, depthStoreOp: "store"}});
    sh.stats.passes++;
    var lastEntry = null, offs = new Uint32Array(4), offs1 = new Uint32Array(4);
    try {
    for (var k = 0; k < rec.length; k++) {
      var r = rec[k], ent = shadowPipeline(r.entry);
      if (!ent || !ent.pipeline || !ent.valid) { sh.stats.noPipeline++; continue; }
      if (ent !== lastEntry) {
        p.setPipeline(ent.pipeline);
        if (ent.packExtra) { var xg = mrt.extraGroup(ent); if (xg) p.setBindGroup(2, xg); }
        lastEntry = ent;
      }
      var g0 = shadowGroup0(r.g0, r.entry);
      if (!g0) { sh.stats.noPipeline++; continue; }
      offs[0] = r.o0; offs[1] = 0; offs[2] = 0; offs[3] = r.o3;
      p.setBindGroup(0, g0, offs, 0, 4);
      if (r.g1) {
        if (r.g1n === 0) p.setBindGroup(1, get(r.g1)); else { for (var q = 0; q < 4; q++) offs1[q] = r.g1o[q] >>> 0; p.setBindGroup(1, get(r.g1), offs1, 0, r.g1n); }
      }
      for (var i = 0; i < r.vb.length; i++) if (r.vb[i]) p.setVertexBuffer(i, get(r.vb[i][0]), r.vb[i][1], r.vb[i][2]);
      if (r.ib[0]) p.setIndexBuffer(get(r.ib[0]), r.ib[1] ? "uint32" : "uint16", r.ib[2]);
      if (r.kind === 0) p.drawIndexed(r.args[0], r.args[1], r.args[2], r.args[3], r.args[4]);
      else if (r.args[2] > 1 && multiDrawIndirectRequested() && typeof p.multiDrawIndexedIndirect === "function") p.multiDrawIndexedIndirect(r.args[0], r.args[1], r.args[2], 20);
      else for (var j = 0; j < r.args[2]; j++) p.drawIndexedIndirect(r.args[0], r.args[1] + j * 20);
      sh.stats.replayed++;
    }
    } catch (error) { if (sh.stats.errors.length < 5) sh.stats.errors.push(String(error && error.message || error)); }
    p.end();
    var compute = root.GaiusShader2Compute, size = mrt.computeSize;
    if (compute && compute.ready() && size) compute.phase("shadowcomp", enc, size[0], size[1], post.frameValues(post.namedFrame(o.frame), size[0], size[1]));
  };

  G.passBegin = function (colorCount) {
    colorAttachments.length = colorCount;
    mrt.attach(colorCount);
`;
glue = once(glue, `
  G.passBegin = function (colorCount) {
    colorAttachments.length = colorCount;
`, module, 'passBegin');
glue = once(glue, `    var entry = get(handle);
    if (pass === null || !entry) {
      currentPipelineValid = false;
      return false;
    }
    var pipeline = entry.pipeline;`, `    var entry = get(handle);
    if (mrt.inWorld && mrt.curView) { var rec = mrt.views2.get(mrt.curView); if (!rec) { rec = {n: mrt.views2.size, passes: 0, pipelines: 0, labels: {}}; mrt.views2.set(mrt.curView, rec); } rec.pipelines++; if (entry && rec.pipelines < 400) rec.labels[entry.label] = (rec.labels[entry.label] || 0) + 1; }
    mrt.shadow.cur = shadowEligible(entry) ? entry : null;
    if (mrt.passN > 0 && entry) entry = mrt.variant(entry, mrt.passN);
    if (pass === null || !entry) {
      currentPipelineValid = false;
      return false;
    }
    var pipeline = entry.pipeline;`, 'setPipeline');

// Shadow recording: every terrain draw issued through these funnels is also queued for the shadow replay.
glue = once(glue, `    pass.drawIndexed(indexCount, instanceCount, firstIndex, baseVertex, firstInstance);
    passHadDraw = true;
    G.stats.draws++;
  };

  /** setBindGroup(0`, `    if (mrt.shadow.cur !== null) shadowCapture(0, indexCount, instanceCount, firstIndex, baseVertex, firstInstance);
    pass.drawIndexed(indexCount, instanceCount, firstIndex, baseVertex, firstInstance);
    passHadDraw = true;
    G.stats.draws++;
  };

  /** setBindGroup(0`, 'drawIndexed');
glue = once(glue, `    boundGroupOffsets[3] = o3 | 0;
    pass.drawIndexed(indexCount, instanceCount, firstIndex, baseVertex, firstInstance);`, `    boundGroupOffsets[3] = o3 | 0;
    if (mrt.shadow.cur !== null) shadowCapture(0, indexCount, instanceCount, firstIndex, baseVertex, firstInstance);
    pass.drawIndexed(indexCount, instanceCount, firstIndex, baseVertex, firstInstance);`, 'drawIndexedWithOffsets');
glue = once(glue, `  function drawIndexedIndirectCommands(bufferHandle, buffer, offset, drawCount) {
`, `  function drawIndexedIndirectCommands(bufferHandle, buffer, offset, drawCount) {
    if (mrt.shadow.cur !== null) shadowCapture(2, buffer, offset, drawCount);
`, 'drawIndexedIndirectCommands');
glue = once(glue, `    if (currentPipelineValid && boundPipelineHandle !== (handle | 0)) {
      pass.setPipeline(pipeline);
      boundPipelineHandle = handle | 0;
    }`, `    if (currentPipelineValid && boundPipelineHandle !== (handle | 0)) {
      pass.setPipeline(pipeline);
      boundPipelineHandle = handle | 0;
      if (entry.packExtra) { var xg = mrt.extraGroup(entry); if (xg) pass.setBindGroup(2, xg); }
    }`, 'setPipeline bind');
// The unified runtime acquires an ephemeral shader module even when TintDrop is disabled.
// Keep the anchor usable on older staged test sites; once() still requires an exact match.
const acquiredVertex = 'acquireShaderModule(entry.vs, heldModules)';
const vertexModule = glue.includes(`vertex: { module: ${acquiredVertex},`) ? acquiredVertex : 'shaderModule(entry.vs)';
const pipelineLayout = `    var descriptor = {
      label: d.label,
      layout: entry.layouts.pipelineLayout,
      vertex: { module: ${vertexModule}, entryPoint: d.vsEntry, buffers: buffers },`;
glue = once(glue, pipelineLayout, `    if (G.shaderMrt && G.shaderMrt.fixTargets) G.shaderMrt.fixTargets(entry, targets);
${pipelineLayout.replace('layout: entry.layouts.pipelineLayout,', 'layout: (G.shaderMrt && G.shaderMrt.extraLayout(entry)) || entry.layouts.pipelineLayout,')}`, 'pack pipeline layout');
glue = once(glue, `    var request = {label: "gaius", requiredFeatures: features, requiredLimits: limits};`, `    if (root.__gaiusShader2ComputeWasm) {
      var computeLimits = ["maxComputeInvocationsPerWorkgroup", "maxComputeWorkgroupSizeX", "maxComputeWorkgroupSizeY", "maxComputeWorkgroupSizeZ", "maxComputeWorkgroupStorageSize"];
      for (var j = 0; j < computeLimits.length; j++) {
        var name = computeLimits[j];
        if (adapter.limits[name] !== undefined) limits[name] = adapter.limits[name];
      }
    }
    var request = {label: "gaius", requiredFeatures: features, requiredLimits: limits};`, 'compute device limits');
writeFileSync(gluePath, glue);
if (alternateGlue) process.exit(0);

let quality = readFileSync(qualityPath, 'utf8');
quality = once(quality, `  function beginLevel(width, height, fullResolution) {
    stats.frames++;`, `  function beginLevel(width, height, fullResolution) {
    stats.frames++;
    if (root.GaiusWebGpu && root.GaiusWebGpu.shaderMrt) { root.GaiusWebGpu.shaderMrt.beginLevel(width, height); if (root.GaiusShader2Post && root.GaiusShader2Post.enabled() && root.GaiusShaderOverride) { root.GaiusShaderOverride.preparedIds = null; try { root.GaiusShader2Post.run(0, 0, width, height, null, "prepare"); } catch (e) { /* prepare never breaks the frame */ } } }`, 'beginLevel');
// WebGL2 world end: the pack post chain (gl-pack.js) runs on the scene color/depth textures before the quality layer's own passes.
quality = once(quality, `    if (!ready()) return;
    const s = settings();
    const scaled = rectWidth < width || rectHeight < height;`, `    if (root.GaiusShader2Gl && root.GaiusShader2Gl.endLevel) { try { root.GaiusShader2Gl.endLevel(textureFor(colorId), textureFor(depthId), width, height, [m00, m11, m20, m21, m22, m23, m32, m33]); } catch (e) { /* the pack never breaks the frame */ } }
    if (!ready()) return;
    const s = settings();
    const scaled = rectWidth < width || rectHeight < height;`, 'endLevel GL');
quality = once(quality, `  function endLevelWebGpu(colorId, depthId, width, height, rectWidth, rectHeight, projection) {
`, `  function endLevelWebGpu(colorId, depthId, width, height, rectWidth, rectHeight, projection) {
    if (root.GaiusWebGpu && root.GaiusWebGpu.shaderMrt) root.GaiusWebGpu.shaderMrt.endLevel();
    if (root.GaiusShader2Post && (root.GaiusShader2Post.enabled() || root.GaiusShader2Post.hasCompositeCompute())) root.GaiusShader2Post.run(colorId, depthId, width, height, projection);
`, 'endLevelWebGpu');
writeFileSync(qualityPath, quality);
console.log('patched', gluePath.split('/').pop(), qualityPath.split('/').pop());
