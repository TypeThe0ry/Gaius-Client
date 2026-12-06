import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
export async function run(api) {
  const {evaluate, sleep, output} = api;
  await sleep(3000);
  const dump = await evaluate('JSON.stringify(globalThis.GaiusWebGpu?.dumpShaders?.() ?? null)');
  await writeFile(join(output, 'wgsl-dump.json'), dump || 'null');
  const stats = await evaluate('JSON.stringify({stats: globalThis.GaiusWebGpu?.stats, failure: globalThis.GaiusWebGpu?.failure, errors: globalThis.GaiusWebGpu?.errors, notes: globalThis.GaiusWebGpu?.notes})');
  await writeFile(join(output, 'gpu-stats.json'), stats || 'null');
  return {bytes: (dump || '').length};
}
