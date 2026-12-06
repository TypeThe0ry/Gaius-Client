import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import vm from "node:vm";

const read = (file) => readFileSync(new URL(file, import.meta.url), "utf8");
const client = read("../src/main/java/dev/gaius/browser/BrowserSingleplayerClient.java");
const bootstrap = read("../web/singleplayer/server-worker-bootstrap.js");
const start = client.indexOf("const frontierRaw =");
const blockStart = client.indexOf("if (Number.isInteger(frontierSlots)", start);
const end = client.indexOf("\n                }\n", blockStart) + "\n                }\n".length;
assert.ok(start >= 0 && end > start);
const postConfig = new vm.Script(client.slice(start, end));

async function run(query, started = false) {
  const context = vm.createContext({URL, postMessage() {}, location: {href: "https://example.test/server.js"}});
  vm.runInContext(bootstrap, context);
  assert.equal(context.__gaiusFrontierSlots, undefined);
  if (started) vm.runInContext("startAccepted = true", context);
  const messages = [];
  postConfig.runInNewContext({diagnosticUrl: new URL(`https://example.test/${query}`),
    worker: {postMessage: (message) => messages.push(structuredClone(message))}});
  for (const message of messages) await context.onmessage({data: message});
  return {messages, slots: context.__gaiusFrontierSlots};
}

test("page enables the Worker via diagnostic-config without any Worker URL flag", async () => {
  assert.deepEqual(await run("?gaiusFrontier=12"), {
    messages: [{type: "diagnostic-config", gaiusFrontier: 12}], slots: 12,
  });
  assert.equal((await run("?gaiusFrontier=5")).slots, 5);
  assert.equal((await run("?gaiusFrontier=32")).slots, 32);
  assert.equal((await run("?gaiusFrontier=12", true)).slots, undefined);
  assert.deepEqual(await run("?gaiusFrontier=0"), {
    messages: [{type: "diagnostic-config", gaiusFrontier: 0}], slots: 0,
  });
});

test("default (20 slots) and invalid values send nothing", async () => {
  for (const value of ["", "1", "4", "33", "7.5", "Infinity", "abc"]) {
    assert.deepEqual(await run(`?gaiusFrontier=${value}`), {messages: [], slots: undefined});
  }
  assert.deepEqual(await run(""), {messages: [], slots: undefined});
  const context = vm.createContext({URL, postMessage() {}, location: {href: "https://example.test/server.js?gaiusFrontier=12"}});
  vm.runInContext(bootstrap, context);
  for (const value of ["12", 4, 33, 12.1]) {
    await context.onmessage({data: {type: "diagnostic-config", gaiusFrontier: value}});
    assert.equal(context.__gaiusFrontierSlots, undefined);
  }
});
