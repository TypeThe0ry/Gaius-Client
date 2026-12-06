// Minimal ZIP writer for tests (stored or deflated), plus fixture builders. Original Gaius code.
import {deflateRawSync, crc32 as zcrc} from 'node:zlib';
import {createHash} from 'node:crypto';
export function zip(files, {deflate = true} = {}) {
  const parts = [], central = [];
  let offset = 0;
  for (const [name, content] of Object.entries(files)) {
    const data = Buffer.from(content), nm = Buffer.from(name), method = deflate && data.length > 0 ? 8 : 0;
    const packed = method ? deflateRawSync(data) : data, crc = zcrc(data);
    const h = Buffer.alloc(30); h.writeUInt32LE(0x04034b50, 0); h.writeUInt16LE(20, 4); h.writeUInt16LE(0, 6); h.writeUInt16LE(method, 8);
    h.writeUInt32LE(crc, 14); h.writeUInt32LE(packed.length, 18); h.writeUInt32LE(data.length, 22); h.writeUInt16LE(nm.length, 26);
    parts.push(h, nm, packed);
    const c = Buffer.alloc(46); c.writeUInt32LE(0x02014b50, 0); c.writeUInt16LE(20, 4); c.writeUInt16LE(20, 6); c.writeUInt16LE(method, 10);
    c.writeUInt32LE(crc, 16); c.writeUInt32LE(packed.length, 20); c.writeUInt32LE(data.length, 24); c.writeUInt16LE(nm.length, 28); c.writeUInt32LE(offset, 42);
    central.push(c, nm);
    offset += 30 + nm.length + packed.length;
  }
  const cd = Buffer.concat(central), e = Buffer.alloc(22);
  e.writeUInt32LE(0x06054b50, 0); e.writeUInt16LE(Object.keys(files).length, 8); e.writeUInt16LE(Object.keys(files).length, 10);
  e.writeUInt32LE(cd.length, 12); e.writeUInt32LE(offset, 16);
  return new Uint8Array(Buffer.concat([...parts, cd, e]));
}
export const hashes = bytes => ({sha1: createHash('sha1').update(bytes).digest('hex'), sha512: createHash('sha512').update(bytes).digest('hex')});
const fsh = 'layout(set=0,binding=0) uniform sampler2D colortex0;\nvoid main(){}\n';
export const shaderOk = () => zip({'shaders/final.vsh': 'void main(){}', 'shaders/final.fsh': fsh, 'shaders/composite.vsh': 'void main(){}', 'shaders/composite.fsh': fsh});
export const shaderHeavy = () => zip({'MyPack/shaders/final.vsh': 'x', 'MyPack/shaders/final.fsh': 'uniform sampler2D colortex3;\nconst int shadowMapResolution = 2048;',
  'MyPack/shaders/composite1.vsh': 'x', 'MyPack/shaders/composite1.fsh': 'x', 'MyPack/shaders/gbuffers_terrain.vsh': 'x', 'MyPack/shaders/gbuffers_terrain.fsh': 'x', 'MyPack/shaders/shadow.vsh': 'x', 'MyPack/shaders/shadow.fsh': 'x'});
export const gmodOk = (extra = {}) => zip({'gaius.mod.json': JSON.stringify({schema: 1, id: 'demo', version: '1.0.0', gameProfiles: ['26.3'], apiVersion: 1, side: 'client', depends: [], conflicts: [],
  capabilities: [{id: 'hud.draw', required: true}, {id: 'weird.cap', required: false}], resources: [`assets/demo/lang/en_us.json`], entrypoints: {hud: [{type: 'text', label: 'hi'}], keys: []}, ...extra}), 'assets/demo/lang/en_us.json': '{"hi":"Hello"}'});
export const fabricJar = (mod = {}) => zip({'fabric.mod.json': JSON.stringify({schemaVersion: 1, id: 'cool', version: '2.0', environment: 'client', entrypoints: {client: ['a.B']},
  mixins: ['cool.mixins.json'], depends: {minecraft: '*', 'fabric-api': '*'}, ...mod}), 'a/B.class': '\xca\xfe\xba\xbe'});
