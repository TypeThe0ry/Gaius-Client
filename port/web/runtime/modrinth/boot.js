/* Gaius Modrinth boot. Original Gaius code (MIT).
 * Inert unless this file was staged into the page (GAIUS_MODRINTH=1 or default shader support) AND the page asks for it:
 *   ?modrinth=1         this page view only
 *   ?modrinth=remember  also remember in localStorage ("gaius.modrinth" = "1")
 *   ?modrinth=off       forget the remembered choice
 * When inactive it creates no DOM, opens no IndexedDB database and makes no network request. */
(function (root) {
  'use strict';
  const KEY = 'gaius.modrinth';
  let mode = '', remembered = false;
  try { mode = new URLSearchParams(root.location.search).get('modrinth') || ''; } catch { /* no location */ }
  try {
    if (mode === 'remember') root.localStorage.setItem(KEY, '1');
    else if (mode === 'off') root.localStorage.removeItem(KEY);
    remembered = root.localStorage.getItem(KEY) === '1';
  } catch { /* storage may be blocked */ }
  if (!(mode === '1' || mode === 'remember' || (remembered && mode !== 'off'))) return;
  const core = root.GaiusModrinthCore, UI = root.GaiusModrinthUI;
  if (!core || !UI) return;

  let library, client, ui;
  async function hardware() {
    const dpr = Math.min(root.devicePixelRatio || 1, 3);
    const out = {webgpu: false, width: Math.max(1, Math.round(root.innerWidth * dpr)), height: Math.max(1, Math.round(root.innerHeight * dpr))};
    try {
      const adapter = root.navigator.gpu && await root.navigator.gpu.requestAdapter();
      if (adapter) { out.webgpu = true; out.maxTextureDimension2D = adapter.limits.maxTextureDimension2D; out.maxBufferSize = adapter.limits.maxBufferSize; }
    } catch { /* leave webgpu=false */ }
    return out;
  }
  function download(file) {
    const url = URL.createObjectURL(file), a = root.document.createElement('a');
    a.href = url; a.download = file.name; a.rel = 'noopener';
    root.document.body.append(a); a.click(); a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 30000);
  }
  async function handoff(kind, file) {
    const doc = root.document;
    if (kind === 'shader') {
      const preview = root.GaiusShaderPreview;
      if (!preview || typeof preview.importFile !== 'function') return 'The shader preview is not present in this build; the pack stays in the library.';
      ui.dialog.close();
      const ok = await preview.importFile(file);
      if (typeof preview.open === 'function') preview.open();
      return ok ? 'Sent to the shader packs panel. Press Apply there.' : 'The shader packs panel rejected this pack; see its status line.';
    }
    if (kind === 'gmod') {
      const picker = [...doc.querySelectorAll('input[type=file]')].find(i => i.accept === '.gmod');
      const opener = [...doc.querySelectorAll('button')].find(b => b.textContent === 'HUD mods');
      if (!picker || picker.disabled) return 'The .gmod loader is not ready or not present in this build; the pack stays in the library.';
      ui.dialog.close();
      if (opener) opener.click();
      const dt = new DataTransfer(); dt.items.add(file);
      picker.files = dt.files;
      picker.dispatchEvent(new Event('change', {bubbles: true}));
      return 'Sent to the HUD mods panel for permission preview.';
    }
    download(file);
    return 'Saved as a download. Give it to your local GaiusPatcher; it is never executed in the browser.';
  }
  function ensure() {
    if (ui) return ui;
    library = core.createLibrary();
    client = core.createClient();
    // The one shared local pack library, also reachable by the shader and .gmod importers.
    root.GaiusPackLibrary = library;
    ui = UI.mount({core, client, library, hardware, handoff});
    return ui;
  }
  const button = root.document.createElement('button');
  button.type = 'button'; button.textContent = 'Modrinth'; button.id = 'gaius-modrinth-open';
  button.style.cssText = 'position:fixed;right:96px;top:8px;z-index:5000';
  button.onclick = () => ensure().open();
  root.document.body ? root.document.body.append(button) : root.addEventListener('DOMContentLoaded', () => root.document.body.append(button));
  root.GaiusModrinth = Object.freeze({open: tab => ensure().open(tab), library: () => { ensure(); return library; }});
})(globalThis);
