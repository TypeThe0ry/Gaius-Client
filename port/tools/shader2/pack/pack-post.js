// Original Gaius code (MIT). Opt-in shader packs (GAIUS_SHADER2 sites): runs the pack's prepare/deferred/composite*/final
// programs as full-screen passes after the world render and before the HUD. The compiled stages come from
// GaiusShader2Fullscreen.compileFullscreen (fs-compile.js); the scene color is copied into colortex0, buffers the world pass wrote
// (colortex6/7...) come from GaiusWebGpu.shaderMrt, the rest are allocated here. Best-effort uniforms: see frameValues().
(function (root) {
  "use strict";
  const FORMAT = "rgba16float";
  const ORDER = ["prepare", ...["deferred", "composite"].flatMap(name =>
    [name, ...Array.from({length: 15}, (_, i) => name + (i + 1))]), "final"];
  const order = name => {
    if (name === 'prepare') return 0;
    if (/^deferred\d*$/.test(name)) return 1 + Number(name.slice(8));
    if (/^composite\d*$/.test(name)) return 100 + Number(name.slice(9));
    return 100000; // final
  };
  const BLEND_FACTORS = new Map(Object.entries({
    ZERO: "zero", ONE: "one", SRC_COLOR: "src", ONE_MINUS_SRC_COLOR: "one-minus-src",
    DST_COLOR: "dst", ONE_MINUS_DST_COLOR: "one-minus-dst", SRC_ALPHA: "src-alpha",
    ONE_MINUS_SRC_ALPHA: "one-minus-src-alpha", DST_ALPHA: "dst-alpha",
    ONE_MINUS_DST_ALPHA: "one-minus-dst-alpha", SRC_ALPHA_SATURATE: "src-alpha-saturated",
  }));
  const FRAME_DEFAULTS = Object.fromEntries((root.GaiusShader2Core?.FRAME_TABLE || []).map(([name, , value]) => [name, value]));
  const S = {stages: [], errors: [], frame: 0, device: null, w: 0, h: 0, targets: new Map(), pipelines: new Map(), sampler: null,
    nearest: null, blit: null, dt: 0.016, last: 0, ubos: [], enabled: false, stats: {frames: 0, passes: 0, lastError: ""}};

  function blendState(value) {
    if (value === undefined || value === "off") return undefined;
    const factors = value.split(/\s+/).map(name => BLEND_FACTORS.get(name));
    if (factors.length !== 4 || factors.some(factor => !factor)) return null;
    return {color: {srcFactor: factors[0], dstFactor: factors[1]}, alpha: {srcFactor: factors[2], dstFactor: factors[3]}};
  }

  // ---- small matrix helpers (column-major, GL conventions) ------------------------------------------------------
  const mul = (a, b) => { const o = new Float32Array(16); for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) { let s = 0; for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k]; o[c * 4 + r] = s; } return o; };
  const rotX = a => { const c = Math.cos(a), s = Math.sin(a); return Float32Array.of(1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 0, 1); };
  const rotY = a => { const c = Math.cos(a), s = Math.sin(a); return Float32Array.of(c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, 0, 0, 0, 1); };
  const perspective = (fovy, aspect, n, f) => { const t = 1 / Math.tan(fovy / 2); return Float32Array.of(t / aspect, 0, 0, 0, 0, t, 0, 0, 0, 0, (f + n) / (n - f), -1, 0, 0, 2 * f * n / (n - f), 0); };
  function invert(m) {
    const inv = new Float32Array(16);
    inv[0] = m[5]*m[10]*m[15]-m[5]*m[11]*m[14]-m[9]*m[6]*m[15]+m[9]*m[7]*m[14]+m[13]*m[6]*m[11]-m[13]*m[7]*m[10];
    inv[4] = -m[4]*m[10]*m[15]+m[4]*m[11]*m[14]+m[8]*m[6]*m[15]-m[8]*m[7]*m[14]-m[12]*m[6]*m[11]+m[12]*m[7]*m[10];
    inv[8] = m[4]*m[9]*m[15]-m[4]*m[11]*m[13]-m[8]*m[5]*m[15]+m[8]*m[7]*m[13]+m[12]*m[5]*m[11]-m[12]*m[7]*m[9];
    inv[12] = -m[4]*m[9]*m[14]+m[4]*m[10]*m[13]+m[8]*m[5]*m[14]-m[8]*m[6]*m[13]-m[12]*m[5]*m[10]+m[12]*m[6]*m[9];
    inv[1] = -m[1]*m[10]*m[15]+m[1]*m[11]*m[14]+m[9]*m[2]*m[15]-m[9]*m[3]*m[14]-m[13]*m[2]*m[11]+m[13]*m[3]*m[10];
    inv[5] = m[0]*m[10]*m[15]-m[0]*m[11]*m[14]-m[8]*m[2]*m[15]+m[8]*m[3]*m[14]+m[12]*m[2]*m[11]-m[12]*m[3]*m[10];
    inv[9] = -m[0]*m[9]*m[15]+m[0]*m[11]*m[13]+m[8]*m[1]*m[15]-m[8]*m[3]*m[13]-m[12]*m[1]*m[11]+m[12]*m[3]*m[9];
    inv[13] = m[0]*m[9]*m[14]-m[0]*m[10]*m[13]-m[8]*m[1]*m[14]+m[8]*m[2]*m[13]+m[12]*m[1]*m[10]-m[12]*m[2]*m[9];
    inv[2] = m[1]*m[6]*m[15]-m[1]*m[7]*m[14]-m[5]*m[2]*m[15]+m[5]*m[3]*m[14]+m[13]*m[2]*m[7]-m[13]*m[3]*m[6];
    inv[6] = -m[0]*m[6]*m[15]+m[0]*m[7]*m[14]+m[4]*m[2]*m[15]-m[4]*m[3]*m[14]-m[12]*m[2]*m[7]+m[12]*m[3]*m[6];
    inv[10] = m[0]*m[5]*m[15]-m[0]*m[7]*m[13]-m[4]*m[1]*m[15]+m[4]*m[3]*m[13]+m[12]*m[1]*m[7]-m[12]*m[3]*m[5];
    inv[14] = -m[0]*m[5]*m[14]+m[0]*m[6]*m[13]+m[4]*m[1]*m[14]-m[4]*m[2]*m[13]-m[12]*m[1]*m[6]+m[12]*m[2]*m[5];
    inv[3] = -m[1]*m[6]*m[11]+m[1]*m[7]*m[10]+m[5]*m[2]*m[11]-m[5]*m[3]*m[10]-m[9]*m[2]*m[7]+m[9]*m[3]*m[6];
    inv[7] = m[0]*m[6]*m[11]-m[0]*m[7]*m[10]-m[4]*m[2]*m[11]+m[4]*m[3]*m[10]+m[8]*m[2]*m[7]-m[8]*m[3]*m[6];
    inv[11] = -m[0]*m[5]*m[11]+m[0]*m[7]*m[9]+m[4]*m[1]*m[11]-m[4]*m[3]*m[9]-m[8]*m[1]*m[7]+m[8]*m[3]*m[5];
    inv[15] = m[0]*m[5]*m[10]-m[0]*m[6]*m[9]-m[4]*m[1]*m[10]+m[4]*m[2]*m[9]+m[8]*m[1]*m[6]-m[8]*m[2]*m[5];
    let det = m[0]*inv[0]+m[1]*inv[4]+m[2]*inv[8]+m[3]*inv[12];
    det = det ? 1 / det : 0;
    for (let i = 0; i < 16; i++) inv[i] *= det;
    return inv;
  }


  const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const norm = a => { const l = Math.hypot(a[0], a[1], a[2]) || 1; return [a[0] / l, a[1] / l, a[2] / l]; };
  /**
   * Iris-style shadow camera for the frame: camera-relative light view (rotation + 100 blocks toward the light) and an
   * orthographic projection of +-halfPlane blocks (GL clip depth; the shadow program is compiled with glDepthRemap).
   * f = namedFrame(GaiusShaderOverride.frame). ubo = PackShadow contents: shadowModelView, shadowProjection and their inverses.
   */
  function shadowMatrices(f, halfPlane) {
    const t = ((f.dayTime !== undefined ? f.dayTime : 6000) % 24000) / 24000;
    const d = t - 0.25 - Math.floor(t - 0.25);
    const celestial = (d * 2 + (0.5 - Math.cos(d * Math.PI) / 2)) / 3;
    const sun = [-Math.sin(celestial * 2 * Math.PI), Math.cos(celestial * 2 * Math.PI), 0];
    const L = (celestial + 0.25) % 1 < 0.5 ? sun : sun.map(x => -x); // sunAngle < 0.5 is day
    const x = norm(cross([0, 0, 1], L)), y = cross(L, x);
    const view = Float32Array.of(x[0], y[0], L[0], 0, x[1], y[1], L[1], 0, x[2], y[2], L[2], 0, 0, 0, -100, 1);
    const n = 0.05, far = 256, h = halfPlane || 128;
    const proj = Float32Array.of(1 / h, 0, 0, 0, 0, 1 / h, 0, 0, 0, 0, -2 / (far - n), 0, 0, 0, -(far + n) / (far - n), 1);
    return {view, proj, ubo: Float32Array.of(...view, ...proj, ...invert(view), ...invert(proj)), celestial};
  }

  /** GaiusShaderOverride.frame (Float64Array from Shader2Pack.publishFrame) as the named fields frameValues reads. */
  function namedFrame(f) {
    if (!f || typeof f.length !== "number") return f || {};
    if (!f[19]) return {};
    return {frameCounter: f[0], gameTime: f[1], dayTime: f[2], rain: f[3], thunder: f[4], x: f[5], y: f[6], z: f[7], yaw: f[8], pitch: f[9],
      fov: f[10], eyeBlock: f[15], eyeSky: f[16], eyeInWater: f[17], dimension: f[18]};
  }

  /** Values for one frame (post stages and the WebGL2 post chain): frame state + derived fov + custom uniforms. */
  function frameValuesFor(width, height, projection) {
    const o = root.GaiusShaderOverride;
    const derived = projection && projection.length >= 8 && projection[1] > 0 ? {fov: 2 * Math.atan(1 / projection[1]) * 180 / Math.PI} : {};
    const values = Object.assign({}, FRAME_DEFAULTS, frameValues(Object.assign({}, namedFrame(o && o.frame), derived), width, height));
    values.iris_FogStart = values.fogStart;
    values.iris_FogEnd = values.fogEnd;
    if (o && o.custom && o.custom.evaluate) { try { Object.assign(values, o.custom.evaluate(Object.assign({}, values, {frameTime: S.dt}))); } catch (error) { S.stats.lastError = "custom uniforms: " + error.message; } }
    S.frame++;
    return values;
  }
  /** Per-frame values by Iris uniform name. `f` = GaiusShaderOverride.frame (Java publisher, optional). */
  function frameValues(f, w, h) {
    f = f || {};
    const rad = Math.PI / 180, aspect = w / h;
    const proj = perspective((f.fov || 70) * rad, aspect, 0.05, f.far || 512);
    const view = mul(rotX((f.pitch || 0) * rad), rotY(((f.yaw || 0) + 180) * rad));
    const t = ((f.dayTime !== undefined ? f.dayTime : 6000) % 24000) / 24000;
    const d = t - 0.25 - Math.floor(t - 0.25);
    const celestial = (d * 2 + (0.5 - Math.cos(d * Math.PI) / 2)) / 3;
    const dir = [-Math.sin(celestial * 2 * Math.PI), Math.cos(celestial * 2 * Math.PI), 0];
    const toView = v => [view[0] * v[0] + view[4] * v[1] + view[8] * v[2], view[1] * v[0] + view[5] * v[1] + view[9] * v[2], view[2] * v[0] + view[6] * v[1] + view[10] * v[2]];
    const sun = toView(dir).map(x => x * 100), moon = sun.map(x => -x);
    const cam = [f.x || 0, f.y || 0, f.z || 0];
    return {
      gbufferModelView: view, gbufferModelViewInverse: invert(view), gbufferProjection: proj, gbufferProjectionInverse: invert(proj),
      gbufferPreviousModelView: view, gbufferPreviousProjection: proj, cameraPosition: cam, previousCameraPosition: cam,
      sunPosition: sun, moonPosition: moon, shadowLightPosition: (celestial + 0.25) % 1 < 0.5 ? sun : moon, // Iris: sunAngle < 0.5 is day (celestial angle 0.75..0.25)
      sunAngle: (celestial + 0.25) % 1, worldTime: Math.floor(f.dayTime !== undefined ? f.dayTime % 24000 : 6000), frameTimeCounter: (S.frame / 60) % 3600,
      frameTime: S.dt, frameCounter: S.frame, viewWidth: w, viewHeight: h, aspectRatio: aspect, near: 0.05, far: f.far || 512, rainStrength: f.rain || 0, wetness: f.rain || 0,
      eyeBrightness: [(f.eyeBlock || 0) * 16, (f.eyeSky || 15) * 16], eyeBrightnessSmooth: [(f.eyeBlock || 0) * 16, (f.eyeSky || 15) * 16],
      isEyeInWater: f.eyeInWater || 0, screenBrightness: 1, pixelSize: [1 / w, 1 / h],
      worldDay: Math.floor((f.gameTime || 0) / 24000), thunderStrength: f.thunder || 0, cameraPositionFract: cam.map(c => c - Math.floor(c)), cameraPositionInt: cam.map(Math.floor),
      previousCameraPositionFract: cam.map(c => c - Math.floor(c)), previousCameraPositionInt: cam.map(Math.floor), eyePosition: [cam[0], cam[1] + 1.62, cam[2]], eyeAltitude: cam[1],
      playerLookVector: [-Math.sin((f.yaw || 0) * rad) * Math.cos((f.pitch || 0) * rad), -Math.sin((f.pitch || 0) * rad), Math.cos((f.yaw || 0) * rad) * Math.cos((f.pitch || 0) * rad)],
      // Vanilla Globals members for pipelines without a Globals UBO (profile programs read them from pkFrame).
      iris_GameTime: t, iris_CameraBlockPos: cam.map(Math.floor), iris_CameraOffset: cam.map(c => Math.floor(c) - c), iris_ScreenSize: [w, h], iris_GlintAlpha: 1,
    };
  }

  /** Writes `values` into a std140 buffer following compiled.uniforms ({name,type,count,offset}). */
  const I4 = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], I3 = [1, 0, 0, 0, 1, 0, 0, 0, 1];
  const QUAD_PROJECTION = [2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 1, 0, -1, -1, 0, 1];
  const QUAD_PROJECTION_INVERSE = [0.5, 0, 0, 0, 0, 0.5, 0, 0, 0, 0, 1, 0, 0.5, 0.5, 0, 1];
  const IDENTITY = {iris_TextureMatrix0: I4, iris_TextureMatrix1: I4, iris_ModelViewMatrix: I4, iris_ModelViewMatrixInverse: I4, iris_ProjectionMatrix: I4, iris_ProjectionMatrixInverse: I4, iris_NormalMatrix: I3};
  function fillUniforms(layout, values) {
    const bytes = new ArrayBuffer(layout.packFrame.byteLength), f32 = new Float32Array(bytes), i32 = new Int32Array(bytes);
    for (const u of layout.uniforms) {
      let v = values[u.name];
      if (v === undefined && layout.packPosition) {
        if (u.name === "iris_ProjectionMatrix") v = QUAD_PROJECTION;
        if (u.name === "iris_ProjectionMatrixInverse") v = QUAD_PROJECTION_INVERSE;
      }
      if (v === undefined && IDENTITY[u.name]) v = IDENTITY[u.name];
      if (v === undefined) continue;
      const at = u.offset / 4, isInt = /^(int|ivec|bool|bvec|uint|uvec)/.test(u.type);
      const put = (i, x) => { (isInt ? i32 : f32)[i] = typeof x === "boolean" ? +x : x; };
      if (u.count) continue; // arrays are left at zero
      if (u.type === "mat4") for (let i = 0; i < 16; i++) put(at + i, v[i]);
      else if (u.type === "mat3") for (let c = 0; c < 3; c++) for (let r = 0; r < 3; r++) put(at + c * 4 + r, v[c * 3 + r] === undefined ? 0 : v[c * 3 + r]);
      else if (Array.isArray(v) || ArrayBuffer.isView(v)) for (let i = 0; i < v.length; i++) put(at + i, v[i]);
      else put(at, v);
    }
    return bytes;
  }

  // ---- GPU resources ------------------------------------------------------------------------------------------------
  const FULLSCREEN_VERTEX = `@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u)); return vec4f(p * 2.0 - 1.0, 0.0, 1.0); }`;
  const BLIT = `${FULLSCREEN_VERTEX}
@group(0) @binding(0) var src: texture_2d<f32>;
@fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f { return textureLoad(src, vec2i(pos.xy), 0); }`;

  // Mip chains for buffers the pack reads with textureLod (colortexNMipmapEnabled): box-filter downsample passes.
  const wantsMips = id => { const o = root.GaiusShaderOverride; return !!(o && o.mipIds && o.mipIds.has(id)); };
  const mipCount = (w, h) => Math.floor(Math.log2(Math.max(w, h))) + 1;
  const MIPDOWN = `${FULLSCREEN_VERTEX}
@group(0) @binding(0) var src: texture_2d<f32>;
@fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let p = vec2i(pos.xy) * 2; let d = vec2i(textureDimensions(src)) - vec2i(1);
  return (textureLoad(src, min(p, d), 0) + textureLoad(src, min(p + vec2i(1, 0), d), 0) + textureLoad(src, min(p + vec2i(0, 1), d), 0) + textureLoad(src, min(p + vec2i(1, 1), d), 0)) * 0.25;
}`;
  function generateMips(encoder, texture) {
    const n = texture.mipLevelCount || 1;
    if (n < 2) return;
    let p = S.pipelines.get("mipdown");
    if (!p) {
      const m = S.device.createShaderModule({code: MIPDOWN});
      p = S.device.createRenderPipeline({layout: "auto", vertex: {module: m, entryPoint: "vs"}, fragment: {module: m, entryPoint: "fs", targets: [{format: FORMAT}]}});
      S.pipelines.set("mipdown", p);
    }
    for (let l = 1; l < n; l++) {
      const pass = encoder.beginRenderPass({colorAttachments: [{view: texture.createView({baseMipLevel: l, mipLevelCount: 1}), loadOp: "clear", storeOp: "store", clearValue: {r: 0, g: 0, b: 0, a: 0}}]});
      pass.setPipeline(p);
      pass.setBindGroup(0, S.device.createBindGroup({layout: p.getBindGroupLayout(0), entries: [{binding: 0, resource: texture.createView({baseMipLevel: l - 1, mipLevelCount: 1})}]}));
      pass.draw(3); pass.end();
    }
  }
  function bufferTarget(id, w, h) {
    let t = S.targets.get(id);
    if (t && t.w === w && t.h === h) return t;
    if (t && !t.external) for (const x of t.tex) { try { x.destroy(); } catch (e) {} }
    else if (t && t.partner) { try { t.partner.destroy(); } catch (e) {} }
    const mrt = root.GaiusWebGpu && root.GaiusWebGpu.shaderMrt, o = root.GaiusShaderOverride;
    const slot = o && o.mrt && o.mrt.buffers ? o.mrt.buffers.indexOf(id) : -1;
    if (slot >= 0 && mrt && mrt.textures[slot]) {
      // The world pass writes tex[0] every frame; tex[1] is the flip partner for programs that read and write it.
      const mips = mrt.textures[slot].mipLevelCount || 1;
      const alt = S.device.createTexture({label: "gaius pack colortex" + id + " flip", size: [w, h], format: FORMAT, mipLevelCount: mips, usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_SRC});
      const one = x => x.createView({baseMipLevel: 0, mipLevelCount: 1});
      t = {tex: [mrt.textures[slot], alt], views: [one(mrt.textures[slot]), one(alt)], sampleViews: [mrt.textures[slot].createView(), alt.createView()], w, h, external: true, cur: 0, partner: alt};
    } else {
      const mips = wantsMips(id) ? mipCount(w, h) : 1;
      const make = () => S.device.createTexture({label: "gaius pack colortex" + id, size: [w, h], format: FORMAT, mipLevelCount: mips, usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_SRC});
      const a = make(), b = make();
      const one = x => x.createView({baseMipLevel: 0, mipLevelCount: 1});
      t = {tex: [a, b], views: [one(a), one(b)], sampleViews: [a.createView(), b.createView()], w, h, external: false, cur: 0};
    }
    S.targets.set(id, t);
    return t;
  }

  function blitPipeline(format) {
    const key = "blit|" + format;
    let p = S.pipelines.get(key);
    if (!p) {
      const m = S.device.createShaderModule({code: BLIT});
      p = S.device.createRenderPipeline({layout: "auto", vertex: {module: m, entryPoint: "vs"}, fragment: {module: m, entryPoint: "fs", targets: [{format}]}});
      S.pipelines.set(key, p);
    }
    return p;
  }

  const DEPTH_GL = `${FULLSCREEN_VERTEX}
struct U { v: vec4f, w: vec4f }
@group(0) @binding(0) var dep: texture_depth_2d;
@group(0) @binding(1) var<uniform> u: U;
@fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let d = textureLoad(dep, vec2i(pos.xy), 0);
  if (d <= 0.0000001) { return vec4f(1.0, 0.0, 0.0, 1.0); }
  let vz = u.v.y / (d * u.v.z - u.v.x);
  let ndc = (u.w.x * vz + u.w.y) / (-vz);
  return vec4f(ndc * 0.5 + 0.5, 0.0, 0.0, 1.0);
}`;
  // Vanilla renders reversed-Z with its own projection; packs expect GL depth for a standard projection (sky = 1.0).
  function glDepth(encoder, depthView, width, height, vanilla, gl) {
    const d = S.device;
    if (!S.depthGL || S.depthGL.width !== width || S.depthGL.height !== height) {
      if (S.depthGL) S.depthGL.destroy();
      S.depthGL = d.createTexture({label: "gaius pack depthtex", size: [width, height], format: "r32float", usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_SRC});
      S.depthGLView = S.depthGL.createView();
    }
    if (!S.depthPipeline) {
      const m = d.createShaderModule({code: DEPTH_GL});
      S.depthPipeline = d.createRenderPipeline({layout: "auto", vertex: {module: m, entryPoint: "vs"}, fragment: {module: m, entryPoint: "fs", targets: [{format: "r32float"}]}});
      S.depthUbo = d.createBuffer({size: 32, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST});
    }
    // vanilla = [m00, m11, m20, m21, m22, m23, m32, m33] from BrowserQualityFrame
    d.queue.writeBuffer(S.depthUbo, 0, Float32Array.of(vanilla[4], vanilla[6], vanilla[5], 0, gl[10], gl[14], 0, 0));
    const pass = encoder.beginRenderPass({colorAttachments: [{view: S.depthGLView, loadOp: "clear", storeOp: "store", clearValue: {r: 1, g: 0, b: 0, a: 1}}]});
    pass.setPipeline(S.depthPipeline);
    pass.setBindGroup(0, d.createBindGroup({layout: S.depthPipeline.getBindGroupLayout(0), entries: [{binding: 0, resource: depthView}, {binding: 1, resource: {buffer: S.depthUbo}}]}));
    pass.draw(3); pass.end();
    return S.depthGLView;
  }

  // A plain GLSL sampler2D translates to texture_2d<f32>, which cannot bind a depth-aspect view.
  function shadowDepth(encoder, extra) {
    const d = S.device;
    if (!extra.postShadowDepth) {
      const texture = d.createTexture({label: "gaius pack post shadowtex", size: [extra.depth.width, extra.depth.height],
        format: "r32float", usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING});
      extra.postShadowDepth = texture.createView();
    }
    let pipeline = S.pipelines.get("shadow-depth-copy");
    if (!pipeline) {
      const code = `${FULLSCREEN_VERTEX}
@group(0) @binding(0) var src: texture_depth_2d;
@fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) f32 { return textureLoad(src, vec2i(pos.xy), 0); }`;
      const module = d.createShaderModule({code});
      pipeline = d.createRenderPipeline({layout: "auto", vertex: {module, entryPoint: "vs"}, fragment: {module, entryPoint: "fs", targets: [{format: "r32float"}]}});
      S.pipelines.set("shadow-depth-copy", pipeline);
    }
    const pass = encoder.beginRenderPass({colorAttachments: [{view: extra.postShadowDepth, loadOp: "clear", storeOp: "store", clearValue: {r: 1, g: 0, b: 0, a: 1}}]});
    pass.setPipeline(pipeline);
    pass.setBindGroup(0, d.createBindGroup({layout: pipeline.getBindGroupLayout(0), entries: [{binding: 0, resource: extra.shadow.view}]}));
    pass.draw(3);
    pass.end();
    return extra.postShadowDepth;
  }

  function stagePipeline(stage, targetFormats) {
    if (stage.pipeline && stage.pipelineKey === targetFormats.join(",")) return stage.pipeline;
    const d = S.device, c = stage.compiled, L = c.layout;
    const frameVis = GPUShaderStage.VERTEX | GPUShaderStage.FRAGMENT;
    const g0 = d.createBindGroupLayout({entries: [{binding: 0, visibility: frameVis, buffer: {type: "uniform"}}]});
    const entries = [];
    for (const s of L.samplers) {
      if (s.textureStages.length) entries.push({binding: s.textureBinding, visibility: GPUShaderStage.FRAGMENT | GPUShaderStage.VERTEX, texture: {sampleType: "unfilterable-float"}});
      if (s.samplerStages.length) entries.push({binding: s.samplerBinding, visibility: GPUShaderStage.FRAGMENT | GPUShaderStage.VERTEX, sampler: {type: "non-filtering"}});
    }
    const g1 = d.createBindGroupLayout({entries});
    const vm = d.createShaderModule({code: c.vertex.wgsl, label: stage.name + ".vsh"}), fm = d.createShaderModule({code: c.fragment.wgsl, label: stage.name + ".fsh"});
    stage.pipeline = d.createRenderPipeline({label: "gaius pack " + stage.name, layout: d.createPipelineLayout({bindGroupLayouts: [g0, g1]}),
      vertex: {module: vm, entryPoint: "main"}, fragment: {module: fm, entryPoint: "main", targets: targetFormats.map(format => format ? {format, blend: stage.blend} : null)}});
    stage.pipelineKey = targetFormats.join(",");
    stage.g1 = g1;
    stage.g0 = g0;
    return stage.pipeline;
  }

  /** mode "prepare": the pack's `prepare` programs, run at the start of the level (before the world pass) into the colortex buffers. */
  function run(colorId, depthId, width, height, projection, mode) {
    const prepare = mode === "prepare";
    const compute = root.GaiusShader2Compute;
    const composites = !prepare && compute?.composites();
    if (!S.enabled && !composites?.length) return false;
    if (prepare && !S.stages.some(x => x.name === "prepare")) return false;
    const gpu = root.GaiusWebGpu;
    const color = prepare ? null : gpu.debugObject(-colorId), depth = !prepare && depthId < 0 ? gpu.debugObject(-depthId) : null;
    if (!color && !prepare) return false;
    const encoder = gpu.externalEncoder();
    if (!encoder) return false;
    S.device = gpu.device;
    try {
      const d = S.device;
      if (S.w !== width || S.h !== height) { S.w = width; S.h = height; }
      if (!S.sampler) S.sampler = d.createSampler({minFilter: "nearest", magFilter: "nearest"});
      const o = root.GaiusShaderOverride;
      const extra = o && o.extraResources ? o.extraResources() : null;
      // Field of view from the projection (m11 = 1 / tan(fov / 2)); the Java frame publisher supplies the rest when enabled.
      const derived = projection && projection.length >= 8 && projection[1] > 0 ? {fov: 2 * Math.atan(1 / projection[1]) * 180 / Math.PI} : {};
      const values = Object.assign({}, FRAME_DEFAULTS, frameValues(Object.assign({}, namedFrame(o && o.frame), derived), width, height));
      // The post hook has no environmental fog UBO. Use the existing no-fog defaults
      // for its legacy names: a zero-length range can fog the entire scene.
      values.iris_FogStart = values.fogStart;
      values.iris_FogEnd = values.fogEnd;
      // The post chain samples the replay recorded immediately before endLevel. Its
      // matrices differ from the prior replay still in the terrain's shadow UBO.
      const shadow = gpu.shaderMrt && gpu.shaderMrt.shadow;
      if (!prepare && extra && shadow && shadow.on && shadow.pending) extra.postShadowMatrices = shadow.pending;
      if (extra && extra.postShadowMatrices) {
        const matrices = extra.postShadowMatrices;
        values.shadowModelView = matrices.subarray(0, 16);
        values.shadowProjection = matrices.subarray(16, 32);
        values.shadowModelViewInverse = matrices.subarray(32, 48);
        values.shadowProjectionInverse = matrices.subarray(48, 64);
      }
      if (o && o.custom && o.custom.evaluate) {
        try { Object.assign(values, o.custom.evaluate(Object.assign({}, values, {frameTime: S.dt}))); } catch (error) { S.stats.lastError = "custom uniforms: " + error.message; }
      }
      if (!prepare) { const t = performance.now() / 1000; S.dt = Math.min(0.1, Math.max(0.001, S.last ? t - S.last : 0.016)); S.last = t; S.frame++; }
      S.stats.projection = projection ? (projection.length || typeof projection) : null;
      // Compute-only chains need no fullscreen buffers or presentation blit.
      if (!S.enabled) {
        for (const name of composites) compute.phase(name, encoder, width, height, values);
        return true;
      }
      // Uniform buffers of earlier frames are destroyed two frames later (the game submits the encoder after this call).
      while (S.ubos.length > S.stages.length * 2) { try { S.ubos.shift().destroy(); } catch (e) {} }
      if (!prepare) for (const t of S.targets.values()) if (t.external) t.cur = 0; // the world pass wrote tex[0]
      // colortex0 := scene color
      const ct0 = prepare ? null : bufferTarget(0, width, height);
      const blit = prepare ? null : blitPipeline(FORMAT);
      if (!prepare) {
        const pass = encoder.beginRenderPass({colorAttachments: [{view: ct0.views[ct0.cur], loadOp: "clear", storeOp: "store", clearValue: {r: 0, g: 0, b: 0, a: 0}}]});
        pass.setPipeline(blit);
        pass.setBindGroup(0, d.createBindGroup({layout: blit.getBindGroupLayout(0), entries: [{binding: 0, resource: color.createView()}]}));
        pass.draw(3); pass.end();
        if (wantsMips(0)) generateMips(encoder, ct0.tex[ct0.cur]);
      }
      // Buffers the world pass wrote (MRT attachments) also need their mip chains before the programs read them.
      if (!prepare) for (const t of S.targets.values()) if (t.external && t.tex[0].mipLevelCount > 1) generateMips(encoder, t.tex[0]);
      let depthView = null;
      if (depth && !prepare) {
        const vanilla = projection && projection.length >= 8 ? projection : null;
        const gl = perspective((derived.fov || (o && o.frame && o.frame.fov) || 70) * Math.PI / 180, width / height, 0.05, (o && o.frame && o.frame.far) || 512);
        depthView = vanilla ? glDepth(encoder, depth.createView({aspect: "depth-only"}), width, height, vanilla, gl) : depth.createView({aspect: "depth-only"});
      }
      const fallback = bufferTarget(-1, 1, 1);
      // Iris runs `prepare` before the world is drawn; running it here would overwrite the scene, so it is skipped for now.
      const preparedIds = new Set();
      let sampledShadowDepth;
      const frameStages = composites?.length ? [...S.stages, ...composites.filter(n => !S.stages.some(s => s.name === n)).map(name => ({name}))]
        .sort((a, b) => order(a.name) - order(b.name)) : S.stages;
      for (const stage of frameStages.filter(x => (x.name === 'prepare') === prepare).slice(0, S.limit === undefined ? frameStages.length : S.limit)) {
        if (!prepare && composites?.includes(stage.name)) compute.phase(stage.name, encoder, width, height, values);
        if (!stage.compiled) continue;
        const c = stage.compiled, L = c.layout;
        const writes = L.writes;
        if (prepare) for (const id of writes) if (id !== null && id !== undefined) preparedIds.add(id);
        const toScreen = L.presentation;
        const targets = [];
        const formats = [];
        if (toScreen) { targets.push({view: color.createView(), loadOp: "load", storeOp: "store"}); formats.push(color.format); }
        else {
          for (const id of writes) {
            if (id === null || id === undefined) { targets.push(null); formats.push(null); continue; }
            const t = bufferTarget(id, width, height);
            const flip = c.flip.includes(id);
            const index = flip ? 1 - t.cur : t.cur;
            targets.push({view: t.views[index], loadOp: "load", storeOp: "store", _t: t, _flip: flip});
            formats.push(FORMAT);
          }
        }
        if (!formats.some(Boolean)) continue; // no usable output: a pipeline without attachments is invalid
        const pipeline = stagePipeline(stage, formats);
        if (!stage.zeroUniforms) {
          stage.zeroUniforms = c.uniforms.filter(u => u.count || (values[u.name] === undefined && !Object.hasOwn(IDENTITY, u.name))).map(u => u.name);
        }
        const ubo = d.createBuffer({size: Math.max(16, L.packFrame.byteLength), usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST});
        d.queue.writeBuffer(ubo, 0, fillUniforms({packFrame: L.packFrame, uniforms: c.uniforms, packPosition: L.packPosition}, values));
        const entries = [];
        for (const s of L.samplers) {
          if (s.textureStages.length) {
            let view;
            if (s.source === "colortex") { const t = bufferTarget(s.id, width, height); view = (t.sampleViews || t.views)[t.cur]; }
            else if (s.source === "depthtex" && depthView) view = depthView;
            else if (s.source === "other" && extra && s.name === "noisetex") view = extra.noisetex.view;
            else if (s.source === "other" && extra && s.name === "shadowcolor0") view = extra.shadowcolor0.view;
            else if (s.source === "other" && extra && /^shadowtex\d*$/.test(s.name) && s.type === "sampler2D") view = sampledShadowDepth ??= shadowDepth(encoder, extra);
            else view = fallback.views[0];
            entries.push({binding: s.textureBinding, resource: view});
          }
          if (s.samplerStages.length) entries.push({binding: s.samplerBinding, resource: s.name === "noisetex" && extra ? extra.noisetex.nearestRepeat : S.sampler});
        }
        if (!targets.some(t => t)) continue; // nothing to write (all outputs unused): a pass without attachments is invalid
        const pass = encoder.beginRenderPass({colorAttachments: targets.map(t => t && {view: t.view, loadOp: t.loadOp, storeOp: t.storeOp, clearValue: {r: 0, g: 0, b: 0, a: 0}})});
        pass.setPipeline(pipeline);
        pass.setBindGroup(0, d.createBindGroup({layout: stage.g0, entries: [{binding: 0, resource: {buffer: ubo}}]}));
        pass.setBindGroup(1, d.createBindGroup({layout: stage.g1, entries}));
        if (L.packPosition) {
          if (!S.quadIndices) {
            S.quadIndices = d.createBuffer({size: 12, usage: GPUBufferUsage.INDEX | GPUBufferUsage.COPY_DST});
            d.queue.writeBuffer(S.quadIndices, 0, Uint16Array.of(0, 1, 2, 2, 3, 0));
          }
          pass.setIndexBuffer(S.quadIndices, "uint16");
          pass.drawIndexed(6);
        } else pass.draw(L.vertexCount || 3);
        pass.end();
        for (const t of targets) if (t && t._t && t._t.tex[0].mipLevelCount > 1) generateMips(encoder, t._t.tex[t._flip ? 1 - t._t.cur : t._t.cur]);
        for (const t of targets) if (t && t._flip) t._t.cur = 1 - t._t.cur;
        S.stats.passes++;
        S.ubos.push(ubo);
      }
      if (prepare) { if (o) o.preparedIds = preparedIds; return true; }
      S.stats.frames++;
      return true;
    } catch (error) {
      S.stats.lastError = String(error && error.message || error);
      S.enabled = false; // stop after the first failure; the game keeps rendering without the chain
      return false;
    }
  }

  function bufferFallback() { /* 1x1 black used where a pack samples a buffer the page does not own */ }
  async function setup(stages) {
    S.stages = stages; S.enabled = stages.length > 0; S.errors = []; S.pipelines.clear();
    for (const t of S.targets.values()) if (!t.external) for (const x of t.tex) { try { x.destroy(); } catch (e) {} }
    S.targets.clear();
    const dev = root.GaiusWebGpu && root.GaiusWebGpu.device;
    if (dev) {
      S.device = dev;
      const black = dev.createTexture({size: [1, 1], format: FORMAT, usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.RENDER_ATTACHMENT});
      S.targets.set(-1, {tex: [black], views: [black.createView()], w: 1, h: 1, external: true, cur: 0});
    }
  }
  function stop() { S.enabled = false; S.stages = []; }
  root.GaiusShader2Post = {
    blendState, shadowMatrices, namedFrame, frameValues, frameValuesFor, fillUniforms, run, setup, stop, ORDER,
    depthTexture: () => S.depthGL, targets: () => S.targets, enabled: () => S.enabled,
    hasCompositeCompute: () => !!root.GaiusShader2Compute?.composites().length,
    setLimit: n => { S.limit = n; },
    patchStage(name, from, to) {
      const stage = S.stages.find(s => s.name === name);
      if (!stage || !stage.compiled.fragment.wgsl.includes(from)) return false;
      stage.compiled.fragment.wgsl = stage.compiled.fragment.wgsl.replace(from, to);
      stage.pipeline = null;
      return true;
    },
    stageSources(name) {
      const compiled = S.stages.find(s => s.name === name)?.compiled;
      return compiled && {vertex: compiled.vertex.wgsl, fragment: compiled.fragment.wgsl};
    },
    state: () => ({
      stages: S.stages.map(s => s.name),
      zeroUniforms: Object.fromEntries(S.stages.filter(s => s.zeroUniforms?.length).map(s => [s.name, s.zeroUniforms])),
      ...S.stats, enabled: S.enabled,
    }),
  };
})(typeof globalThis !== "undefined" ? globalThis : this);
