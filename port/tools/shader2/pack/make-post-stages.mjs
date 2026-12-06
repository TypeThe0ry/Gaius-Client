// Original Gaius code (MIT). node make-post-stages.mjs SITE_DIR FSOUT_DIR(from GenFs) STAGES.json [world0|world-1|world1]
// Compiles the translated post programs (GenFs output) into stage objects for GaiusShader2Post.setup (page test without Java translation).
import {readFileSync, writeFileSync, existsSync} from 'node:fs';
import {loadTools, compileFullscreen} from './fs-compile.mjs';
const [site, dir, out, dim = 'world0'] = process.argv.slice(2);
const tools = await loadTools(site);
const order = ['prepare', 'deferred', 'composite', ...Array.from({length: 15}, (_, i) => 'composite' + (i + 1)), 'final'];
const stages = [];
for (const n of order) {
  const base = [`${dir}/shaders/${dim}/${n}`, `${dir}/shaders/${n}`].find(b => existsSync(b + '.fsh.essl'));
  if (!base) continue;
  const comments = existsSync(base + '.fsh.comments') ? readFileSync(base + '.fsh.comments', 'utf8').split('\n') : [];
  const compiled = compileFullscreen(tools, readFileSync(base + '.vsh.essl', 'utf8'), readFileSync(base + '.fsh.essl', 'utf8'), {final: n === 'final', fragmentComments: comments, rawFragment: ''});
  stages.push({name: n, compiled});
  console.log(n, 'writes', JSON.stringify(compiled.writes), 'reads', JSON.stringify(compiled.reads), 'flip', JSON.stringify(compiled.flip));
}
writeFileSync(out, JSON.stringify(stages));
