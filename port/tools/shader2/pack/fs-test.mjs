// Original Gaius code (MIT). GAIUS_SHADER2 fixture test; translated ZIP content stays in a temp directory.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';
import {existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {createContext, runInContext} from 'node:vm';
import {compileFullscreen, loadTools, parseTargets, uniformTypes} from './fs-compile.mjs';

const site = resolve(process.env.S2_FS_SITE ?? 'site');
const reportPath = resolve(process.argv[2] ?? 'shader2-fs-result.md');
const requireEnv = name => {
  const value = process.env[name];
  if (!value) throw new Error(`set ${name} to the local shader pack ZIP path`);
  return value;
};
const fixtures = [
  ['Miniature 2.19', requireEnv('S2_FS_MINIATURE')],
  ['MakeUp UltraFast 9.6b', requireEnv('S2_FS_MAKEUP')],
];
const javaSources = fileURLToPath(new URL('../adapter/src/dev/gaius/shader2/glsl/', import.meta.url));
const require = createRequire(import.meta.url);
const read = path => readFileSync(path, 'utf8');
const programs = [];
const escapeCell = text => text.replaceAll('|', '\\|').replace(/[\r\n]+/g, ' / ');
const category = error => error.category ?? (/^shaderc /.test(error.message) ? '翻译器缺口' : '其他');

function customTextures(properties, name) {
  const family = /\/(prepare|deferred|composite|final)/.exec(name)?.[1];
  const known = new Set();
  for (const match of properties.matchAll(/^\s*texture\.(?:(\w+)\.)?(\w+)\s*=/gm)) {
    // Iris uses the composite texture stage for final.
    if (!match[1] || match[1] === family || (family === 'final' && match[1] === 'composite')) known.add(match[2]);
  }
  return known;
}

function translateFixtures(temp, tools) {
  const java = join(temp, 'classes');
  mkdirSync(java);
  execFileSync('javac', ['-d', java, ...readdirSync(javaSources).filter(name => name.endsWith('.java')).map(name => join(javaSources, name))], {stdio: 'inherit'});
  for (const [pack, zip] of fixtures) {
    const dest = join(temp, pack);
    execFileSync('java', ['-Ds2.fullscreen=true', '-cp', java, 'dev.gaius.shader2.glsl.GenFs', zip, dest], {stdio: 'inherit'});
    const propertiesPath = join(dest, 'shaders.properties.active');
    const properties = existsSync(propertiesPath) ? read(propertiesPath) : '';
    const entries = read(join(dest, 'programs.tsv')).trim().split('\n').filter(Boolean);
    if (!entries.length) throw new Error(`${pack} has no fullscreen programs`);
    for (const entry of entries) {
      const [name, kind] = entry.split('\t');
      const program = {pack, name};
      programs.push(program);
      const stem = join(dest, name);
      if (kind === 'compute') {
        program.error = '需要 compute：ZIP 中有同名 .csh 阶段';
      } else if (kind === 'translator') {
        program.error = `翻译器缺口：${read(stem + '.error.txt')}`;
      } else {
        try {
          program.result = compileFullscreen(tools, read(stem + '.vsh.essl'), read(stem + '.fsh.essl'), {
            fragmentComments: read(stem + '.fsh.comments').split('\n'),
            customSamplers: customTextures(properties, name),
            final: /\/final\d*$/.test(name),
          });
        } catch (error) {
          program.error = `${category(error)}：${error.message}`;
        }
      }
    }
  }
}

function probeFullscreen(tools) {
  assert.deepEqual(parseTargets('/* DRAWBUFFERS:012 */'), [0, 1, 2]);
  assert.deepEqual(parseTargets('/* RENDERTARGETS: 7, N, 2 */'), [7, null, 2]);
  assert.deepEqual(parseTargets('// DRAWBUFFERS:0'), [0]);
  assert.deepEqual(parseTargets('/* RENDERTARGETS: 7, N, 2 */', ['DRAWBUFFERS:36']), [3, 6]);
  assert.equal(uniformTypes.gbufferModelViewInverse, 'mat4');
  assert.equal(uniformTypes.eyeBrightnessSmooth, 'ivec2');
  assert.throws(() => compileFullscreen(tools, '', '', {compute: true}), {category: '需要 compute'});
  assert.throws(() => compileFullscreen(tools, '', 'layout(rgba8) uniform writeonly image2D dest;'), {category: '自定义 image'});
  const vertex = `#version 300 es
    layout(location = 1) in vec2 iris_UV0;
    uniform vec3 direction;
    uniform float gain;
    out mat2 basis;
    out vec2 linkedUV;
    void main() {
      basis = mat2(direction.xy, vec2(1.0));
      linkedUV = iris_UV0;
      gl_Position = vec4(0.0);
    }`;
  const fragment = `#version 300 es
    in vec2 texcoord;
    in mat2 basis;
    in vec2 linkedUV;
    flat in int missing;
    uniform vec3 direction;
    uniform float gain;
    uniform mat2 transform;
    uniform float weights[2];
    uniform bool enabled;
    uniform sampler2D colortex7;
    uniform sampler2D depthtex1;
    uniform sampler2D noisetex;
    out vec4 first, second;
    void main() {
      float value = direction.z + gain + transform[1].y + weights[1] + float(enabled) + basis[0].x + float(missing);
      first = vec4(texcoord, linkedUV.y, value);
      second = texelFetch(colortex7, ivec2(0), 0) + texelFetch(depthtex1, ivec2(0), 0) + texture(noisetex, texcoord);
    }`;
  const options = {rawFragment: '/* RENDERTARGETS:7,2 */'};
  const probe = compileFullscreen(tools, vertex, fragment, options);
  assert.deepEqual(probe.reads, {colortex: [7], depthtex: [1], other: ['noisetex']});
  assert.deepEqual(probe.writes, [7, 2]);
  assert.deepEqual(probe.flip, [7]);
  assert.deepEqual(probe.uniforms.map(({name, type, offset}) => [name, type, offset]), [
    ['direction', 'vec3', 0], ['gain', 'float', 12], ['transform', 'mat2', 16], ['weights', 'float', 48], ['enabled', 'bool', 80],
  ]);
  assert.equal(probe.layout.packFrame.byteLength, 96);
  for (const stage of [probe.vertex, probe.fragment]) {
    const frame = stage.bindings.find(slot => slot.group === 0 && slot.binding === 0);
    assert.ok(frame.used && frame.size <= probe.layout.packFrame.byteLength);
  }
  assert.deepEqual(probe.layout.samplers.map(({textureBinding, samplerBinding}) => [textureBinding, samplerBinding]), [[2, 3], [4, 5], [6, 7]]);
  assert.deepEqual(probe.layout.samplers[0].samplerStages, []);
  assert.deepEqual(probe.layout.samplers[2].samplerStages, ['fragment']);
  assert.match(probe.vertex.wgsl, /@builtin\(vertex_index\)/);
  assert.match(probe.fragment.wgsl, /@location\(1\)/);
  const custom = compileFullscreen(tools, vertex, fragment, {...options, customSamplers: ['colortex7']});
  assert.deepEqual(custom.flip, []);
  assert.deepEqual(custom.reads.other, ['colortex7', 'noisetex']);
  const context = createContext({TextEncoder});
  for (const file of ['pack-core.js', 'fs-compile.js']) runInContext(read(new URL(file, import.meta.url)), context);
  const pageProbe = context.GaiusShader2Fullscreen.compileFullscreen(tools, vertex, fragment, options);
  assert.equal(JSON.stringify(pageProbe), JSON.stringify(probe));
  return probe;
}

async function chromeValidate(entries) {
  const puppeteer = require(process.env.S2_FS_PUPPETEER ?? 'puppeteer-core');
  const browser = await puppeteer.launch({
    executablePath: process.env.S2_FS_CHROME ?? '/usr/local/bin/google-chrome', headless: true,
    pipe: true,
    args: ['--disable-crashpad-for-testing', '--enable-unsafe-webgpu', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'],
  });
  try {
    const page = await browser.newPage();
    // A trustworthy origin without a listening socket or access to the staged game site.
    await page.setRequestInterception(true);
    page.on('request', request => request.respond({status: 200, contentType: 'text/html', body: '<title>Gaius shader2-fs</title>'}));
    await page.goto('http://localhost/gaius-shader2-fs');
    const summary = await page.evaluate(async entries => {
      if (!navigator.gpu) return {blocked: 'Chrome 未暴露 navigator.gpu'};
      const adapter = await navigator.gpu.requestAdapter();
      if (!adapter) return {blocked: 'Chrome 未返回 WebGPU 适配器'};
      const info = adapter.info;
      let device;
      try { device = await adapter.requestDevice(); }
      catch (error) { return {blocked: `requestDevice 失败：${error.message}`}; }
      const errors = [];
      for (const {vertex, fragment, writes} of entries) {
        try {
          const modules = [];
          for (const [stage, code] of [['vertex', vertex], ['fragment', fragment]]) {
            device.pushErrorScope('validation');
            const shader = device.createShaderModule({code});
            const [validation, messages] = await Promise.all([device.popErrorScope(), shader.getCompilationInfo()]);
            const details = messages.messages.filter(item => item.type === 'error')
              .map(item => `${stage}:${item.lineNum}:${item.linePos} ${item.message}`).join('\n');
            if (details || validation) throw new Error(details || validation.message);
            modules.push(shader);
          }
          device.pushErrorScope('validation');
          device.createRenderPipeline({layout: 'auto',
            vertex: {module: modules[0], entryPoint: 'main'},
            fragment: {module: modules[1], entryPoint: 'main', targets: writes.map(id => id == null ? null : {format: 'rgba16float'})},
            primitive: {topology: 'triangle-list'},
          });
          const error = await device.popErrorScope();
          errors.push(error?.message ?? null);
        } catch (error) { errors.push(error.message); }
      }
      device.destroy();
      return {errors, adapter: [info.vendor, info.architecture, info.description].filter(Boolean).join(' / ')};
    }, entries.map(({vertex, fragment, writes}) => ({vertex: vertex.wgsl, fragment: fragment.wgsl, writes})));
    return {...summary, browser: await browser.version()};
  } finally {
    await browser.close();
  }
}

function makeReport({browser, adapter, blocked, probeFailure, probeBrowserFailure}) {
  const passed = programs.filter(({pass}) => pass).length;
  const status = programs.length && passed === programs.length && !probeFailure && !probeBrowserFailure ? 'PASS' : passed ? 'PARTIAL' : 'BLOCKED';
  const report = [
    `RESULT shader2-fs ${status} ${passed}/${programs.length} programs`, '',
    '扫描 ZIP 中的根目录和各维度入口。同名入口各算一行，`shaders/program/` 等 include 源文件不单独计数。',
    'PASS 表示 Java 预处理及翻译、shaderc、shaderxlat、Chrome WGSL 模块和 `rgba16float` 自动布局渲染管线均通过。',
    `验证环境 ${browser ?? 'Chrome 不可用'}${adapter ? ` (${adapter})` : ''}。`,
    ...(blocked ? [`Chrome 检查未完成。${blocked}`] : []),
    `Java、shaderc、shaderxlat 通过 ${programs.filter(({result}) => result).length}/${programs.length} 个程序。`,
    probeFailure ? `自写探针失败。${probeFailure}` : '自写 Node 探针通过，覆盖页面 UMD 与 Node 等价、缺失 varying、矩阵 varying、std140 偏移、资源绑定和 MRT 映射。',
    ...(probeBrowserFailure ? [`自写探针的 Chrome 检查未完成。${probeBrowserFailure}`] : []),
    '', '| 测试包 | 程序 | 结果 | 写入 | 读 colortex / depthtex / 其他 | Flip | 原因 |',
    '|---|---|---|---|---|---|---|',
  ];
  const list = values => values?.length ? values.map(value => value ?? 'N').join(',') : '—';
  for (const {pack, name, result, pass, error} of programs) {
    const reads = result ? [result.reads.colortex, result.reads.depthtex, result.reads.other].map(list).join(' / ') : '—';
    const writes = result?.layout.presentation ? '屏幕 (location 0)' : list(result?.writes);
    report.push(`| ${pack} | \`${name}\` | ${pass ? 'PASS' : 'FAIL'} | ${writes} | ${reads} | ${list(result?.flip)} | ${error ? escapeCell(error) : '—'} |`);
  }
  report.push('', '## 兼容性记录', '',
    '- MakeUp 的矩阵 varying 由编译器拆成逐列 `vecN`，片元阶段按列重组。MRT 目标注释从 Java 预处理器保留的活动注释读取，包含 include 中的原始注释。',
    '- `writes[k]` 对应 WebGPU 颜色附件的 location `k`。`final` 的 location 0 对应独立的最终颜色目标，所以不产生 colortex flip。',
    '- `PackFrame` 的未知名字保留声明类型。`sampler2D` 形式的 depthtex 需要浮点颜色纹理视图。比较采样器使用深度纹理。',
    '- 本轮验收覆盖编译与管线创建。',
    '', '## 下一步建议', '',
    '1. 从 `layout.packFrame` 生成页面侧绑定和写入，先补 MakeUp `shaders.properties` 的自定义 uniform，再接活动自定义纹理。',
    '2. 先接 Miniature `final`，用原创像素探针比较纹理方向、深度和投影，再接 MakeUp 的 prepare、deferred 和 composite 链验证逐 pass 的 MRT 与 flip。', '');
  return {report: report.join('\n'), status};
}

const temp = mkdtempSync(join(tmpdir(), 'gaius-shader2-fs-'));
const verification = {};
try {
  const tools = await loadTools(site);
  translateFixtures(temp, tools);
  let probe;
  try { probe = probeFullscreen(tools); }
  catch (error) { verification.probeFailure = error.stack; }
  const candidates = programs.filter(program => program.result);
  try {
    Object.assign(verification, await chromeValidate([...candidates.map(program => program.result), ...(probe ? [probe] : [])]));
  } catch (error) { verification.blocked = error.message; }
  for (const [index, program] of candidates.entries()) {
    const error = verification.blocked ?? (verification.errors ? verification.errors[index] : 'Chrome 没有返回验证结果');
    if (error) program.error = `其他：${error}`;
    else program.pass = true;
  }
  if (probe && (verification.errors?.[candidates.length] || verification.blocked)) {
    verification.probeBrowserFailure = verification.errors?.[candidates.length] ?? verification.blocked;
  }
  const {report, status} = makeReport(verification);
  mkdirSync(dirname(reportPath), {recursive: true});
  writeFileSync(reportPath, report);
  console.log(read(reportPath));
  console.log(reportPath);
  if (status !== 'PASS') process.exitCode = 1;
} finally {
  rmSync(temp, {recursive: true, force: true});
}
