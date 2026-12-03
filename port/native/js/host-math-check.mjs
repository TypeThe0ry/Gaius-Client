import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import vm from "node:vm";

const root = new URL("../../..", import.meta.url);
const workerUrl = new URL("port/web/kernels/kernel-worker.js", root);
const source = await readFile(workerUrl, "utf8");
const insertion = "  function memoryOf(exports, state) {";
assert.ok(source.includes(insertion), "kernel-worker.js buildImports location changed");
const scope = {performance: {now: () => 0, timeOrigin: 0}, postMessage() {}};
scope.self = scope;
vm.runInNewContext(source.replace(insertion, "  scope.buildImports = buildImports;\n\n" + insertion), scope);

const encUleb = value => {
  const bytes = [];
  do {
    let byte = value & 0x7f;
    value >>>= 7;
    if (value !== 0) byte |= 0x80;
    bytes.push(byte);
  } while (value !== 0);
  return bytes;
};
const encName = name => {
  const bytes = [...new TextEncoder().encode(name)];
  return [...encUleb(bytes.length), ...bytes];
};
const section = (id, payload) => [id, ...encUleb(payload.length), ...payload];
const types = [
  2,
  0x60, 1, 0x7c, 1, 0x7c,
  0x60, 2, 0x7c, 0x7c, 1, 0x7c,
];
const imported = [
  ["math_sin", 0], ["math_cos", 0], ["math_pow", 1], ["math_log", 0], ["math_log1p", 0], ["unexpected", 0],
];
const importSection = [
  imported.length,
  ...imported.flatMap(([name, type]) => [...encName("env"), ...encName(name), 0, type]),
];
const bytes = new Uint8Array([
  0, 0x61, 0x73, 0x6d, 1, 0, 0, 0,
  ...section(1, types),
  ...section(2, importSection),
]);
const module = new WebAssembly.Module(bytes);
const imports = scope.buildImports(module, null);
assert.deepEqual(WebAssembly.Module.imports(module).map(item => item.name), imported.map(([name]) => name));
assert.throws(() => imports.env.unexpected(), /unsupported import env\.unexpected/);

const scratch = new DataView(new ArrayBuffer(8));
function bits(value) {
  scratch.setFloat64(0, value, false);
  return scratch.getBigUint64(0, false);
}
function checkUnary(name, makeInput) {
  const actual = imports.env[name];
  const expected = Math[name.slice(5)];
  for (let i = 0; i < 100_000; i++) {
    const input = makeInput(i);
    assert.equal(bits(actual(input)), bits(expected(input)), `${name} input=${input}`);
  }
}
function checkBinary(name, makeInputs) {
  const actual = imports.env[name];
  const expected = Math[name.slice(5)];
  for (let i = 0; i < 100_000; i++) {
    const [a, b] = makeInputs(i);
    assert.equal(bits(actual(a, b)), bits(expected(a, b)), `${name} args=${a},${b}`);
  }
}
const unit = index => ((Math.imul(index + 1, 1_664_525) + 1_013_904_223) >>> 0) / 0x1_0000_0000;
checkUnary("math_sin", i => (unit(i) * 2 - 1) * 1_000_000);
checkUnary("math_cos", i => (unit(i + 17) * 2 - 1) * 1_000_000);
checkBinary("math_pow", i => [0.01 + unit(i) * 4, (unit(i + 31) * 2 - 1) * 10]);
checkUnary("math_log", i => 1e-250 * Math.pow(1e250, unit(i)));
checkUnary("math_log1p", i => unit(i) * 64);
console.log("HOST_MATH_IMPORTS_OK functions=5 calls_per_function=100000");
