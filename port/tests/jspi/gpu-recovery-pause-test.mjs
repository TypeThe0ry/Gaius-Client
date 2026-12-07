// SPDX-FileCopyrightText: 2026 TypeTheory (Gaius original)
// SPDX-License-Identifier: MIT

import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';

const source = readFileSync(new URL('../../web/runtime/wasmgc/gaius-jspi.js', import.meta.url), 'utf8');
const context = {
  console, MessageChannel, setTimeout, clearTimeout, performance,
  document: {visibilityState: 'hidden'},
  WebAssembly: {Suspending: function (fn) { return fn; }, promising: fn => fn},
  GaiusWebGpu: {waitingForRecoveryReload: false},
};
vm.runInNewContext(source, context);
const scheduler = context.GaiusJspi.createScheduler();
const imports = {};
const host = context.GaiusJspi.installJspi(imports, scheduler, () => ({}), () => {});
const jspi = imports.gaiusJspi;
let resumed = 0;
const onResume = () => { resumed++; };
assert.equal(await jspi.park(0, 1), 0, 'healthy main-thread sleep resumes');
let finishReplay;
context.GaiusWebGpu.whenRecovered = () => replay;
const replay = new Promise(resolve => { finishReplay = resolve; });
context.GaiusWebGpu.recovering = true;
let framesResumed = 0;
const replayFrame = jspi.awaitFrame(0, 1).then(value => { framesResumed++; return value; });
assert.equal(await jspi.park(1, 1), 0, 'other activations still run during in-place recovery');
await new Promise(resolve => setTimeout(resolve, 90));
assert.equal(framesResumed, 0, 'main activation stays parked while resources replay');
context.GaiusWebGpu.recovering = false;
finishReplay(true);
assert.equal(await replayFrame, 1, 'the same main activation resumes after in-place recovery');
assert.equal(framesResumed, 1);
const pending = jspi.park(0, 10).then(onResume, () => {});
context.GaiusWebGpu.waitingForRecoveryReload = true;
jspi.unpark(0);
const frame = jspi.awaitFrame(0, 1).then(onResume, () => {});
assert.equal(await jspi.park(1, 1), 0, 'a non-render thread can still wake');
await new Promise(resolve => setTimeout(resolve, 90));
assert.equal(resumed, 0, 'neither a task, a timer nor a frame can resume the lost renderer');
host.close();
await pending;
void frame;
console.log('JSPI GPU recovery pause PASS');
