import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import vm from "node:vm";
import {MessageChannel} from "node:worker_threads";

const sources = ["worldgen-job.js", "worldgen-kernel.js"].map(name =>
  readFileSync(new URL("../web/kernels/" + name, import.meta.url), "utf8"));

for (const isolated of [false, true]) {
  test(`FEATURES transfers framed bytes and preserves source under isolation=${isolated}`, async () => {
    const {port1, port2} = new MessageChannel();
    try {
      const context = vm.createContext({ArrayBuffer, SharedArrayBuffer, DataView, Uint8Array, BigInt,
        URLSearchParams, queueMicrotask, crossOriginIsolated: isolated,
        __gaiusWorldgenKernelConfig: {host: "shared", featuresSupported: true, featuresEnabled: true},
        __gaiusChunkPriorityStats: {playerChunk: "0,0", direction: "0,1", playerX: 8, playerZ: 8, yaw: 0},
        GaiusKernelMirror: {enabled: () => true}});
      const records = [];
      context.__gaiusKernelClient = {
        available: () => true,
        setPrimer: () => true,
        submit(kind, payload, opts) {
          assert.equal(kind, "features");
          assert.ok(payload instanceof ArrayBuffer);
          const id = new DataView(payload).getUint32(8, true);
          records.push({opts, bytes: payload.byteLength});
          return new Promise((resolve, reject) => {
            port2.once("message", received => {
              try {
                const frame = new DataView(received);
                assert.equal(frame.getUint16(6, true), 0x0407);
                const body = 16 + Math.ceil((24 + frame.getUint32(32, true)) / 8) * 8;
                assert.equal(frame.getUint8(body), 0);
                assert.equal(frame.getUint32(body + 4, true), 4);
                assert.deepEqual([...new Uint8Array(received, body + 8)], [70, 83, 78, 49]);
                const reply = new ArrayBuffer(20);
                const view = new DataView(reply);
                view.setUint32(0, 0x53524b47, true);
                view.setUint16(4, 1, true);
                view.setUint32(8, id, true);
                view.setUint32(12, 4, true);
                new Uint8Array(reply, 16).set([70, 68, 70, 49]);
                resolve(reply);
              } catch (error) { reject(error); }
            });
            port1.postMessage(payload, [payload]);
            assert.equal(payload.byteLength, 0, "the encoded frame must be detached by transfer");
          });
        },
      };
      for (const source of sources) vm.runInContext(source, context);
      const facade = context.GaiusWorldgenKernel;
      assert.equal(facade.registerFeatures(17, new Uint8Array([3, 4])), true);
      const snapshot = new Uint8Array([70, 83, 78, 49]);
      for (const [x, z, distance, visible] of [[0, 2, 2, true], [5, 0, 5, false]]) {
        const result = await new Promise((resolve, reject) =>
          facade.submitFeatures(17, snapshot, 0, resolve, reject, x, z));
        assert.deepEqual([...new Uint8Array(result)], [70, 68, 70, 49]);
        const {opts} = records.at(-1);
        assert.equal(opts.kernel, "worldgen");
        assert.equal(opts.cx, x);
        assert.equal(opts.cz, z);
        assert.equal(opts.distance, distance);
        assert.equal(opts.visible, visible);
        assert.deepEqual([...snapshot], [70, 83, 78, 49]);
      }
      assert.equal(facade.pending(), 0);
      assert.equal(records.length, 2);
    } finally { port1.close(); port2.close(); }
  });
}
