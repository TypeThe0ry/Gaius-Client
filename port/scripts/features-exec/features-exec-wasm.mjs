#!/usr/bin/env node

import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {spawnSync} from "node:child_process";

const EXPECTED_GFIR_SHA256 = "4925c953056aa02e10642d94ed0bd9a6286f0d59d310dcbd304e3c64c45b1117";
const MAX_FRAME_BYTES = 64 * 1024 * 1024;
const options = parseArgs(process.argv.slice(2));
const image = readFileSync(options.gfir);
const imageSha256 = createHash("sha256").update(image).digest("hex");
assert.equal(imageSha256, EXPECTED_GFIR_SHA256, "GFIR differs from the canonical 26.3 fixture");

if (options.printSkip) {
    const skipBin = process.env.GAIUS_FEATURES_SKIP_BIN;
    assert.ok(skipBin, "GAIUS_FEATURES_SKIP_BIN is required for --print-skip");
    const result = spawnSync(skipBin, ["--gfir", options.gfir, "--print-skip"], {
        encoding: "utf8",
        env: process.env,
    });
    if (result.error) throw result.error;
    if (result.status !== 0) throw new Error("skip-list command failed (" + result.status + "): " + result.stderr);
    process.stdout.write(result.stdout);
    process.stderr.write("FEATURES_SKIP source=native-image-metadata gfirSha256=" + imageSha256 + "\n");
    process.exit(0);
}

assert.ok(!options.trace, "Wasm adapter does not emit native trace files; run with RUN_CMP=0");
const wasmPath = process.env.GAIUS_FEATURES_WASM;
assert.ok(wasmPath, "GAIUS_FEATURES_WASM must name the FEATURES WebAssembly module");
const wasmBytes = readFileSync(wasmPath);
const wasmModule = await WebAssembly.compile(wasmBytes);
assert.equal(WebAssembly.Module.imports(wasmModule).length, 0, "FEATURES Wasm must have no imports");
const instance = await WebAssembly.instantiate(wasmModule, {});
const {memory, alloc, dealloc, release, run_load_features: runLoadFeatures, run_features: runFeatures} =
    instance.exports;
assert.ok(memory instanceof WebAssembly.Memory, "FEATURES Wasm must export memory");
assert.equal(typeof runLoadFeatures, "function", "FEATURES Wasm must export run_load_features");
assert.equal(typeof runFeatures, "function", "FEATURES Wasm must export run_features");

let nextJobId = 1;
const imageHash = fnv1a64(image);
const loaded = callKernel(0x0406, generatorReference(image, true, imageHash));
assert.equal(loaded.status, 0, "FEATURES image load failed: " + loaded.message);
assert.ok(loaded.payload.length >= 24, "FEATURES image-load reply is truncated");
console.error(
    "FEATURES_WASM_READY wasmSha256=" + createHash("sha256").update(wasmBytes).digest("hex")
        + " gfirSha256=" + imageSha256,
);

let jobs = 0;
let declined = 0;
let pending = Buffer.alloc(0);
for await (const chunk of process.stdin) {
    pending = pending.length ? Buffer.concat([pending, chunk]) : chunk;
    while (pending.length >= 4) {
        const frameLength = pending.readUInt32LE(0);
        if (frameLength > MAX_FRAME_BYTES) throw new Error("frame exceeds limit: " + frameLength);
        if (pending.length < 4 + frameLength) break;
        const frame = pending.subarray(4, 4 + frameLength);
        pending = pending.subarray(4 + frameLength);
        const mode = options.mode === "partial" ? 1 : 0;
        const payload = Buffer.concat([
            generatorReference(image, false, imageHash),
            Buffer.from([mode, 0, 0, 0]),
            u32(frame.length),
            frame,
        ]);
        const outcome = callKernel(0x0407, payload);
        jobs++;
        let diff = Buffer.alloc(0);
        if (outcome.status === 0) {
            diff = outcome.payload;
            assert.ok(diff.length >= 4 && diff.toString("ascii", 0, 4) === "FDF1",
                "run_features returned a non-FDF1 payload");
        } else {
            declined++;
            console.error("FEATURES_WASM decline: " + outcome.message);
        }
        await writeStdout(Buffer.concat([u32(diff.length), diff]));
    }
}
if (pending.length !== 0) throw new Error("truncated input stream (" + pending.length + " trailing bytes)");
console.error("FEATURES_EXEC_WASM jobs=" + jobs + " declined=" + declined + " mode=" + options.mode);

