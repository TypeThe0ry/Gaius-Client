/* Gaius Modrinth browser UI. Original Gaius code (MIT). All remote text goes through textContent; no remote HTML is ever inserted. */
(function (root) {
  'use strict';
  function mount({core, client, library, hardware, handoff, container = document.body}) {
    const doc = container.ownerDocument;
    const el = (tag, text, attrs) => {
      const n = doc.createElement(tag);
      if (text !== undefined && text !== null) n.textContent = String(text);
      if (attrs) for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
      return n;
    };
    const mb = n => (n / 1048576 >= 1 ? (n / 1048576).toFixed(1) + ' MB' : Math.max(1, Math.round(n / 1024)) + ' KB');
    const fmt = n => Number(n || 0).toLocaleString('en-US');
    const dialog = el('dialog', '', {id: 'gaius-modrinth', 'aria-label': 'Modrinth browser'});
    dialog.style.cssText = 'width:min(60rem,94vw);max-height:88vh;overflow:auto;font:14px system-ui,sans-serif;padding:12px 16px';
    const state = {tab: 'shader', profile: '26.3', query: '', sort: 'relevance', offset: 0, detail: null, check: null, busy: 0};
    const header = el('div'); header.style.cssText = 'display:flex;gap:8px;align-items:center;flex-wrap:wrap';
    const title = el('h2', 'Modrinth'); title.style.margin = '0 8px 0 0';
    const tabs = {};
    for (const [id, label] of [['shader', 'Shaders'], ['mod', 'Mods'], ['library', 'Library']]) {
      const b = el('button', label, {'data-tab': id, type: 'button'});
      b.onclick = () => { state.tab = id; state.detail = null; state.check = null; state.offset = 0; render(); };
      tabs[id] = b;
    }
    const closeBtn = el('button', 'Close', {type: 'button', 'data-action': 'close'});
    closeBtn.onclick = () => dialog.close();
    closeBtn.style.marginLeft = 'auto';
    header.append(title, tabs.shader, tabs.mod, tabs.library, closeBtn);
    const controls = el('form'); controls.style.cssText = 'display:flex;gap:8px;margin:8px 0;flex-wrap:wrap';
    const q = el('input', '', {type: 'search', placeholder: 'Search Modrinth', 'aria-label': 'Search Modrinth', maxlength: '100'});
    const ver = el('select', '', {'aria-label': 'Game version'});
    for (const v of core.PROFILES) ver.append(el('option', v, {value: v}));
    const sort = el('select', '', {'aria-label': 'Sort'});
    for (const [v, l] of [['relevance', 'Relevance'], ['downloads', 'Downloads'], ['updated', 'Recently updated'], ['newest', 'Newest']]) sort.append(el('option', l, {value: v}));
    const go = el('button', 'Search', {type: 'submit'});
    controls.append(q, ver, sort, go);
    controls.onsubmit = e => { e.preventDefault(); state.query = q.value; state.profile = ver.value; state.sort = sort.value; state.offset = 0; state.detail = null; state.check = null; render(); };
    ver.onchange = () => { state.profile = ver.value; state.detail = null; state.check = null; state.offset = 0; render(); };
    const status = el('p', '', {role: 'status', 'aria-live': 'polite'});
    const body = el('div');
    const note = el('p', 'Packs come only from api.modrinth.com / cdn.modrinth.com and are checked against Modrinth\'s SHA-512/SHA-1 before they are stored. Nothing is run automatically.');
    note.style.cssText = 'opacity:.7;font-size:12px';
    dialog.append(header, controls, status, body, note);
    container.append(dialog);

    const say = (text, bad) => { status.textContent = text || ''; status.style.color = bad ? '#c62828' : ''; status.dataset.state = bad ? 'error' : text ? 'info' : ''; };
    const errText = e => (e && e.code ? `[${e.code}] ` : '') + (e && e.message || e);
    async function guard(fn) {
      state.busy++;
      try { return await fn(); } catch (e) { say(errText(e), true); return undefined; } finally { state.busy--; }
    }
    function row(...nodes) { const d = el('div'); d.style.cssText = 'display:flex;gap:8px;align-items:center;flex-wrap:wrap;padding:6px 0;border-bottom:1px solid #8883'; d.append(...nodes); return d; }
    function btn(label, action, onclick, attrs) { const b = el('button', label, {type: 'button', 'data-action': action, ...(attrs || {})}); b.onclick = onclick; return b; }

    async function renderBrowse() {
      if (navigator.onLine === false) { say('Offline: Modrinth search is unavailable. Your library still works.', true); body.replaceChildren(btn('Open library', 'open-library', () => { state.tab = 'library'; render(); })); return; }
      say('Searching…');
      const r = await guard(() => client.search({query: state.query, kind: state.tab, gameVersion: state.profile, offset: state.offset, limit: 12, index: state.sort}));
      if (!r) return;
      say(`${fmt(r.total_hits)} result(s) for ${state.profile}`);
      const list = el('div', '', {'data-role': 'results'});
      for (const h of r.hits) {
        const open = btn(h.title, 'open-project', () => { state.detail = h.project_id; render(); }, {'data-project': h.project_id});
        open.style.fontWeight = '600';
        const meta = el('span', `${h.author} · ${fmt(h.downloads)} downloads · ${h.license || 'license n/a'}`);
        meta.style.opacity = '.75';
        const desc = el('div', h.description); desc.style.cssText = 'flex-basis:100%;opacity:.85';
        list.append(row(open, meta, desc));
      }
      const pager = el('div'); pager.style.margin = '8px 0';
      const prev = btn('Previous', 'prev', () => { state.offset = Math.max(0, state.offset - 12); render(); }); prev.disabled = state.offset === 0;
      const next = btn('Next', 'next', () => { state.offset += 12; render(); }); next.disabled = state.offset + 12 >= r.total_hits;
      pager.append(prev, ' ', next);
      body.replaceChildren(list, pager);
    }

    async function renderDetail() {
      if (!state.check) say('Loading project…');
      const kind = state.tab;
      const out = await guard(async () => {
        const [p, versions] = await Promise.all([client.project(state.detail), client.versions(state.detail, {kind, gameVersion: state.profile})]);
        return {p, versions};
      });
      if (!out) { body.replaceChildren(btn('Back', 'back', () => { state.detail = null; render(); })); return; }
      const {p, versions} = out;
      if (!state.check) say('');
      const wrap = el('div');
      const back = btn('Back to results', 'back', () => { state.detail = null; state.check = null; render(); });
      const h = el('h3', p.title); h.style.margin = '8px 0 2px';
      const lic = p.license || {};
      const meta = el('p', `${fmt(p.downloads)} downloads · License: ${lic.name || lic.id || 'not stated'}${lic.id ? ' (' + lic.id + ')' : ''} · ${p.project_type}`, {'data-role': 'project-meta'});
      const desc = el('p', p.description);
      wrap.append(back, h, meta, desc);
      if (!versions.length) wrap.append(el('p', `No ${state.profile} release with a supported file type.`));
      for (const v of versions) {
        const items = core.versionFiles(p.project_type, v);
        const head = row(el('strong', v.version_number || v.name), el('span', `${v.version_type} · ${fmt(v.downloads)} downloads · ${String(v.date_published || '').slice(0, 10)} · ${(v.loaders || []).join(', ')}`));
        head.dataset.version = v.id;
        wrap.append(head);
        for (const {file, kind: fk} of items) {
          const line = el('div'); line.style.cssText = 'margin:2px 0 6px 12px;font-size:13px';
          line.append(el('div', `${file.filename} · ${mb(file.size)}${file.primary ? ' · primary' : ''}`));
          const hh = el('div', `SHA-512 ${String(file.hashes && file.hashes.sha512 || 'n/a').slice(0, 32)}…  SHA-1 ${String(file.hashes && file.hashes.sha1 || 'n/a')}`);
          hh.style.cssText = 'font-family:monospace;font-size:11px;opacity:.75;word-break:break-all';
          line.append(hh);
          const deps = (v.dependencies || []).filter(d => d.dependency_type === 'required' || d.dependency_type === 'incompatible');
          if (deps.length) { const dn = el('div', 'Dependencies: …', {'data-role': 'deps'}); line.append(dn); resolveDeps(deps, dn); }
          if (fk) line.append(btn(`Check ${fk === 'shader' ? 'compatibility' : 'file'}`, 'check', () => check(p, v, file, fk), {'data-file': file.filename}));
          else line.append(el('span', 'Not installable in Gaius (unsupported file type or loader)'));
          wrap.append(line);
          if (state.check && state.check.file === file.filename && state.check.version === v.id) wrap.append(checkPanel(state.check));
        }
      }
      body.replaceChildren(wrap);
    }
    async function resolveDeps(deps, node) {
      try {
        const ids = [...new Set(deps.map(d => d.project_id).filter(Boolean))];
        const projects = ids.length ? await client.projects(ids) : [];
        const names = new Map(projects.map(x => [x.id, x.title]));
        node.textContent = 'Dependencies: ' + deps.map(d => `${names.get(d.project_id) || d.project_id || d.file_name || 'unknown'} (${d.dependency_type})`).join(', ');
      } catch { node.textContent = 'Dependencies: could not be resolved'; }
    }

    async function check(project, version, file, kind) {
      await guard(async () => {
        say(`Downloading ${file.filename}…`);
        const {bytes, hashes} = await client.download(file, {kind, onProgress: (n, t) => say(`Downloading ${file.filename}: ${mb(n)}${t ? ' / ' + mb(t) : ''}`)});
        const hw = await hardware();
        const analysis = await core.analyze(kind, bytes, state.profile, hw);
        state.check = {file: file.filename, version: version.id, kind, bytes, hashes, analysis, project, versionObj: version, fileObj: file, hw};
        say('Hash verified. Review compatibility, then install to the library.');
        render(true);
      });
    }

    function checkPanel(c) {
      const a = c.analysis, box = el('div', '', {'data-role': 'compat', 'data-status': a.status});
      box.style.cssText = 'border:1px solid #8886;border-radius:6px;padding:8px;margin:4px 0 10px 12px';
      box.append(el('div', `Verified ${Object.keys(c.hashes).map(k => k.toUpperCase()).join(' + ')} against Modrinth · ${mb(c.bytes.length)}`));
      const badge = el('strong', ({ready: 'Ready', limited: 'Limited by the current Gaius engine', incompatible: 'Not compatible', 'needs-patcher': 'Needs the local Patcher', invalid: 'Invalid'})[a.status] || a.status);
      box.append(badge);
      if (a.kind === 'shader') {
        box.append(el('div', `Hardware: ${c.hw.webgpu ? 'WebGPU available' : 'WebGPU not available'}${a.hardware.ok ? ' — OK' : ' — ' + a.hardware.notes.join('; ')}`));
        box.append(el('div', `Passes: ${a.supportedPasses} of ${a.totalPasses} supported by the preview engine`));
        const ul = el('ul'); ul.style.margin = '2px 0';
        for (const p of a.passes) ul.append(el('li', `${p.name} (${p.kind}) — ${p.supported ? 'supported' : 'not supported yet'}`));
        box.append(ul);
        const e = a.estimate;
        box.append(el('div', `Estimated GPU memory: ${mb(e.totalBytes)} (${e.targets} target(s) at ${e.width}×${e.height}${e.shadowResolution ? ', shadow ' + e.shadowResolution + '²' : ''}). ${e.assumptions}.`));
      } else if (a.kind === 'gmod') {
        box.append(el('div', `${a.id} ${a.version}${a.depends.length ? ' · needs ' + a.depends.join(', ') : ''}`));
        box.append(el('div', 'Capabilities: ' + (a.capabilities.map(x => `${x.id}${x.required ? ' (required)' : ''}${x.recognized ? '' : ' — unsupported'}`).join(', ') || 'none')));
        box.append(el('div', a.note));
      } else {
        box.append(el('div', `${a.id} ${a.version} · environment ${a.environment} · ${a.classes} class(es), ${a.mixins} Mixin config(s) · entrypoints: ${a.entrypoints.join(', ') || 'none'}`));
        if (a.depends.length) box.append(el('div', 'Depends: ' + a.depends.join('; ')));
        box.append(el('div', a.note));
      }
      for (const p of a.problems) { const d = el('div', '• ' + p); d.style.color = '#b26a00'; box.append(d); }
      const install = btn('Install to library', 'install', () => doInstall(c));
      const discard = btn('Discard', 'discard', () => { state.check = null; render(true); });
      box.append(el('div'), install, ' ', discard);
      return box;
    }
    async function doInstall(c) {
      await guard(async () => {
        const lic = c.project.license || {};
        const rec = await library.add({kind: c.kind, bytes: c.bytes, filename: c.fileObj.filename, title: c.project.title, version: c.versionObj.version_number, analysis: c.analysis,
          source: {type: 'modrinth', projectId: c.project.id, slug: c.project.slug, versionId: c.versionObj.id, url: c.fileObj.url, license: lic.id || lic.name || null,
            gameVersions: c.versionObj.game_versions, hashes: c.fileObj.hashes, downloads: c.versionObj.downloads}});
        if (navigator.storage && navigator.storage.persist) navigator.storage.persist().catch(() => {});
        state.check = null;
        say(rec.duplicate ? 'Already in the library.' : 'Installed to the local library. It works offline from now on.');
        state.tab = 'library'; render(true);
      });
    }

    async function renderLibrary() {
      const items = await guard(() => library.list());
      if (!items) return;
      const wrap = el('div', '', {'data-role': 'library'});
      const pick = el('input', '', {type: 'file', accept: '.zip,.gmod,.jar', 'aria-label': 'Import a local pack'});
      pick.onchange = async () => { const f = pick.files[0]; pick.value = ''; if (f) await guard(async () => { await library.importFile(f, state.profile); say('Imported ' + f.name); }); };
      wrap.append(row(el('span', 'Import a local .zip / .gmod / .jar into the same library:'), pick));
      if (!items.length) wrap.append(el('p', 'The library is empty.'));
      for (const m of items) {
        const label = ({shader: 'Shader pack', gmod: '.gmod', 'fabric-jar': 'Fabric JAR'})[m.kind];
        const src = m.source.type === 'modrinth' ? `Modrinth · ${m.source.license || 'license n/a'} · SHA-512 ${String(m.source.hashes && m.source.hashes.sha512 || '').slice(0, 12)}…` : 'local file';
        const r = row(el('strong', m.title), el('span', `${label} ${m.version} · ${mb(m.size)} · ${src}${m.analysis ? ' · ' + m.analysis.status : ''}`));
        r.dataset.id = m.id;
        r.append(btn(m.kind === 'fabric-jar' ? 'Export for Patcher' : m.kind === 'gmod' ? 'Preview / enable' : 'Use in shader preview', 'use', () => use(m)));
        r.append(btn('Remove', 'remove', async () => { await guard(async () => { await library.remove(m.id); say('Removed ' + m.title); render(true); }); }));
        wrap.append(r);
      }
      const usage = await library.usage().catch(() => 0);
      wrap.append(el('p', `Library size ${mb(usage)} of ${mb(core.LIBRARY_LIMIT)}`));
      body.replaceChildren(wrap);
    }
    async function use(m) {
      await guard(async () => {
        const file = await library.getFile(m.id);
        say(await handoff(m.kind, file, m));
      });
    }

    let token = 0;
    async function render(keepStatus) {
      const mine = ++token;
      for (const [id, b] of Object.entries(tabs)) b.setAttribute('aria-pressed', String(id === state.tab));
      controls.style.display = state.tab === 'library' || state.detail ? 'none' : 'flex';
      if (!keepStatus) say('');
      if (state.tab === 'library') await renderLibrary();
      else if (state.detail) await renderDetail();
      else await renderBrowse();
      if (mine !== token) return;
    }
    return Object.freeze({
      open(tab) { if (tab) state.tab = tab; if (!dialog.open) dialog.showModal(); render(); },
      dialog, state, render,
    });
  }
  root.GaiusModrinthUI = Object.freeze({mount});
})(globalThis);
