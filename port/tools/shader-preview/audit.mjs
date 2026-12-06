import assert from 'node:assert/strict';
import {readFile, writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {measure} from './perf.mjs';

export async function run({evaluate, command, screenshot, sleep, output, player}) {
  const rows = [];
  const findings = [];
  let perf = null;
  const snap = () => evaluate("GaiusShaderPreview.snapshot()");
  async function until(predicate) {
    for (let retries = 0; retries < 120; retries++) {
      const state = await snap();
      if (predicate(state)) return state;
      await sleep(250);
    }
    throw new Error(`Shader timeout: ${JSON.stringify(await snap())}`);
  }
  async function capture(name) {
    const before = await snap();
    const path = await screenshot(`${name}.png`);
    assert(path, `Screenshot missing: ${name}`);
    rows.push({name, path, before, after: await snap()});
  }
  async function load(name) {
    const bytes = (await readFile(join(process.env.SHADER_FIXTURES, name + '.zip'))).toString('base64');
    return evaluate(`GaiusShaderPreview.importFile(new File([Uint8Array.from(atob(${JSON.stringify(bytes)}), c => c.charCodeAt(0))], ${JSON.stringify(name + '.zip')}))`);
  }
  async function gameTime() {
    const result = await command('/time query gametime', /The (?:game )?time is (\d+)/i);
    assert(result.ok, JSON.stringify(result));
    return Number(result.response.match(/The (?:game )?time is (\d+)/i)[1]);
  }
  async function stepTicks(name) {
    const before = await gameTime();
    await command('/tick step 20', null, true);
    await sleep(1500);
    const after = await gameTime();
    rows.push({name, before, after, ticks: after - before});
    assert.equal(after - before, 20);
  }
  async function preview(expected = 'Preview ready') {
    assert(await evaluate('GaiusShaderPreview.preview()'));
    return until(state => state.message.startsWith(expected) || state.message.startsWith('Compile rejected'));
  }
  try {
    assert.equal(await evaluate('globalThis.__gaiusGpuBackend'), 'webgpu');
    assert(await evaluate('Boolean(GaiusShaderPreview)'));
    await command('/weather clear');
    await command('/time set noon');
    await command('/gamerule advance_time false');
    await command('/gamerule advance_weather false');
    await command('/gamemode creative');
    await command(`/tp @s ${player.x} ${player.y} ${player.z} 0 24`);
    await command('/tick freeze');
    await sleep(2000);
    const pose = await evaluate('globalThis.__gaiusMinecraftState?.player');
    rows.push({name: 'pose', pose});
    await capture('off');
    assert.equal(await load('fixed'), true);
    const fixed = await preview();
    assert.match(fixed.message, /^Preview ready/);
    await until(state => state.frames > fixed.frames + 2);
    await capture('on');
    assert(await evaluate('GaiusShaderPreview.apply()'));
    assert.equal(await load('invalid'), false);
    assert.equal((await snap()).active, fixed.active);
    await capture('invalid-zip');
    assert.equal(await load('compile-error'), true);
    const error = await preview('Compile rejected');
    assert.match(error.message, /^Compile rejected/);
    assert.equal(error.active, fixed.active);
    await capture('compile-error');
    assert.equal(await load('gradient'), true);
    const gradient = await preview();
    assert.match(gradient.message, /^Preview ready/);
    await until(state => state.frames > gradient.frames + 2);
    await capture('gradient');
    await evaluate('GaiusShaderPreview.cancel()');
    await until(state => state.active === fixed.active);
    await capture('cancelled');
    assert.equal(await load('copy'), true);
    const copy = await preview();
    assert.match(copy.message, /^Preview ready/);
    await until(state => state.frames > copy.frames + 2);
    await capture('copy');
    await evaluate('GaiusShaderPreview.off()');
    await until(state => !state.retired && state.created === state.destroyed);
    await sleep(500);
    await capture('off-return');
    if (process.env.SHADER_BASE_RUNTIME) {
      perf = await measure(evaluate, sleep);
      if (!perf.everyWindowOneSubmit) findings.push('OFF submit/frame changed');
      if (Math.abs(perf.medianGain) > 0.015) findings.push('OFF paired median outside ±1.5%');
    }
    await stepTicks('tick-off');
    assert.equal(await load('fixed'), true);
    assert.match((await preview()).message, /^Preview ready/);
    await stepTicks('tick-on');
    await evaluate('GaiusShaderPreview.off()');
    await until(state => !state.retired && state.created === state.destroyed);
    await stepTicks('tick-off-return');
  } catch (error) {
    findings.push(String(error));
    try { rows.push({name: 'error', ...await snap()}); } catch {}
  }
  await writeFile(join(output, 'shader-audit.json'), JSON.stringify({rows, findings, perf}, null, 2));
  return {findings, count: rows.length};
}
