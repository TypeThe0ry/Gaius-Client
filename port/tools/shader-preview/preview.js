// Optional 26.3 WebGPU extension. Uses the existing world-end hook and frame encoder.
(() => {
  const root = globalThis;
  const order = ['composite', 'final'];
  const maxExpanded = 256 * 1024;
  const stats = {frames: 0, passes: 0, created: 0, destroyed: 0, lastSubmit: 0};
  let gpu, pending, compiling, active, applied, imported;
  let generation = 0;
  let message = '';
  let refresh = () => {};
  let syncRuntime = () => {};
  const retired = new Set();
  const watchedDevices = new WeakSet();
  const lostDevices = new WeakSet();

  function status(text) {
    syncRuntime();
    message = text;
    refresh();
  }

  function describe(pack) {
    if (!pack) return 'OFF';
    return `${pack.name} · ${pack.entries} entries · ${pack.size} bytes · ${pack.stages.join(' → ')} · SHA-256 ${pack.hash}`;
  }

  function programs(pack) {
    const stages = [];
    for (const name of pack.files.keys()) {
      if (/\.(?:vsh|fsh)$/i.test(name) && !/^(?:world0\/)?(?:composite|final)\.(?:vsh|fsh)$/.test(name)) {
        throw new Error(`Unsupported program ${name}`);
      }
    }
    for (const stage of order) {
      const base = ['world0/', ''].map(dir => dir + stage)
        .find(name => pack.files.has(name + '.vsh') || pack.files.has(name + '.fsh'));
      if (!base) continue;
      if (!pack.files.has(base + '.vsh') || !pack.files.has(base + '.fsh')) throw new Error(`Incomplete ${stage} program`);
      stages.push(stage);
    }
    if (!stages.length) throw new Error('A final or composite vertex/fragment pair is required');
    return stages;
  }

  function sourceFor(pack, name, fragment) {
    let length = 0;
    function expand(path, stack) {
      if (stack.length >= 32 || stack.includes(path)) throw new Error(`Include depth or cycle at ${path}`);
      const value = pack.files.get(path);
      if (value === undefined) throw new Error(`Missing shader source ${path}`);
      length += value.length;
      if (length > maxExpanded) throw new Error(`Expanded shader exceeds ${maxExpanded} characters`);
      return value.replace(/^\s*#include\s+"([^"\n]+)"[ \t]*$/gm, (_, include) => {
        const key = include.startsWith('/') ? include.slice(1) : path.slice(0, path.lastIndexOf('/') + 1) + include;
        if (/[\\:]/.test(key) || key.split('/').some(part => !part || part === '.' || part === '..')) {
          throw new Error(`Invalid include ${include}`);
        }
        return expand(key, [...stack, path]);
      });
    }
    const source = expand(name, []);
    for (const match of source.matchAll(/(?:RENDERTARGETS|DRAWBUFFERS)\s*:\s*([^*\n]+)/g)) {
      if (match[1].trim() !== '0') throw new Error(`${name}: only color target 0 is supported`);
    }
    const code = source.replace(/\/\*[\s\S]*?\*\/|\/\/[^\n]*/g, ' ');
    // Only a fragment-stage read-only view of the current primary color is exposed.
    const resources = code.match(/\b(?:uniform|buffer|shared|image\w*)\b/g) || [];
    if (resources.length && (!fragment || resources.length !== 1 ||
        !/\blayout\s*\(\s*set\s*=\s*0\s*,\s*binding\s*=\s*0\s*\)\s*uniform\s+sampler2D\s+colortex0\s*;/.test(code))) {
      throw new Error(`${name}: only layout(set=0,binding=0) uniform sampler2D colortex0 is supported`);
    }
    return source;
  }

  async function importFile(file) {
    const ticket = ++generation;
    pending = null;
    status(`Reading ${file.name}…`);
    try {
      const pack = await root.GaiusShaderPreviewZip.extract(file);
      pack.stages = programs(pack);
      if (ticket !== generation) return false;
      imported = pack;
      status('Ready to preview');
      return true;
    } catch (error) {
      if (ticket === generation) status(`ZIP rejected · ${error.message}`);
      return false;
    }
  }

  function request(pack) {
    if (!pack) return false;
    pending = {pack, ticket: ++generation};
    status('Waiting for the world frame and shader validation…');
    return true;
  }

  function apply() {
    if (!active?.hasDrawn || pending || compiling?.ticket === generation) return false;
    applied = active.pack;
    status('Shader pack applied');
    return true;
  }

  function destroy(scene) {
    for (const target of scene.targets) {
      target.texture.destroy();
      stats.destroyed++;
    }
    scene.targets.length = 0;
  }

  function retire(scene) {
    if (!scene) return;
    if (scene.submit === undefined) {
      destroy(scene);
      return;
    }
    retired.add(scene);
    const finish = () => { if (retired.delete(scene)) destroy(scene); };
    const waitForSubmit = () => {
      if (!retired.has(scene)) return;
      if (lostDevices.has(scene.device)) finish();
      else if (scene.gpu.device !== scene.device || scene.gpu.submitCount !== scene.submit) {
        scene.device.queue.onSubmittedWorkDone().then(finish, finish);
      } else setTimeout(waitForSubmit, 16);
    };
    waitForSubmit();
  }

  function off() {
    generation++;
    pending = null;
    applied = null;
    retire(active);
    active = null;
    status('Shader packs OFF');
  }

  function cancel() {
    if (applied && active?.pack === applied) {
      generation++;
      pending = null;
      status('Preview canceled');
    } else if (applied) request(applied);
    else off();
  }

  function compile(text, name, fragment) {
    const compiler = root.__gaiusShaderToolchain;
    if (!compiler || !gpu.translator) throw new Error('Gaius shader toolchain is unavailable');
    const encoder = new TextEncoder();
    const id = compiler.shadercBegin();
    try {
      compiler.shadercOption(id, 1, 0, 4202496);
      compiler.shadercOption(id, 2, 1, 0);
      compiler.shadercOption(id, 4, 0, 0);
      compiler.shadercOption(id, 5, 0, 0);
      const result = compiler.shadercCompile(id, encoder.encode(text), fragment ? 1 : 0,
        encoder.encode(name), encoder.encode('main'));
      if (result !== 0) throw new Error(compiler.shadercErrorMessage(id) || `shaderc status ${result}`);
      const spirv = new Uint8Array(compiler.shadercOutputLength(id));
      compiler.shadercOutputCopy(id, spirv);
      const translated = gpu.translator.translate(spirv, [], {flipVertexY: true, layout: 'split', glDepthRemap: false});
      if (!translated?.wgsl || translated.stage !== (fragment ? 'fragment' : 'vertex')) throw new Error(`Translation failed: ${name}`);
      return translated;
    } finally {
      compiler.shadercEnd(id);
    }
  }

  const copyCode = `@vertex fn mainVertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let vertex = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(vertex[index], 0, 1);
  }
  @group(0) @binding(0) var color: texture_2d<f32>;
  @fragment fn mainFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return textureLoad(color, vec2i(position.xy), 0);
  }`;

  async function prepare(job, frame, format) {
    await new Promise(resolve => setTimeout(resolve, 0));
    if (job.ticket !== generation) return null;
    const device = gpu.device;
    if (!watchedDevices.has(device)) {
      watchedDevices.add(device);
      device.lost.then(() => { lostDevices.add(device); });
    }
    const scene = {pack: job.pack, gpu, device, format, width: frame.width, height: frame.height,
      targets: [], stages: [], input: null, groups: null};
    const pipeline = (vs, vertexEntry, fs, fragmentEntry, label) => device.createRenderPipelineAsync({
      label, layout: 'auto', vertex: {module: vs, entryPoint: vertexEntry},
      fragment: {module: fs, entryPoint: fragmentEntry, targets: [{format}]}
    });
    const module = (code, label) => device.createShaderModule({code, label});
    try {
      scene.sampler = device.createSampler({minFilter: 'nearest', magFilter: 'nearest'});
      for (const stage of job.pack.stages) {
        if (job.ticket !== generation) { destroy(scene); return null; }
        const base = job.pack.files.has('world0/' + stage + '.vsh') ? 'world0/' + stage : stage;
        const vs = compile(sourceFor(job.pack, base + '.vsh', false), base + '.vsh', false);
        const fs = compile(sourceFor(job.pack, base + '.fsh', true), base + '.fsh', true);
        const bindings = fs.bindings.filter(binding => binding.used !== false);
        if (vs.bindings.some(binding => binding.used !== false) || bindings.some(binding =>
            binding.group !== 1 || binding.uniform !== 0 ||
            !(binding.type === 'texture' && binding.binding === 0 || binding.type === 'sampler' && binding.binding === 1))) {
          throw new Error(`${base}: unsupported resource binding`);
        }
        const draw = await pipeline(module(vs.wgsl, base + '.vsh'), 'main', module(fs.wgsl, base + '.fsh'), 'main', base);
        scene.stages.push({draw, bindings});
      }
      const last = scene.stages.at(-1);
      const needsCopy = scene.stages.length === 1 && last.bindings.length !== 0;
      if (needsCopy) {
        const copy = module(copyCode, 'Gaius preview copy');
        scene.copy = await pipeline(copy, 'mainVertex', copy, 'mainFragment', 'Gaius preview copy');
      }
      const scratchCount = scene.stages.length - (needsCopy ? 0 : 1);
      if (job.ticket !== generation) return null;
      device.pushErrorScope('out-of-memory');
      device.pushErrorScope('validation');
      let setupError;
      try {
        for (let i = 0; i < scratchCount; i++) {
          const texture = device.createTexture({label: 'Gaius preview color', size: [frame.width, frame.height],
            format, usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.RENDER_ATTACHMENT});
          stats.created++;
          const target = {texture};
          scene.targets.push(target);
          target.view = texture.createView();
        }
        bind(scene, frame.color);
      } catch (error) {
        setupError = error;
      }
      const validation = device.popErrorScope();
      const memory = device.popErrorScope();
      const errors = await Promise.all([validation, memory]);
      if (setupError || errors.some(Boolean)) throw setupError || errors.find(Boolean);
      return scene;
    } catch (error) {
      destroy(scene);
      throw error;
    }
  }

  function bind(scene, color) {
    scene.inputView = color.createView();
    scene.groups = scene.stages.map((stage, index) => {
      if (!stage.bindings.length) return null;
      const input = index ? scene.targets[index - 1].view : scene.inputView;
      return scene.device.createBindGroup({layout: stage.draw.getBindGroupLayout(1), entries: stage.bindings.map(binding =>
        ({binding: binding.binding, resource: binding.type === 'texture' ? input : scene.sampler}))});
    });
    if (scene.copy) {
      scene.copyGroup = scene.device.createBindGroup({layout: scene.copy.getBindGroupLayout(0),
        entries: [{binding: 0, resource: scene.targets.at(-1).view}]});
    }
    scene.input = color;
  }

  function draw(encoder, pipeline, group, bindIndex, view, width, height) {
    const pass = encoder.beginRenderPass({colorAttachments: [{view, loadOp: 'load', storeOp: 'store'}]});
    pass.setPipeline(pipeline);
    if (group) pass.setBindGroup(bindIndex, group);
    pass.setScissorRect(0, 0, width, height);
    pass.draw(3);
    pass.end();
    stats.passes++;
  }

  function run(frame) {
    gpu = root.GaiusWebGpu;
    if (!gpu?.active || !frame?.color) return false;
    const format = gpu.debugTextureFormat(frame.color);
    if (!format) return false;
    if (active && (active.device !== gpu.device || active.width !== frame.width ||
        active.height !== frame.height || active.format !== format)) {
      if (!pending && !compiling) request(active.pack);
      retire(active);
      active = null;
    }
    if (pending && !compiling) {
      const job = compiling = pending;
      pending = null;
      prepare(job, frame, format).then(scene => {
        if (!scene) return;
        if (job.ticket !== generation || scene.device !== gpu.device) { destroy(scene); return; }
        retire(active);
        active = scene;
        status('Preview ready · Apply or cancel');
      }).catch(error => {
        if (job.ticket === generation) status(`Compile rejected · ${error.message}`);
      }).finally(() => { compiling = null; syncRuntime(); refresh(); });
    }
    if (!active) return false;
    if (frame.color !== active.input) bind(active, frame.color);
    const encoder = gpu.externalEncoder();
    if (!encoder) return false;
    const width = frame.rectWidth || frame.width;
    const height = frame.rectHeight || frame.height;
    for (let index = 0; index < active.stages.length; index++) {
      const view = active.targets[index]?.view ?? active.inputView;
      draw(encoder, active.stages[index].draw, active.groups[index], 1, view, width, height);
    }
    if (active.copy) draw(encoder, active.copy, active.copyGroup, 0, active.inputView, width, height);
    stats.frames++;
    stats.lastSubmit = active.submit = gpu.submitCount;
    if (!active.hasDrawn) {
      active.hasDrawn = true;
      refresh();
    }
    return true;
  }

  const snapshot = () => ({active: active?.pack.hash ?? 'OFF', applied: applied?.hash ?? 'OFF',
    imported: imported?.hash ?? null, message, ...stats, retired: retired.size});
  const preview = () => request(imported);
  const dispose = () => { off(); };
  const extension = Object.freeze({enabled: () => !!(active || pending), run, dispose, stats});

  function install(store, quality) {
    if (new URLSearchParams(location.search).get('shaderPreviewAudit') === '1') {
      root.__gaiusShaderPreviewLegacy = quality.shaderPack;
    }
    const baseRuntime = quality.runtime;
    const basePack = quality.shaderPack;
    const previewRuntime = quality.makeShaderPreviewRuntime();
    syncRuntime = () => {
      if (active || pending || compiling) {
        quality.shaderPack = extension;
        quality.runtime = previewRuntime;
      } else {
        quality.shaderPack = basePack;
        quality.runtime = baseRuntime;
      }
    };
    syncRuntime();
    const panel = document.createElement('dialog');
    panel.setAttribute('aria-label', 'Shader pack preview');
    panel.style.cssText = 'z-index:10000; max-width:min(540px,90vw); position:fixed; top:8px; right:8px; left:auto; margin:0; padding:14px; background:#21252b; color:#fff; border:1px solid #9ba6b4; font:14px system-ui; overflow-wrap:anywhere';
    const heading = document.createElement('strong');
    heading.textContent = 'Shader Packs';
    const capabilities = document.createElement('p');
    capabilities.textContent = '26.3 WebGPU · composite / final · color 0 only';
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.zip,application/zip';
    input.setAttribute('aria-label', 'Import shader ZIP');
    input.onchange = () => { const file = input.files[0]; input.value = ''; if (file) void importFile(file); };
    const summary = document.createElement('p');
    const result = document.createElement('p');
    result.setAttribute('role', 'status');
    const actions = document.createElement('div');
    actions.style.cssText = 'display:flex; gap:5px; flex-wrap:wrap';
    const button = (text, action) => {
      const control = document.createElement('button');
      control.type = 'button';
      control.textContent = text;
      control.onclick = action;
      actions.append(control);
      return control;
    };
    const tryButton = button('Preview', preview);
    const applyButton = button('Apply', apply);
    button('Cancel preview', cancel);
    button('OFF', off);
    button('Hide panel', () => panel.close());
    panel.append(heading, input, summary, result, capabilities, actions);
    for (const event of ['keydown', 'keyup', 'mousedown', 'mouseup', 'wheel']) {
      panel.addEventListener(event, event => event.stopPropagation());
    }
    document.body.append(panel);
    refresh = () => {
      summary.textContent = `Imported ${describe(imported)}`;
      result.textContent = `${message} · Display ${active?.pack.name ?? 'OFF'} · Applied ${applied?.name ?? 'OFF'}`;
      tryButton.disabled = !imported;
      applyButton.disabled = !active?.hasDrawn || !!pending || compiling?.ticket === generation;
    };
    const open = () => { refresh(); if (!panel.open) panel.show(); };
    const screenOpen = store.setScreenOpen;
    store.setScreenOpen = value => { screenOpen(value); if (value) open(); else panel.close(); };
    store.openPicker = open;
    store.select = id => { if (id === 'OFF') off(); };
    if (store.screenOpen) open();
    root.GaiusShaderPreview = Object.freeze({importFile, preview, apply, off, cancel, snapshot, open});
    refresh();
  }

  let attempts = 0;
  function connect() {
    const store = root.__gaiusShaderPacks;
    const quality = root.GaiusQuality;
    if (quality?.shaderPack && quality?.runtime && quality?.makeShaderPreviewRuntime && store?.setScreenOpen && document.body) install(store, quality);
    else if (++attempts < 1200) setTimeout(connect, 100);
  }
  connect();
})();
