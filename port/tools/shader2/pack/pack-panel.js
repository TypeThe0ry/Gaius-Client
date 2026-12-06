// Original Gaius code (MIT). Opt-in shader packs (GAIUS_SHADER2=1 builds): the Shader Packs panel.
// Imports a pack ZIP (GaiusShaderPreviewZip.extract), applies it to the world through GaiusShader2Pack and offers OFF.
// Also exposes GaiusShaderPreview.importFile(file) so the Modrinth browser can hand a downloaded pack over.
(function (root) {
  "use strict";
  let imported = null, message = "", applied = null, busy = false, refresh = () => {};
  const say = text => { message = text; refresh(); };
  const describe = pack => pack ? `${pack.name} · ${pack.files.size} files · SHA-256 ${pack.hash.slice(0, 12)}…` : "none";

  async function importFile(file) {
    say(`Reading ${file.name}…`);
    try {
      imported = await root.GaiusShaderPreviewZip.extract(file);
      say("Ready to apply");
      return true;
    } catch (error) {
      imported = null;
      say(`ZIP rejected · ${error.message}`);
      return false;
    }
  }

  async function apply() {
    if (!imported || busy) return false;
    busy = true; say("Translating and compiling shaders…");
    const started = performance.now();
    try {
      const result = await root.GaiusShader2Pack.apply(imported.files, {textures: imported.textures, gl: !(root.GaiusWebGpu && root.GaiusWebGpu.device)});
      applied = imported;
      say(`Applied in ${((performance.now() - started) / 1000).toFixed(1)} s · ${result.programs.length} pipelines${result.errors.length ? " · " + result.errors.length + " warnings" : ""} · reloading resources…`);
      return true;
    } catch (error) {
      say(`Failed · ${error.message}`);
      return false;
    } finally { busy = false; refresh(); }
  }

  function off() {
    root.GaiusShader2Pack.off();
    applied = null;
    say("Shader packs OFF · reloading resources…");
  }

  function install(store) {
    const panel = document.createElement("dialog");
    panel.setAttribute("aria-label", "Shader packs");
    panel.style.cssText = "z-index:10000; max-width:min(540px,90vw); position:fixed; top:8px; right:8px; left:auto; margin:0; padding:14px; background:#21252b; color:#fff; border:1px solid #555; font:14px sans-serif";
    const heading = document.createElement("strong"); heading.textContent = "Shader Packs";
    const input = document.createElement("input"); input.type = "file"; input.accept = ".zip,application/zip"; input.setAttribute("aria-label", "Import shader ZIP");
    input.onchange = () => { const file = input.files[0]; input.value = ""; if (file) void importFile(file); };
    const summary = document.createElement("p"), status = document.createElement("p"); status.setAttribute("role", "status");
    const note = document.createElement("p"); note.textContent = "26.3 WebGPU · terrain, cutout and translucent programs · experimental";
    const actions = document.createElement("div"); actions.style.cssText = "display:flex; gap:5px; flex-wrap:wrap";
    const button = (text, action) => { const b = document.createElement("button"); b.type = "button"; b.textContent = text; b.onclick = action; actions.append(b); return b; };
    const applyButton = button("Apply", () => void apply());
    button("OFF", off);
    button("Hide panel", () => panel.close());
    panel.append(heading, input, summary, status, note, actions);
    for (const name of ["keydown", "keyup", "mousedown", "mouseup", "wheel"]) panel.addEventListener(name, event => event.stopPropagation());
    document.body.append(panel);
    refresh = () => {
      summary.textContent = `Imported ${describe(imported)} · Applied ${applied ? applied.name : "OFF"}`;
      status.textContent = message;
      applyButton.disabled = !imported || busy;
    };
    const open = () => { refresh(); if (!panel.open) panel.show(); };
    const screenOpen = store.setScreenOpen;
    store.setScreenOpen = value => { if (screenOpen) screenOpen(value); if (value) open(); else panel.close(); };
    store.openPicker = open;
    store.select = id => { if (id === "OFF") off(); };
    if (store.screenOpen) open();
    root.GaiusShaderPreview = Object.freeze({importFile, apply, off, open, snapshot: () => ({applied: applied ? applied.hash : "OFF", imported: imported ? imported.hash : null, message})});
    refresh();
  }

  let attempts = 0;
  function connect() {
    const store = root.__gaiusShaderPacks;
    if (store && root.GaiusShader2Pack && root.GaiusShaderPreviewZip && document.body) install(store);
    else if (!store && attempts > 60 && root.GaiusShader2Pack && root.GaiusShaderPreviewZip && document.body) {
      // No WebGPU shader-pack store (WebGL2 backend): standalone panel with its own opener button.
      const standalone = {};
      install(standalone);
      const open = document.createElement("button"); open.type = "button"; open.textContent = "Shader packs"; open.style.cssText = "position:fixed;right:8px;bottom:8px;z-index:5000";
      open.onclick = () => standalone.openPicker && standalone.openPicker();
      document.body.append(open);
    } else if (++attempts < 1200) setTimeout(connect, 100);
  }
  connect();
})(typeof globalThis !== "undefined" ? globalThis : this);
