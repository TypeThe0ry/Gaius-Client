// Original Gaius code (MIT). WebGPU-only compute pass lifecycle for opt-in packs.
(function (root) {
  'use strict';
  const budgetBytes = 128 * 1024 * 1024;
  const family = name => /^(setup|begin|shadowcomp|prepare|deferred|composite)(\d*)(?:_([a-z]))?$/.exec(name);
  const key = name => { const [, kind, index, suffix] = family(name); return [kind, Number(index), suffix || '']; };
  let active = null, pending = null, wasm = null;

  function stop() {
    pending = null;
    const old = active;
    active = null;
    if (!old) return;
    for (const entry of old.images.values()) entry.texture.destroy();
    for (const texture of old.copies.values()) texture.destroy();
    for (const list of old.buffers) for (const buffer of list) buffer.destroy();
  }

  async function translator() {
    const url = root.__gaiusShader2ComputeWasm;
    if (!url || !root.GaiusShaderXlatJob) throw new Error('opt-in compute translator is not installed');
    if (!wasm) wasm = fetch(url).then(async response => {
      if (!response.ok) throw new Error(`compute translator HTTP ${response.status}`);
      return root.GaiusShaderXlatJob.instantiateSync(await WebAssembly.compile(await response.arrayBuffer()));
    }).catch(error => { wasm = null; throw error; });
    return wasm;
  }

  async function pipeline(device, c, label) {
    if (c.localSize.length !== 3 || c.localSize.some((v, i) => !Number.isInteger(v) || v < 1 || v > device.limits['maxComputeWorkgroupSize' + 'XYZ'[i]]) ||
        c.localSize.reduce((a, b) => a * b, 1) > device.limits.maxComputeInvocationsPerWorkgroup) {
      throw new Error(`workgroup ${c.localSize.join('×')} exceeds device limits`);
    }
    device.pushErrorScope('validation');
    let module, moduleError;
    try {
      module = device.createShaderModule({label, code: c.wgsl});
    } finally { moduleError = await device.popErrorScope(); }
    const messages = (await module.getCompilationInfo()).messages.filter(m => m.type === 'error');
    if (messages.length) throw new Error(messages.map(m => `${m.lineNum}: ${m.message}`).join('\n'));
    if (moduleError) throw new Error(moduleError.message);
    // An explicit layout supports textureLoad of unfilterable float textures.
    const entries = c.bindings.map(b => {
      const visibility = GPUShaderStage.COMPUTE;
      let resource;
      if (b.type === 'uniform') resource = {buffer: {type: 'uniform', minBindingSize: b.size}};
      else if (b.type === 'storage-texture') resource = {storageTexture: {access: {read: 'read-only', write: 'write-only', read_write: 'read-write'}[b.access], format: b.format, viewDimension: b.dim}};
      else if (b.type === 'texture') resource = {texture: {sampleType: b.sampleKind === 'float' && !b.sampled ? 'unfilterable-float' : b.sampleKind, viewDimension: b.dim, multisampled: b.multisampled}};
      else if (b.type === 'sampler') resource = {sampler: {type: b.comparison ? 'comparison' : 'filtering'}};
      else throw new Error(`unsupported compute binding type ${b.type}`);
      return {binding: b.binding, visibility, ...resource};
    });
    // Validation of explicit layout descriptions is synchronous on the device timeline.
    device.pushErrorScope('validation');
    let group, layout, layoutError;
    try {
      group = device.createBindGroupLayout({entries});
      layout = device.createPipelineLayout({bindGroupLayouts: [group]});
    } finally { layoutError = await device.popErrorScope(); }
    if (layoutError) throw new Error(layoutError.message);
    const gpu = await device.createComputePipelineAsync({label, layout, compute: {module, entryPoint: c.entry}});
    return {gpu, group};
  }

  async function install(device, api, files, dim, options = {}) {
    stop();
    const ticket = pending = {};
    const programs = new Map(), errors = [];
    const names = [...new Set(Object.keys(files).flatMap(path => {
      const m = /^shaders\/(?:([^/]+)\/)?([^/]+)\.csh$/.exec(path);
      return m && (!m[1] || m[1] === dim) && family(m[2]) ? [m[2]] : [];
    }))].sort((a, b) => { const x = key(a), y = key(b); return x[0].localeCompare(y[0]) || x[1] - y[1] || x[2].localeCompare(y[2]); });
    if (!names.length) return errors;
    const xlat = await translator();
    for (const name of names) {
      if (pending !== ticket) return errors;
      if (key(name)[0] === 'deferred') { errors.push(`${name}: opaque/translucent boundary unavailable`); continue; }
      const local = `shaders/${dim}/${name}.csh`;
      try {
        const compiled = root.GaiusShader2Core.compileCompute({api, xlat}, files, Object.hasOwn(files, local) ? local : `shaders/${name}.csh`, {...options, honorProgramEnabled: true});
        if (!compiled) continue;
        const images = [...compiled.images.values()];
        for (const b of compiled.bindings) {
          if (b.type !== 'storage-texture' && b.type !== 'texture') continue;
          const image = b.type === 'storage-texture' ? compiled.images.get(b.name) : images.find(i => i.sampler === b.name);
          if (!image || !image.format) throw new Error('compute texture needs a supported image.*: ' + b.name);
          if (`${image.size.length}d` !== b.dim || (b.type === 'storage-texture' && image.format[1] !== b.format)) throw new Error('image.* does not match compute binding: ' + b.name);
          if (b.type === 'texture') {
            const format = image.format[1];
            const kind = format.endsWith('uint') ? 'uint' : format.endsWith('sint') ? 'sint' : 'float';
            if (kind !== b.sampleKind || (b.sampled && /^(?:r|rgba)32float$/.test(format) && !device.features.has('float32-filterable'))) throw new Error('image.* sample type unsupported: ' + b.name);
          }
        }
        programs.set(name, {compiled, ...(await pipeline(device, compiled, name))});
      } catch (error) { errors.push(`${name}: ${error.message}`); }
    }
    if (pending === ticket && programs.size) active = {device, programs, images: new Map(), copies: new Map(), samplers: new Map(),
      buffers: [[], [], []], bytes: 0, tick: 0, size: '', counts: {}, errors};
    return errors;
  }

  function texture(s, image, w, h) {
    const {name, format, relative} = image;
    const size = image.size.map((n, i) => relative && i < 2 ? Math.max(1, Math.floor(n * (i ? h : w))) : n);
    if (!format || ![2, 3].includes(size.length) || size.some(n => !Number.isSafeInteger(n) || n <= 0)) throw new Error('invalid image.* shape or format: ' + name);
    const cached = s.images.get(name);
    const dim = size.length === 3 ? '3d' : '2d';
    if (size.some(n => n > s.device.limits[dim === '3d' ? 'maxTextureDimension3D' : 'maxTextureDimension2D'])) throw new Error('image.* exceeds device limits: ' + name);
    const bytes = size.reduce((a, b) => a * b, format[2]);
    if (cached) {
      if (String(cached.size) === String(size) && cached.texture.format === format[1]) return cached;
      throw new Error('conflicting image.* declarations: ' + name);
    }
    if (s.bytes + bytes > budgetBytes) throw new Error('compute image memory budget: ' + name);
    const texture = s.device.createTexture({label: name, size, dimension: dim, format: format[1],
      usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.STORAGE_BINDING | GPUTextureUsage.COPY_SRC | GPUTextureUsage.COPY_DST});
    const entry = {texture, size, bytes, view: texture.createView()};
    s.bytes += bytes;
    s.images.set(name, entry);
    return entry;
  }

  function copy(s, image, zero) {
    const t = image.texture;
    const key = `${zero ? 'zero' : t.label}:${t.format}:${image.size.join('x')}`;
    let src = s.copies.get(key);
    if (!src) {
      if (s.bytes + image.bytes > budgetBytes) throw new Error('compute image snapshot memory budget: ' + t.label);
      src = s.device.createTexture({size: image.size, dimension: t.dimension, format: t.format,
        usage: zero ? GPUTextureUsage.COPY_SRC : GPUTextureUsage.COPY_DST | GPUTextureUsage.TEXTURE_BINDING});
      s.bytes += image.bytes;
      s.copies.set(key, src);
    }
    return src;
  }

  function dispatch(s, p, name, encoder, w, h, values) {
    const c = p.compiled, d = s.device;
    const dimensions = c.dispatch.relative ? [Math.ceil(w * c.dispatch.counts[0] / c.localSize[0]), Math.ceil(h * c.dispatch.counts[1] / c.localSize[1]), 1] : c.dispatch.counts;
    if (dimensions.some(x => !(x > 0 && x <= d.limits.maxComputeWorkgroupsPerDimension))) throw new Error('dispatch exceeds device limits');
    const writes = new Set(c.bindings.filter(b => b.type === 'storage-texture').map(b => b.name));
    const entries = c.bindings.map(b => {
      let resource;
      if (b.type === 'uniform') {
        const bytes = root.GaiusShader2Post.fillUniforms(c.layout, {...c.defaults, ...values});
        const buffer = d.createBuffer({size: Math.max(16, bytes.byteLength, b.size), usage: GPUBufferUsage.UNIFORM, mappedAtCreation: true});
        new Uint8Array(buffer.getMappedRange()).set(new Uint8Array(bytes));
        buffer.unmap(); s.buffers[s.tick % 3].push(buffer);
        resource = {buffer};
      } else if (b.type === 'sampler') {
        const k = !!b.comparison;
        if (!s.samplers.has(k)) s.samplers.set(k, d.createSampler(k ? {compare: 'less-equal'} : {minFilter: 'nearest', magFilter: 'nearest'}));
        resource = s.samplers.get(k);
      } else {
        const spec = b.type === 'storage-texture' ? c.images.get(b.name) : [...c.images.values()].find(i => i.sampler === b.name);
        const img = texture(s, spec, w, h);
        if (b.type === 'texture' && writes.has(spec.name)) {
          // GLSL may sample A/B and branch on frame parity to write one of them.
          // WebGPU usage is checked statically: snapshot the sampled contents of any aliased image.
          const snapshot = copy(s, img, false);
          encoder.copyTextureToTexture({texture: img.texture}, {texture: snapshot}, img.size);
          resource = snapshot.createView();
        } else resource = img.view;
      }
      return {binding: b.binding, resource};
    });
    const group = d.createBindGroup({layout: p.group, entries});
    const pass = encoder.beginComputePass({label: name});
    pass.setPipeline(p.gpu); pass.setBindGroup(0, group); pass.dispatchWorkgroups(...dimensions); pass.end();
    s.counts[name] = (s.counts[name] || 0) + 1;
  }

  function phase(name, encoder, w, h, values) {
    const s = active;
    if (!s || !encoder || !(w > 0 && h > 0)) return;
    const run = prefix => {
      for (const [n, p] of s.programs) {
        if (n !== prefix && !n.startsWith(prefix + '_')) continue;
        try { dispatch(s, p, n, encoder, w, h, {...values, frameCounter: s.tick - 1}); }
        catch (error) { s.errors.push(`${n}: ${error.message}`); s.programs.delete(n); }
      }
    };
    const runFamily = kind => {
      for (const n of new Set([...s.programs.keys()].filter(n => key(n)[0] === kind).map(n => n.split('_')[0]))) run(n);
    };
    if (name === 'begin') {
      s.tick++;
      for (const b of s.buffers[s.tick % 3].splice(0)) b.destroy();
      if (s.size !== `${w}x${h}`) {
        // Reset the image set together: setup can initialize both fixed and relative images.
        for (const i of s.images.values()) i.texture.destroy();
        for (const t of s.copies.values()) t.destroy();
        s.images.clear(); s.copies.clear(); s.bytes = 0;
        for (const p of s.programs.values()) p.clears = null;
        s.size = `${w}x${h}`;
        runFamily('setup');
      }
      const cleared = new Set();
      for (const [n, p] of s.programs) {
        try {
          if (!p.clears) p.clears = [...p.compiled.images.values()].filter(i => i.clear && p.compiled.bindings.some(b => i.name === b.name || i.sampler === b.name));
          for (const spec of p.clears) if (!cleared.has(spec.name)) {
            const img = texture(s, spec, w, h), clear = copy(s, img, true);
            encoder.copyTextureToTexture({texture: clear}, {texture: img.texture}, img.size);
            cleared.add(spec.name);
          }
        } catch (error) { s.errors.push(`${n}: ${error.message}`); s.programs.delete(n); }
      }
      runFamily('begin');
    } else if (name === 'shadowcomp' || name === 'prepare') runFamily(name);
    else run(name);
  }

  function composites() {
    return active ? [...new Set([...active.programs.keys()].filter(n => key(n)[0] === 'composite').map(n => n.split('_')[0]))] : [];
  }
  root.GaiusShader2Compute = {install, stop, phase, composites, translator, pipeline,
    ready: () => !!active, texture: name => active?.images.get(name)?.texture,
    state: () => active && {dispatches: {...active.counts}, errors: active.errors.slice(), bytes: active.bytes}};
})(globalThis);
