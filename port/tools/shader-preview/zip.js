// Narrow, bounded ZIP reader for the opt-in shader preview.
(() => {
  const maxZip = 32 * 1024 * 1024;
  const maxFile = 4 * 1024 * 1024;
  const maxTotal = 128 * 1024 * 1024;
  const decoder = new TextDecoder('utf-8', {fatal: true});
  const crcTable = Uint32Array.from({length: 256}, (_, value) => {
    for (let bit = 0; bit < 8; bit++) value = (value >>> 1) ^ ((value & 1) ? 0xedb88320 : 0);
    return value;
  });

  async function extract(file) {
    if (file.size > maxZip || file.size < 22) throw new Error(`Invalid ZIP size (${file.size} bytes)`);
    const buffer = await file.arrayBuffer();
    const bytes = new Uint8Array(buffer);
    const view = new DataView(buffer);
    const u16 = offset => view.getUint16(offset, true);
    const u32 = offset => view.getUint32(offset, true);
    const text = (offset, length) => decoder.decode(bytes.subarray(offset, offset + length));
    const invalid = () => { throw new Error('Invalid or unsupported ZIP structure'); };
    let end = bytes.length - 22;
    while (end >= 0 && bytes.length - end <= 65557 &&
        (u32(end) !== 0x06054b50 || end + 22 + u16(end + 20) !== bytes.length)) end--;
    if (end < 0 || bytes.length - end > 65557) invalid();
    const count = u16(end + 10);
    const central = u32(end + 16);
    if (!count || count > 4096 || u16(end + 4) || u16(end + 6) || u16(end + 8) !== count ||
        central + u32(end + 12) !== end) invalid();
    const entries = [];
    const names = new Set();
    const roots = new Set();
    let total = 0;
    let offset = central;
    for (let i = 0; i < count; i++) {
      if (offset + 46 > end || u32(offset) !== 0x02014b50 || u16(offset + 34)) invalid();
      const flags = u16(offset + 8);
      const method = u16(offset + 10);
      const crc = u32(offset + 16);
      const compressed = u32(offset + 20);
      const size = u32(offset + 24);
      const length = u16(offset + 28);
      if (offset + 46 + length > end) invalid();
      const name = text(offset + 46, length);
      const local = u32(offset + 42);
      offset += 46 + length + u16(offset + 30) + u16(offset + 32);
      const directory = name.endsWith('/');
      const key = name.replace(/\/$/, '').normalize('NFC').toLowerCase();
      if (/[\\:\u0000-\u001f]/.test(name) || key.split('/').some(part => !part || part === '.' || part === '..') || names.has(key)) {
        throw new Error(`Unsafe or ambiguous ZIP path: ${name}`);
      }
      names.add(key);
      total += size;
      if (size > maxFile || total > maxTotal) throw new Error(`ZIP expanded size limit exceeded at ${name}`);
      if ((flags & ~0x080e) || (method !== 0 && method !== 8) || (directory && size) ||
          local + 30 > central || u32(local) !== 0x04034b50 || u16(local + 6) !== flags ||
          u16(local + 8) !== method || u16(local + 26) !== length ||
          // Streaming writers (data descriptor, flag 0x08) leave crc/sizes zero in the local header; the central directory is authoritative.
          (!(flags & 8) && (u32(local + 14) !== crc || u32(local + 18) !== compressed || u32(local + 22) !== size))) invalid();
      const start = local + 30 + length + u16(local + 28);
      if (start + compressed > central || text(local + 30, length) !== name) invalid();
      const match = /^([^/]+\/)?shaders\/(.+)$/.exec(name);
      if (match && !directory) roots.add(match[1] || '');
      entries.push({local, start, compressed, size, crc, method, name, directory});
    }
    if (offset !== end || roots.size !== 1) throw new Error('ZIP must have one shaders/ root');
    entries.sort((a, b) => a.local - b.local);
    for (let i = 1; i < entries.length; i++) {
      if (entries[i - 1].start + entries[i - 1].compressed > entries[i].local) invalid();
    }
    const prefix = [...roots][0] + 'shaders/';
    const files = new Map();
    const textures = new Map(); // shaders/textures/*.png (noise maps), raw bytes
    for (const entry of entries) {
      if (entry.directory) continue;
      const raw = bytes.subarray(entry.start, entry.start + entry.compressed);
      let data = raw;
      if (entry.method === 8) {
        const reader = new Blob([raw]).stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader();
        data = new Uint8Array(entry.size);
        let written = 0;
        try {
          for (;;) {
            const {done, value} = await reader.read();
            if (done) break;
            if (written + value.length > data.length) throw new Error(`ZIP inflated past declared size: ${entry.name}`);
            data.set(value, written);
            written += value.length;
          }
        } finally {
          await reader.cancel().catch(() => {});
        }
        if (written !== entry.size) invalid();
      }
      let crc = -1;
      for (const byte of data) crc = crcTable[(crc ^ byte) & 255] ^ (crc >>> 8);
      if (data.length !== entry.size || (crc ^ -1) >>> 0 !== entry.crc) throw new Error(`Bad ZIP CRC: ${entry.name}`);
      if (entry.name.startsWith(prefix) && /\.(?:vsh|fsh|csh|glsl|h|hsh|inc|properties)$/i.test(entry.name)) {
        files.set(entry.name.slice(prefix.length), decoder.decode(data));
      }
      else if (entry.name.startsWith(prefix + 'textures/') && /\.png$/i.test(entry.name) && textures.size < 64) {
        textures.set(entry.name.slice(prefix.length), data.slice());
      }
    }
    const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', buffer));
    const hash = Array.from(digest, byte => byte.toString(16).padStart(2, '0')).join('');
    return {name: file.name, size: file.size, entries: count, hash, files, textures};
  }

  globalThis.GaiusShaderPreviewZip = Object.freeze({extract});
})();
