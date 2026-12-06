(function () {
  'use strict';
  const {host, MAX_ZIP} = globalThis.__gaiusGmodHost;
  delete globalThis.__gaiusGmodHost;
  const canvas = document.getElementById('mc-canvas');
  if (!canvas) return;
  function element(tag, text, css) {
    const node = document.createElement(tag);
    if (text) node.textContent = text;
    if (css) node.style.cssText = css;
    return node;
  }
  const open = element('button', 'HUD mods', 'position:fixed;right:8px;top:8px;z-index:5000');
  const dialog = element('dialog', '', 'max-width:min(42rem,90vw);max-height:80vh;overflow:auto');
  const hud = element('div', '', 'position:fixed;top:42px;left:12px;z-index:4000;pointer-events:none;color:white;font:14px monospace');
  const picker = element('input');
  picker.type = 'file'; picker.accept = '.gmod';
  const status = element('p'), pending = element('section'), installed = element('section');
  status.setAttribute('role', 'status');
  const close = element('button', 'Close');
  close.onclick = () => dialog.close();
  dialog.append(element('h2', 'Client HUD mods'), picker, close, status, pending, installed);
  document.body.append(open, dialog);
  let playing = false, last = null, bindings = new Map(), armed = false, listening = false;
  const lines = new Map();
  let busy = true, selection = 0;
  const store = {getItem: k => localStorage.getItem(k), setItem: (k, v) => localStorage.setItem(k, v)};
  const controller = host(store, refresh);
  function attempt(fn) {
    try { fn(); status.textContent = ''; }
    catch (error) { status.textContent = error.message; inventory(); }
  }
  function draw(groups) {
    const visible = new Set(groups.map(group => group.id));
    for (const [id, line] of lines) if (!visible.has(id)) {
      line.node.remove();
      lines.delete(id);
    }
    for (const {id, values} of groups) {
      const shape = values.map(value => value.pixels ?? 't').join('|');
      let row = lines.get(id);
      if (!row || shape !== row.shape) {
        const line = element('div', '', 'display:flex;gap:8px;align-items:center;padding:4px;background:#161616cc');
        line.dataset.gmodId = id;
        for (const value of values) {
          if (typeof value.text === 'string') { line.append(element('span', value.text)); continue; }
          const icon = element('canvas', '', 'width:16px;height:16px;image-rendering:pixelated');
          icon.width = icon.height = 8;
          const ctx = icon.getContext('2d');
          if (ctx) {
            ctx.fillStyle = '#ffe070';
            for (let n = 0; n < 64; ++n) if (value.pixels[n] === '#') ctx.fillRect(n % 8, Math.floor(n / 8), 1, 1);
          }
          line.append(icon);
        }
        if (row) row.node.replaceWith(line); else hud.append(line);
        row = {shape, node:line};
        lines.set(id, row);
      } else for (let i = 0; i < values.length; ++i) {
        const text = values[i].text, span = row.node.children[i];
        if (typeof text === 'string' && span.textContent !== text) span.textContent = text;
      }
    }
    if (!groups.length) hud.remove();
    else if (!hud.isConnected) document.body.append(hud);
  }
  function redraw() { draw(last ? controller.render(...last) : []); }
  function frame(x, y, z, tick, inGame) {
    last = [x, y, z, tick].every(Number.isFinite) ? [x, y, z, tick] : null;
    playing = inGame === true;
    redraw();
  }
  function onKey(event) {
    if (!playing || dialog.open || event.isComposing || !event.altKey || !event.shiftKey || event.ctrlKey || event.metaKey ||
        (document.activeElement !== canvas && document.pointerLockElement !== canvas && document.activeElement !== document.body)) return;
    const id = bindings.get(`Alt+Shift+${event.code}`);
    if (!id) return;
    event.preventDefault(); event.stopImmediatePropagation();
    if (!event.repeat) attempt(() => controller.toggle(id));
  }
  function refresh() {
    const inventory = controller.inventory();
    const active = inventory.some(mod => mod.active);
    if (active !== armed) {
      armed = active;
      if (active) globalThis.__gaiusGmodFrame = frame;
      else { delete globalThis.__gaiusGmodFrame; playing = false; last = null; }
    }
    bindings = new Map(controller.bindings());
    const listen = bindings.size > 0;
    if (listen !== listening) {
      listening = listen;
      if (listen) addEventListener('keydown', onKey, true);
      else removeEventListener('keydown', onKey, true);
    }
    redraw();
    renderInventory(inventory);
  }
  function checkbox(text, checked, disabled, change) {
    const label = element('label', '', 'display:block'), input = element('input');
    input.type = 'checkbox'; input.checked = checked; input.disabled = disabled;
    if (change) input.onchange = () => change(input.checked);
    label.append(input, ' ' + text);
    return label;
  }
  const capLabel = cap => cap.id + (cap.required ? ' (required)' : ' (optional)') + (cap.recognized ? '' : ' — unsupported');
  function renderInventory(mods) {
    installed.replaceChildren(element('h3', 'Installed'));
    for (const mod of mods) {
      const item = element('fieldset');
      item.append(element('legend', `${mod.id} ${mod.version} — ${!mod.enabled ? 'off' : !mod.active ? 'blocked by permissions or dependency' : mod.visible ? 'active' : 'hidden'}`));
      item.append(checkbox('Enabled', mod.enabled, false, checked => attempt(() => controller.enable(mod.id, checked))));
      for (const cap of mod.capabilities) item.append(checkbox(capLabel(cap), cap.granted, !cap.recognized,
        checked => attempt(() => controller.grant(mod.id, cap.id, checked))));
      const toggle = element('button', mod.visible ? 'Hide HUD' : 'Show HUD');
      toggle.disabled = !mod.active;
      toggle.onclick = () => attempt(() => controller.toggle(mod.id));
      const remove = element('button', 'Uninstall');
      remove.onclick = () => attempt(() => controller.uninstall(mod.id));
      item.append(toggle, remove);
      installed.append(item);
    }
  }
  function inventory() { renderInventory(controller.inventory()); }
  open.onclick = () => { if (!dialog.open) dialog.showModal(); };
  picker.disabled = true;
  picker.onchange = async () => {
    const file = picker.files[0], job = ++selection;
    picker.value = '';
    pending.replaceChildren(); status.textContent = '';
    if (!file || busy) return;
    try {
      if (!file.name.toLowerCase().endsWith('.gmod') || file.size > MAX_ZIP) throw new Error('Expected a .gmod file within the ZIP size limit');
      const preview = await controller.preview(new Uint8Array(await file.arrayBuffer()));
      if (job !== selection) return;
      pending.append(element('h3', `Preview: ${preview.id} ${preview.version}`));
      if (preview.depends.length) pending.append(element('p', 'Depends on: ' + preview.depends.join(', ')));
      const grants = new Set();
      for (const cap of preview.capabilities) pending.append(checkbox(capLabel(cap), false, !cap.recognized,
        checked => { if (checked) grants.add(cap.id); else grants.delete(cap.id); }));
      const install = element('button', 'Install with selected permissions');
      install.onclick = () => attempt(() => { preview.install([...grants]); pending.replaceChildren(); });
      const cancel = element('button', 'Cancel');
      cancel.onclick = () => { pending.replaceChildren(); };
      pending.append(install, cancel);
    } catch (error) { if (job === selection) status.textContent = error.message; }
  };
  dialog.addEventListener('close', () => { ++selection; pending.replaceChildren(); canvas.focus(); });
  controller.restore().catch(error => { status.textContent = error.message; })
    .finally(() => { busy = false; picker.disabled = false; inventory(); });
})();
