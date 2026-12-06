// Original Gaius test audit: dump WGSL, then build a water pool and a stone/glass cluster in view and screenshot.
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
export async function run(api) {
  const {evaluate, sleep, output, command, screenshot} = api;
  const steps = [];
  const state = async () => evaluate('JSON.stringify(window.__gaiusMinecraftState?.player ?? null)');
  await sleep(2000);
  const p = JSON.parse(await state() || 'null');
  steps.push({player: p});
  const x = Math.floor(p?.x ?? 0), y = Math.floor(p?.y ?? 80), z = Math.floor(p?.z ?? 0);
  for (const text of [
    `/fill ${x - 3} ${y - 1} ${z + 3} ${x + 3} ${y - 1} ${z + 9} minecraft:water`,
    `/fill ${x - 3} ${y} ${z + 10} ${x + 3} ${y + 2} ${z + 10} minecraft:stone`,
    `/fill ${x + 4} ${y} ${z + 4} ${x + 5} ${y + 1} ${z + 5} minecraft:glass`,
    `/time set 6000`,
    `/tp @s ${x} ${y} ${z} 0 22`,
  ]) {
    try { await command(text, null); } catch (e) { steps.push({failed: text, error: String(e).slice(0, 200)}); }
    await sleep(500);
  }
  await sleep(6000);
  await screenshot('scene');
  await writeFile(join(output, 'scene-steps.json'), JSON.stringify(steps, null, 1));
  const dump = await evaluate('JSON.stringify(globalThis.GaiusWebGpu?.dumpShaders?.() ?? null)');
  await writeFile(join(output, 'wgsl-dump.json'), dump || 'null');
  return {steps};
}
