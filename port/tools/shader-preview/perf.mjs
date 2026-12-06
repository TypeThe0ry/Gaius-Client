import assert from 'node:assert/strict';

export async function measure(evaluate, sleep) {
  const setup = await evaluate(`(async () => {
    const quality = GaiusQuality;
    const preview = quality.shaderPack;
    const runtime = quality.runtime;
    const legacy = globalThis.__gaiusShaderPreviewLegacy;
    if (!legacy || preview !== legacy || legacy.enabled()) throw Error('Both shader paths must be OFF');
    const previous = ${JSON.stringify(process.env.SHADER_BASE_RUNTIME || '')};
    if (!previous) throw Error('Missing source quality-runtime URL');
    delete quality.runtime;
    try {
      await new Promise((resolve, reject) => {
        const script = document.createElement('script');
        script.src = previous;
        script.onload = resolve;
        script.onerror = reject;
        document.head.append(script);
      });
      const baseline = quality.runtime;
      if (!baseline || baseline === runtime) throw Error('Baseline quality hook did not load');
      if (String(baseline.endLevel) !== String(runtime.endLevel)) throw Error('OFF endLevel source changed');
      window.__shaderMeasureSelect = candidate => {
        quality.runtime = candidate ? runtime : baseline;
      };
      return true;
    } finally { quality.runtime = runtime; }
  })()`);
  assert.equal(setup, true);
  const pairs = [];
  const windowSample = `new Promise(resolve => {
    const start = performance.now();
    const quality = GaiusQuality.runtime;
    const gpu = GaiusWebGpu;
    const startFrames = quality.stats().frames;
    const startSubmits = gpu.submitCount;
    const frameTimes = [];
    let last = start;
    function sample(now) {
      if (now > last) frameTimes.push(now - last);
      last = now;
      if (now - start < 8000) return requestAnimationFrame(sample);
      const frames = quality.stats().frames - startFrames;
      const submits = gpu.submitCount - startSubmits;
      frameTimes.sort((a,b) => a-b);
      resolve({frames, submits, submitPerFrame: submits / frames,
        durationMs: now - start, frameRate: frames / (now - start), p95: frameTimes[Math.floor(0.95 * frameTimes.length)]});
    }
    requestAnimationFrame(sample);
  })`;
  try {
    for (let round = 0; round < 5; round++) {
      const pair = {order: round % 2 ? "B→A" : "A→B"};
      for (const candidate of round % 2 ? [true, false] : [false, true]) {
        await evaluate(`__shaderMeasureSelect(${candidate})`);
        await sleep(2000);
        pair[candidate ? 'candidate' : 'baseline'] = await evaluate(windowSample);
      }
      assert(pair.candidate.frames > 0 && pair.baseline.frames > 0);
      pair.gain = pair.candidate.frameRate / pair.baseline.frameRate - 1;
      pairs.push(pair);
    }
  } finally {
    await evaluate('__shaderMeasureSelect(true); delete window.__shaderMeasureSelect');
  }
  const gains = pairs.map(pair => pair.gain).sort((a,b) => a-b);
  return {pairs, medianGain: gains[2],
    everyWindowOneSubmit: pairs.every(({baseline, candidate}) =>
      baseline.submits === baseline.frames && candidate.submits === candidate.frames)};
}
