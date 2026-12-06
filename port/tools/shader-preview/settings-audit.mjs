import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {run as auditRender} from './audit.mjs';

export async function run(api) {
  const {cdp, key, evaluate, sleep, screenshot, output} = api;
  const steps = [];
  const findings = [];
  const panel = 'dialog[aria-label="Shader pack preview"]';

  async function waitFor(read, description, timeout = 10000) {
    const deadline = Date.now() + timeout;
    do {
      const result = await read();
      if (result) return result;
      await sleep(150);
    } while (Date.now() < deadline);
    throw Error(`Timed out: ${description}`);
  }

  async function click(x, y) {
    await cdp.send('Input.dispatchMouseEvent', {type: 'mouseMoved', x, y});
    await cdp.send('Input.dispatchMouseEvent', {type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1});
    await sleep(60);
    await cdp.send('Input.dispatchMouseEvent', {type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1});
  }

  const screen = () => evaluate('window.__gaiusMinecraftState?.screen');
  async function widget(label, scroll = false) {
    const point = await waitFor(async () => {
      const position = await evaluate(`(() => {
        const state = window.__gaiusMinecraftState;
        const widget = state?.screenWidgets?.find(item => item.visible !== false && item.active !== false &&
          String(item.text).startsWith(${JSON.stringify(label)}));
        const box = document.querySelector('canvas').getBoundingClientRect();
        if (!widget || !state.screenSize?.width) return null;
        const x = box.left + (widget.x + widget.width / 2) * box.width / state.screenSize.width;
        const y = box.top + (widget.y + widget.height / 2) * box.height / state.screenSize.height;
        if (y <= box.top + 32 || y >= box.bottom - 40) return null;
        return {x, y, text: widget.text};
      })()`);
      if (!position && scroll) {
        await cdp.send('Input.dispatchMouseEvent', {type: 'mouseWheel', x: 620, y: 300, deltaX: 0, deltaY: 150});
        await sleep(200);
      }
      return position;
    }, label);
    await click(point.x, point.y);
    steps.push({clicked: point});
  }

  async function element(query, label) {
    const point = await waitFor(() => evaluate(`(() => {
      const elements = Array.from(document.querySelectorAll(${JSON.stringify(query)}));
      const node = elements.find(item => !item.disabled && item.getClientRects().length &&
        (${JSON.stringify(label ?? '')} === '' || item.textContent === ${JSON.stringify(label ?? '')}));
      if (!node) return null;
      const box = node.getBoundingClientRect();
      return {x: box.x + box.width / 2, y: box.y + box.height / 2};
    })()`), label || query);
    await click(point.x, point.y);
    steps.push({clicked: label || query});
  }

  const snapshot = () => evaluate('GaiusShaderPreview.snapshot()');
  async function stateWhere(predicate, description) {
    return waitFor(async () => {
      const state = await snapshot();
      return predicate(state) ? state : null;
    }, description, 30000);
  }

  const escape = () => key('Escape', 'Escape', 27);
  try {
    await escape();
    await waitFor(async () => /PauseScreen/.test(await screen()), 'PauseScreen');
    await widget('Options');
    await waitFor(async () => /OptionsScreen/.test(await screen()), 'OptionsScreen');
    await widget('Video Settings');
    await waitFor(async () => /VideoSettingsScreen/.test(await screen()), 'VideoSettingsScreen');
    try {
      await widget('Shader Packs', true);
    } catch (error) {
      if (error.message !== 'Timed out: Shader Packs') throw error;
      // The canvas list does not expose nested widgets to screenWidgets.
      // The exact-site screenshot shows Shader Packs at 480,307 after scrolling to the end.
      const point = await evaluate(`(() => {const box = document.querySelector('canvas').getBoundingClientRect();
        return {x: box.left + box.width * 480 / 1279, y: box.top + box.height * 307 / 576};})()`);
      await click(point.x, point.y);
      steps.push({clicked: 'Shader Packs', source: 'exact-site settings screenshot', ...point});
    }
    await waitFor(async () => /BrowserShaderPacksScreen/.test(await screen()), 'BrowserShaderPacksScreen');
    await cdp.send('Page.enable');
    await cdp.send('Page.setInterceptFileChooserDialog', {enabled: true});
    let chosen;
    const opened = event => { chosen = event; };
    cdp.on('Page.fileChooserOpened', opened);
    try {
      await element(`${panel}[open] input[type=file]`);
      await waitFor(() => chosen?.backendNodeId, 'file chooser event');
      const file = resolve(process.env.SHADER_FIXTURES, 'fixed.zip');
      await cdp.send('DOM.setFileInputFiles', {files: [file], backendNodeId: chosen.backendNodeId});
      const imported = await stateWhere(state => state.message === 'Ready to preview', 'imported fixed.zip');
      const summary = await evaluate(`document.querySelector(${JSON.stringify(`${panel} p`)}).textContent`);
      assert.match(summary, /fixed\.zip.*final.*SHA-256 [a-f0-9]{64}/);
      steps.push({event: 'Page.fileChooserOpened', file, summary, imported});
    } finally {
      cdp.off('Page.fileChooserOpened', opened);
      await cdp.send('Page.setInterceptFileChooserDialog', {enabled: false});
    }
    await element(`${panel} button`, 'Preview');
    const previewed = await stateWhere(state => state.active !== 'OFF' && state.message.startsWith('Preview ready'), 'previewed');
    await element(`${panel} button`, 'Apply');
    const applied = await stateWhere(state => state.applied === previewed.active, 'applied');
    steps.push({applied, screenshot: await screenshot('settings-applied.png')});
    await element(`${panel} button`, 'OFF');
    steps.push({off: await stateWhere(state => state.active === 'OFF' && state.applied === 'OFF', 'OFF')});
    await element(`${panel} button`, 'Hide panel');
    for (let i = 0; i < 5 && await screen(); i++) {
      await escape();
      await sleep(350);
    }
    await waitFor(async () => !await screen(), 'returned to world');
  } catch (error) {
    findings.push(String(error));
    steps.push({screen: await screen().catch(() => null), screenshot: await screenshot('settings-error.png').catch(() => null)});
    // Restore the HUD-only view so the independent rendering checks can still run.
    await evaluate(`document.querySelector(${JSON.stringify(panel)})?.close(); GaiusShaderPreview.off();`).catch(() => {});
    for (let i = 0; i < 5 && await screen().catch(() => null); i++) {
      await escape();
      await sleep(350);
    }
  }
  await writeFile(resolve(output, 'settings-audit.json'), JSON.stringify({steps, findings}, null, 2) + '\n');
  if (process.env.SHADER_SETTINGS_ONLY === "1") return {findings, count: steps.length};
  const renders = await auditRender(api);
  return {findings: [...findings, ...renders.findings], count: renders.count + steps.length};
}
