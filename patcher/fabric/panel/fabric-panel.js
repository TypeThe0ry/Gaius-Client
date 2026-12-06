/* Gaius Fabric mods panel. Original Gaius code (MIT). Staged into the page only by builds made with GAIUS_FABRIC_MODS.
 * Shows, per mod, the three states: installed (entrypoints ran in this session), injection hit (sites woven at build time,
 * from the build receipt) and behaviour verified (the handler really ran, from the runtime status). */
(function (root) {
  'use strict';
  const receipt = root.__gaiusFabricReceipt || {status: [], findings: []};
  let dialog, timer;
  function esc(s) { return String(s).replace(/[&<>"]/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c])); }
  function render() {
    const rt = root.__gaiusFabric || {events: [], sites: [], disabled: [], safeMode: false};
    const rows = [];
    for (const m of receipt.status || []) {
      const entered = rt.events.some(e => e.startsWith('entered ' + m.id + ' '));
      const failed = rt.disabled.includes(m.id);
      const installed = failed ? 'failed (disabled)' : entered ? 'installed' : (rt.safeMode ? 'safe mode (skipped)' : 'not started yet');
      let verified = 0;
      const sites = [];
      for (const i of m.injections || []) {
        const s = rt.sites.find(x => x.label.includes(m.id + ':' + String(i.mixin).split('/').pop() + '.' + String(i.handler).split('(')[0]));
        const hits = s ? s.hits : 0;
        if (hits > 0) verified++;
        sites.push('<li>' + esc(i.kind) + ' ' + esc(i.target.split('/').pop()) + '#' + esc(i.resolvedMethod || i.selector) +
          ' — build hits ' + i.hits + (i.hits > 0 ? '' : ' (<b>no matching target</b>)') + ', runtime calls ' + hits + '</li>');
      }
      rows.push('<tr><td><b>' + esc(m.id) + '</b> ' + esc(m.version) + '</td><td>' + installed + '</td><td>' + esc(m.injectionHit) +
        '</td><td>' + verified + '/' + (m.injections || []).length + '</td></tr><tr><td colspan="4"><ul>' + sites.join('') + '</ul></td></tr>');
    }
    const warn = (receipt.findings || []).filter(f => f.severity !== 'INFO').map(f => '<li>' + esc(f.severity) + ' ' + esc(f.code) + ': ' + esc(f.message) + '</li>');
    dialog.querySelector('.body').innerHTML = '<table><tr><th>Mod</th><th>Installed</th><th>Injection hit</th><th>Behaviour verified</th></tr>' +
      rows.join('') + '</table>' + (warn.length ? '<h4>Build findings</h4><ul>' + warn.join('') + '</ul>' : '') +
      '<p>Mod set hash: <code>' + esc(receipt.modsetHash || '') + '</code>' + (rt.safeMode ? ' — <b>safe mode: mods not started</b>' : '') + '</p>';
  }
  function open() {
    if (!dialog) {
      dialog = root.document.createElement('div');
      dialog.id = 'gaius-fabric-panel';
      dialog.style.cssText = 'position:fixed;right:16px;top:44px;z-index:5000;max-width:min(640px,calc(100vw - 32px));max-height:70vh;overflow:auto;' +
        'background:#1b1b1b;color:#eee;border:1px solid #555;padding:10px 14px;font:13px/1.4 sans-serif;display:none';
      dialog.innerHTML = '<div style="display:flex;justify-content:space-between"><b>Fabric mods</b><button type="button" class="x">Close</button></div><div class="body"></div>';
      dialog.querySelector('.x').onclick = () => { dialog.style.display = 'none'; clearInterval(timer); };
      root.document.body.append(dialog);
    }
    dialog.style.display = 'block';
    render();
    clearInterval(timer);
    timer = setInterval(render, 1000);
  }
  function mount() {
    const b = root.document.createElement('button');
    b.type = 'button'; b.id = 'gaius-fabric-open'; b.textContent = 'Mods';
    b.style.cssText = 'position:fixed;right:16px;top:8px;z-index:5000';
    b.onclick = open;
    root.document.body.append(b);
  }
  root.GaiusFabricPanel = Object.freeze({open, render: () => dialog && render()});
  if (root.document.body) mount(); else root.addEventListener('DOMContentLoaded', mount);
})(globalThis);
