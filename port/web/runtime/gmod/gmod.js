/* Declarative HUD host. ZIP data is never evaluated, loaded as a URL, or inserted as HTML. */
(function (root) {
  'use strict';
  const MAX_ZIP = 24 * 1024, MAX_FILE = 8 * 1024, MAX_TOTAL = 32 * 1024;
  const MAX_ENTRIES = 12, MAX_MODS = 8;
  const CAPS = new Set(['hud.draw', 'input.bind', 'world.readSnapshot', 'storage.local']);
  const ID = /^[a-z][a-z0-9_-]{0,31}$/;
  const VERSION = /^(0|[1-9]\d{0,5})\.(0|[1-9]\d{0,5})\.(0|[1-9]\d{0,5})$/;
  const PATH = /^[a-z0-9_-]+(?:\/[a-z0-9_-]+)*\.json$/;
  const KEY = /^Alt\+Shift\+Digit[1-9]$/;
  const STORAGE = 'gaius.gmod.v1.26.3';
  const decoder = new TextDecoder('utf-8', {fatal: true, ignoreBOM: true});
  function check(ok, problem) { if (!ok) throw new Error(problem); }
  function fields(value, keys) {
    check(value && Object.getPrototypeOf(value) === Object.prototype &&
          Object.keys(value).length === keys.length && keys.every(k => Object.hasOwn(value, k)),
          'Unexpected or missing fields: ' + keys.join(', '));
  }
  function list(value, max, predicate) {
    check(Array.isArray(value) && value.length <= max && value.every(predicate), 'Invalid or oversized list');
    return value;
  }
  function unique(values) { check(new Set(values).size === values.length, 'Duplicate declaration'); }
  const crcTable = Uint32Array.from({length: 256}, (_, n) => {
    for (let k = 0; k < 8; ++k) n = (n >>> 1) ^ ((n & 1) ? 0xedb88320 : 0);
    return n;
  });
  function crc(bytes) {
    let c = 0xffffffff;
    for (const b of bytes) c = (c >>> 8) ^ crcTable[(c ^ b) & 255];
    return (c ^ 0xffffffff) >>> 0;
  }
  async function inflate(raw, size) {
    const reader = new Blob([raw]).stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader();
    const out = new Uint8Array(size);
    let offset = 0;
    try {
      for (;;) {
        const {done, value} = await reader.read();
        if (done) break;
        check(value.length <= size - offset, 'Actual ZIP output exceeds declared size');
        out.set(value, offset);
        offset += value.length;
      }
      check(offset === size, 'ZIP size mismatch');
      return out;
    } finally { await reader.cancel().catch(() => {}); }
  }
  async function unzip(bytes) {
    check(bytes instanceof Uint8Array && bytes.length >= 22 && bytes.length <= MAX_ZIP, 'ZIP size limit');
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const u16 = p => view.getUint16(p, true), u32 = p => view.getUint32(p, true);
    const end = bytes.length - 22;
    check(u32(end) === 0x06054b50 && u16(end + 4) === 0 && u16(end + 6) === 0 && u16(end + 20) === 0,
          'Expected single-disk ZIP with no archive comment');
    const count = u16(end + 10), central = u32(end + 16);
    check(count > 0 && count <= MAX_ENTRIES && u16(end + 8) === count && central + u32(end + 12) === end,
          'ZIP directory or entry limit');
    const entries = new Map(), spans = [];
    let p = central, total = 0;
    for (let i = 0; i < count; ++i) {
      check(p + 46 <= end && u32(p) === 0x02014b50, 'Invalid ZIP directory entry');
      const flags = u16(p + 8), method = u16(p + 10), sum = u32(p + 16);
      const packed = u32(p + 20), size = u32(p + 24), n = u16(p + 28), local = u32(p + 42);
      const next = p + 46 + n + u16(p + 30) + u16(p + 32);
      const mode = (u32(p + 38) >>> 16) & 0xf000;
      total += size;
      check((flags & ~0x800) === 0 && (method === 0 || method === 8) && u16(p + 34) === 0 &&
            (u32(p + 38) & 0x10) === 0 && (mode === 0 || mode === 0x8000) &&
            n > 0 && n <= 128 && next <= end && size <= MAX_FILE && total <= MAX_TOTAL,
            'Unsupported ZIP entry or size limit');
      const name = decoder.decode(bytes.subarray(p + 46, p + 46 + n));
      check((name === 'gaius.mod.json' || PATH.test(name)) && !entries.has(name), 'Invalid or duplicate ZIP path');
      check(local + 30 <= central && u32(local) === 0x04034b50 && u16(local + 6) === flags &&
            u16(local + 8) === method && u32(local + 14) === sum && u32(local + 18) === packed &&
            u32(local + 22) === size && u16(local + 26) === n, 'ZIP local header mismatch');
      const start = local + 30 + n + u16(local + 28), stop = start + packed;
      check(stop <= central && decoder.decode(bytes.subarray(local + 30, local + 30 + n)) === name &&
            (method !== 0 || packed === size), 'Invalid ZIP member bounds');
      spans.push([local, stop]);
      entries.set(name, {start, stop, size, method, sum});
      p = next;
    }
    let boundary = 0;
    for (const [start, stop] of spans.sort((a, b) => a[0] - b[0])) {
      check(start === boundary, 'Overlapping ZIP members or extra local data');
      boundary = stop;
    }
    check(boundary === central && p === end, 'Invalid ZIP length');
    for (const [name, entry] of entries) {
      const raw = bytes.subarray(entry.start, entry.stop);
      const data = entry.method === 8 ? await inflate(raw, entry.size) : raw;
      check(crc(data) === entry.sum, 'ZIP checksum mismatch');
      entries.set(name, JSON.parse(decoder.decode(data)));
    }
    return entries;
  }
  function text(s) { return typeof s === 'string' && s.length > 0 && s.length <= 64 && !/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/.test(s); }
  async function read(bytes) {
    const files = await unzip(bytes), m = files.get('gaius.mod.json');
    fields(m, ['schema','id','version','gameProfiles','apiVersion','side','depends','conflicts','capabilities','resources','entrypoints']);
    check(m.schema === 1 && m.apiVersion === 1 && m.side === 'client' && typeof m.id === 'string' && ID.test(m.id) &&
          typeof m.version === 'string' && VERSION.test(m.version) &&
          list(m.gameProfiles, 3, p => ['26.3','26.2','1.21.11'].includes(p)).includes('26.3'), 'Unsupported .gmod manifest');
    unique(m.gameProfiles);
    for (const d of list(m.depends, MAX_MODS, d => d !== null && typeof d === 'object')) {
      fields(d, ['id', 'version']);
      check(typeof d.id === 'string' && ID.test(d.id) && d.id !== m.id && typeof d.version === 'string' && VERSION.test(d.version), 'Invalid dependency');
    }
    unique(m.depends.map(d => d.id));
    unique(list(m.conflicts, MAX_MODS, id => typeof id === 'string' && ID.test(id) && id !== m.id));
    check(!m.depends.some(d => m.conflicts.includes(d.id)), 'Conflicting dependency');
    for (const c of list(m.capabilities, 12, c => c !== null && typeof c === 'object')) {
      fields(c, ['id', 'required']);
      check(typeof c.id === 'string' && /^[a-zA-Z][a-zA-Z0-9.]{0,47}$/.test(c.id) && typeof c.required === 'boolean', 'Invalid capability');
      check(!c.required || CAPS.has(c.id), 'Unknown required capability: ' + c.id);
    }
    unique(m.capabilities.map(c => c.id));
    const declared = c => m.capabilities.some(v => v.id === c);
    unique(list(m.resources, MAX_ENTRIES - 1, p => typeof p === 'string' && PATH.test(p) &&
         (p === `assets/${m.id}/lang/en_us.json` || p.startsWith(`assets/${m.id}/icons/`)) && files.has(p)));
    check(files.size === m.resources.length + 1, 'Undeclared resource');
    const labels = new Map(), icons = new Map();
    for (const p of m.resources) {
      const data = files.get(p);
      if (p === `assets/${m.id}/lang/en_us.json`) {
        check(data && Object.getPrototypeOf(data) === Object.prototype, 'Invalid labels');
        for (const [id, value] of list(Object.entries(data), 16, () => true)) {
          check(ID.test(id) && text(value), 'Invalid label');
          labels.set(id, value);
        }
      } else {
        check(list(data, 8, row => typeof row === 'string' && /^[.#]{8}$/.test(row)).length === 8, 'Expected 8×8 icon');
        icons.set(p, data);
      }
    }
    fields(m.entrypoints, ['hud', 'keys']);
    const hud = list(m.entrypoints.hud, 8, item => item !== null && typeof item === 'object');
    const keys = list(m.entrypoints.keys, 1, item => item !== null && typeof item === 'object');
    check(hud.length && declared('hud.draw'), 'Missing HUD nodes or capability');
    for (const node of hud) {
      switch (node.type) {
        case 'text': fields(node, ['type','label']); check(typeof node.label === 'string' && labels.has(node.label), 'Unknown label'); break;
        case 'coords': case 'clock': fields(node, ['type']); check(declared('world.readSnapshot'), 'Snapshot capability required'); break;
        case 'icon': fields(node, ['type','path']); check(typeof node.path === 'string' && icons.has(node.path), 'Unknown icon'); break;
        default: throw new Error('Unknown HUD node');
      }
    }
    for (const key of keys) {
      fields(key, ['type','key']);
      check(key.type === 'toggle' && typeof key.key === 'string' && KEY.test(key.key) && declared('input.bind'), 'Unsupported key binding');
    }
    return {m, hud, keys, labels, icons};
  }
  function host(store, onChange) {
    let mods = new Map();
    const recognized = p => p.m.capabilities.filter(c => CAPS.has(c.id)).map(c => c.id);
    function admit(records, p) {
      const id = p.m.id;
      check(!records.has(id), 'Duplicate mod ID: ' + id);
      check(records.size < MAX_MODS, 'Installed mod limit');
      for (const d of p.m.depends) check(records.get(d.id)?.p.m.version === d.version, 'Missing or mismatched dependency: ' + d.id);
      for (const [other, r] of records) {
        check(!p.m.conflicts.includes(other) && !r.p.m.conflicts.includes(id), 'Conflicting mod: ' + other);
        check(!p.keys.some(k => r.p.keys.some(l => k.key === l.key)), 'Conflicting key binding: ' + other);
      }
    }
    function active() {
      const ids = new Set();
      for (const [id, r] of mods) if (r.enabled && r.grants.has('hud.draw') &&
        r.p.m.capabilities.every(c => !c.required || r.grants.has(c.id)) && r.p.m.depends.every(d => ids.has(d.id))) ids.add(id);
      return ids;
    }
    function update(next) {
      store.setItem(STORAGE, JSON.stringify([...next.values()].map(r => ({zip:r.zip, enabled:r.enabled,
        grants:[...r.grants], visible:r.grants.has('storage.local') ? r.visible : true}))));
      mods = next;
      onChange();
    }
    function alter(id, fn) {
      const r = mods.get(id);
      check(r, 'Mod is not installed');
      update(new Map(mods).set(id, fn(r)));
    }
    return Object.freeze({
      async restore() {
        const data = store.getItem(STORAGE);
        if (data === null) return;
        const next = new Map();
        check(data.length <= 300000, 'Stored mod data too large');
        for (const item of list(JSON.parse(data), MAX_MODS, () => true)) {
          fields(item, ['zip','enabled','grants','visible']);
          check(typeof item.zip === 'string' && item.zip.length <= MAX_ZIP * 4 / 3 &&
                typeof item.enabled === 'boolean' && typeof item.visible === 'boolean', 'Invalid stored mod');
          const p = await read(Uint8Array.from(atob(item.zip), c => c.charCodeAt(0)));
          admit(next, p);
          const grants = new Set(list(item.grants, CAPS.size, c => recognized(p).includes(c)));
          next.set(p.m.id, {p, zip:item.zip, enabled:item.enabled, grants, visible:!grants.has('storage.local') || item.visible});
        }
        mods = next;
        onChange();
      },
      async preview(bytes) {
        check(bytes instanceof Uint8Array && bytes.length <= MAX_ZIP, 'ZIP size limit');
        bytes = bytes.slice();
        const p = await read(bytes);
        admit(mods, p);
        const zip = btoa(String.fromCharCode(...bytes));
        return Object.freeze({id:p.m.id, version:p.m.version, depends:p.m.depends.map(d => `${d.id}@${d.version}`),
          capabilities:p.m.capabilities.map(c => ({...c, recognized:CAPS.has(c.id)})),
          install(granted) {
            admit(mods, p);
            const allow = new Set(list(granted, CAPS.size, c => recognized(p).includes(c)));
            update(new Map(mods).set(p.m.id, {p, zip, enabled:true, grants:allow, visible:true}));
          }});
      },
      inventory() {
        const ids = active();
        return [...mods].map(([id, r]) => ({id, version:r.p.m.version, enabled:r.enabled, active:ids.has(id),
          visible:r.visible, capabilities:r.p.m.capabilities.map(c => ({...c, recognized:CAPS.has(c.id), granted:r.grants.has(c.id)}))}));
      },
      enable(id, enabled) { alter(id, r => ({...r, enabled:enabled === true})); },
      grant(id, cap, granted) {
        alter(id, r => {
          check(recognized(r.p).includes(cap), 'Not a recognized declared capability');
          const grants = new Set(r.grants);
          if (granted === true) grants.add(cap); else grants.delete(cap);
          return {...r, grants, visible:cap === 'storage.local' && !granted ? true : r.visible};
        });
      },
      uninstall(id) {
        check(mods.has(id), 'Mod is not installed');
        for (const r of mods.values()) check(!r.p.m.depends.some(d => d.id === id), 'Uninstall dependent first: ' + r.p.m.id);
        const next = new Map(mods);
        next.delete(id);
        update(next);
      },
      toggle(id) {
        check(active().has(id), 'Mod is not active');
        const r = mods.get(id);
        if (r.grants.has('storage.local')) alter(id, r => ({...r, visible:!r.visible}));
        else { r.visible = !r.visible; onChange(); }
      },
      bindings() {
        return [...active()].flatMap(id => {
          const r = mods.get(id);
          return r.grants.has('input.bind') ? r.p.keys.map(k => [k.key, id]) : [];
        });
      },
      render(x, y, z, tick) {
        if (![x,y,z,tick].every(Number.isFinite)) return [];
        const position = [x,y,z].map(Math.floor).join(' / ');
        return [...active()].flatMap(id => {
          const r = mods.get(id);
          if (!r.visible) return [];
          const values = r.p.hud.flatMap(node => {
            switch (node.type) {
              case 'text': return [{text:r.p.labels.get(node.label)}];
              case 'icon': return [{pixels:r.p.icons.get(node.path).join('')}];
              case 'coords': return r.grants.has('world.readSnapshot') ? [{text:position}] : [];
              case 'clock': return r.grants.has('world.readSnapshot') ? [{text:String(Math.trunc(tick))}] : [];
            }
          });
          return values.length ? [{id, values}] : [];
        });
      }
    });
  }
  root.__gaiusGmodHost = Object.freeze({host, MAX_ZIP});
})(globalThis);
