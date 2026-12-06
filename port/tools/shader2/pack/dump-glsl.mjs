import {readFileSync, writeFileSync} from 'node:fs';
import {toVulkan} from './pack-compile.mjs';
const [dir, out] = process.argv.slice(2);
const ctx = {stubbed: new Set(), defaulted: new Set(), derived: new Set(), blockIds: [1,2,3]};
writeFileSync(out + '.v.glsl', toVulkan(readFileSync(dir + '.vsh.essl', 'utf8'), 'vertex', ctx));
writeFileSync(out + '.f.glsl', toVulkan(readFileSync(dir + '.fsh.essl', 'utf8'), 'fragment', ctx));