function callKernel(kind, payload) {
    const id = nextJobId;
    nextJobId = (nextJobId + 1) >>> 0;
    const job = jobFrame(kind, id, payload);
    const input = alloc(job.length) >>> 0;
    assert.notEqual(input, 0, "Wasm input allocation failed");
    let descriptor = 0;
    try {
        new Uint8Array(memory.buffer, input, job.length).set(job);
        descriptor = (kind === 0x0406 ? runLoadFeatures : runFeatures)(input, job.length) >>> 0;
        assert.notEqual(descriptor, 0, "Wasm job returned a null descriptor");
        const view = new DataView(memory.buffer, descriptor, 16);
        const status = view.getUint32(0, true);
        const resultPointer = view.getUint32(4, true);
        const resultLength = view.getUint32(8, true);
        assert.ok(resultPointer <= memory.buffer.byteLength, "Wasm result pointer exceeds memory");
        assert.ok(resultLength <= memory.buffer.byteLength - resultPointer, "Wasm result exceeds memory");
        const result = Buffer.from(new Uint8Array(memory.buffer, resultPointer, resultLength));
        if (status !== 0) {
            return {status, payload: Buffer.alloc(0), message: result.toString("utf8")};
        }
        assert.ok(result.length >= 16, "Wasm result header is truncated");
        assert.equal(result.toString("ascii", 0, 4), "GKRS", "bad Wasm result magic");
        assert.equal(result.readUInt16LE(4), 1, "unsupported Wasm ABI version");
        assert.equal(result.readUInt16LE(6), status, "descriptor/result status differs");
        assert.equal(result.readUInt32LE(8), id, "Wasm result job id differs");
        const length = result.readUInt32LE(12);
        assert.equal(length, result.length - 16, "Wasm result payload length differs");
        const body = result.subarray(16);
        return {status, payload: body, message: status === 0 ? "" : body.toString("utf8")};
    } finally {
        if (descriptor !== 0) release(descriptor);
        dealloc(input, job.length);
    }
}

function parseArgs(args) {
    const result = {gfir: "", mode: "partial", trace: "", printSkip: false};
    while (args.length) {
        const arg = args.shift();
        if (arg === "--gfir") result.gfir = required(args, arg);
        else if (arg === "--mode") result.mode = required(args, arg);
        else if (arg === "--trace") result.trace = required(args, arg);
        else if (arg === "--print-skip") result.printSkip = true;
        else throw new Error("unsupported argument " + arg);
    }
    assert.ok(result.gfir, "--gfir is required");
    assert.ok(result.mode === "partial" || result.mode === "strict", "unknown mode " + result.mode);
    return result;
}

function required(args, flag) {
    const value = args.shift();
    assert.ok(value, flag + " needs a value");
    return value;
}

function generatorReference(bytes, inline, contentHash) {
    const paddedLength = inline ? (bytes.length + 7) & ~7 : 0;
    const output = Buffer.alloc(24 + paddedLength);
    output.writeUInt32LE(1, 0);
    output.writeUInt32LE(inline ? 1 : 0, 4);
    output.writeBigUInt64LE(contentHash, 8);
    output.writeUInt32LE(inline ? bytes.length : 0, 16);
    output.writeUInt32LE(0, 20);
    if (inline) bytes.copy(output, 24);
    return output;
}

function jobFrame(kind, id, payload) {
    const output = Buffer.alloc(16 + payload.length);
    output.write("GKJB", 0, "ascii");
    output.writeUInt16LE(1, 4);
    output.writeUInt16LE(kind, 6);
    output.writeUInt32LE(id, 8);
    output.writeUInt32LE(payload.length, 12);
    payload.copy(output, 16);
    return output;
}

function fnv1a64(bytes) {
    let value = 0xcbf29ce484222325n;
    for (const byte of bytes) {
        value ^= BigInt(byte);
        value = BigInt.asUintN(64, value * 0x100000001b3n);
    }
    return value;
}

function u32(value) {
    const output = Buffer.alloc(4);
    output.writeUInt32LE(value >>> 0);
    return output;
}

function writeStdout(bytes) {
    return new Promise((resolve, reject) => {
        process.stdout.write(bytes, (error) => error ? reject(error) : resolve());
    });
}
