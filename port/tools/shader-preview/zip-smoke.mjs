import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {join} from 'node:path';
import './zip.js';

const base = process.argv[2];
const read = name => readFile(join(base, name));
const extract = async name => {
  const bytes = await read(name);
  return GaiusShaderPreviewZip.extract(new File([bytes], name));
};
for (const [name, entries] of [['fixed', 2], ['gradient', 4], ['copy', 2], ['compile-error', 2]]) {
  const pack = await extract(`${name}.zip`);
  assert.equal(pack.entries, entries);
  assert.equal(pack.files.size, entries);
  assert.match(pack.hash, /^[a-f0-9]{64}$/);
}
await assert.rejects(extract('invalid.zip'));
const corrupt = await read('fixed.zip');
const start = 30 + corrupt.readUInt16LE(26) + corrupt.readUInt16LE(28);
corrupt[start + 4] ^= 13;
await assert.rejects(GaiusShaderPreviewZip.extract(new File([corrupt], 'corrupt.zip')));
console.log('ZIP smoke PASS: 4 original archives, 2 malformed/corrupt rejections');
