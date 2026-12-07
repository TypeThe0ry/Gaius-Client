// SPDX-FileCopyrightText: 2026 TypeTheory (Gaius original)
// SPDX-License-Identifier: MIT

import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';

const core = new URL('../../../gpu/webgpu-core/src/', import.meta.url);
const java = name => process.env.JAVA_HOME ? join(process.env.JAVA_HOME, 'bin', name) : name;
const classes = mkdtempSync(join(tmpdir(), 'gaius-gpu-pool-'));
try {
  const inputs = ['main/java/dev/gaius/gpu/webgpu/GpuPoolSizing.java',
    'test/java/dev/gaius/gpu/webgpu/GpuPoolSizingTest.java'];
  execFileSync(java('javac'), ['-d', classes, ...inputs.map(p => fileURLToPath(new URL(p, core)))], {stdio: 'inherit'});
  const result = execFileSync(java('java'), ['-ea', '-cp', classes, 'dev.gaius.gpu.webgpu.GpuPoolSizingTest'], {encoding: 'utf8'});
  assert.equal(result.trim(), 'GPU_POOL_SIZING_OK');
  console.log(result.trim());
} finally {
  rmSync(classes, {recursive: true, force: true});
}
