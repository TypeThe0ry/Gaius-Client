// Original Gaius test audit: drive the Shader Packs panel API (importFile -> apply -> reload -> OFF) in a GAIUS_SHADER2 site.
import {readFileSync} from 'node:fs';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
export async function run(api) {
  const {evaluate, sleep, output, screenshot, cdp} = api;
  const b64 = readFileSync(process.env.PACK_ZIP).toString('base64');
  const report = {steps: []};
  const note = (name, value) => report.steps.push({name, value});
  await sleep(2000);
  note('api', await evaluate('JSON.stringify({preview: typeof GaiusShaderPreview, zip: typeof GaiusShaderPreviewZip, pack: typeof GaiusShader2Pack})'));
  note('import', await evaluate(`(async () => { const bin = Uint8Array.from(atob('${b64}'), c => c.charCodeAt(0)); const ok = await GaiusShaderPreview.importFile(new File([bin], 'miniature.zip', {type: 'application/zip'})); return JSON.stringify({ok, snap: GaiusShaderPreview.snapshot()}); })()`));
  note('apply', await evaluate(`(async () => { const ok = await GaiusShaderPreview.apply(); return JSON.stringify({ok, snap: GaiusShaderPreview.snapshot(), state: GaiusShader2Pack.state()}); })()`));
  await sleep(15000);
  await screenshot('panel-applied');
  note('after-reload', await evaluate('JSON.stringify({post: GaiusShader2Post.state(), mrt: GaiusWebGpu.shaderMrt.variants})'));
  await evaluate('GaiusShaderPreview.off()');
  await sleep(15000);
  await screenshot('panel-off');
  note('after-off', await evaluate('JSON.stringify({snap: GaiusShaderPreview.snapshot(), override: GaiusShaderOverride.active(), post: GaiusShader2Post.enabled(), tag: GaiusShaderOverride.tagRevision()})'));
  await writeFile(join(output, 'panel-report.json'), JSON.stringify(report, null, 1));
  return report;
}
