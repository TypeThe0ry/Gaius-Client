import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";
import vm from "node:vm";
import {loadManifest, loadProfiles, reviewedTable, methodKey, sha256, serialize, enableTable}
    from "../tools/kernelmirror/kernelmirror.mjs";

const root = new URL("../../", import.meta.url).pathname;
const read = (path) => readFileSync(new URL("../" + path, import.meta.url), "utf8");
const json = (path) => JSON.parse(read(path));
const manifest = loadManifest(root + "port/native/kernel-mirror.toml");
const profiles = loadProfiles(root);
const profile = profiles.find((profile) => profile.id === "26.3");
const lockText = read("mc/profiles/26.3/kernel-mirror.lock");
const lock = JSON.parse(lockText);

test("26.3 FEATURES locks every exact mirror-of method and an approved generated table", () => {
    const kernel = manifest.kernels.find((kernel) => kernel.name === "features");
    assert.ok(kernel, "FEATURES mirror declaration must exist");
    assert.deepEqual(kernel.profiles, ["26.3"]);
    assert.deepEqual(kernel.dependencies, ["worldgen"]);
    const methods = manifest.methods.filter((method) => method.kernel === "features");
    assert.ok(methods.length > 0, "FEATURES cannot pass with an empty watch set");
    assert.ok(methods.every((method) => serialize(method.profiles) === serialize(["26.3"])));
    const owners = read("native/kernel-classes/features.txt").trim().split("\n");
    assert.deepEqual([...new Set(methods.map((method) => method.owner))].sort(), owners);
    const locked = lock.methods.filter((method) => method.kernel === "features");
    assert.deepEqual(locked.map(methodKey).sort(), methods.map(methodKey).sort());
    assert.ok(locked.every((method) => /^[a-f0-9]{64}$/u.test(method.targetHash)));
    assert.equal(profile.kernelMirror.lockSha256, sha256(lockText));
    assert.equal(profile.kernelMirror.enabled.features, true);
    assert.equal(reviewedTable(root, profile).kernels.features.enabled, true);
    assert.deepEqual(json("mc/profiles/26.3/kernel-semantics.json"), reviewedTable(root, profile));
});

test("runtime permits FEATURES only for the approved 26.3 table and both dependencies", () => {
    const context = vm.createContext({});
    vm.runInContext(read("web/kernels/kernel-mirror.js"), context);
    const mirror = context.GaiusKernelMirror;
    for (const item of profiles) {
        const table = json(`mc/profiles/${item.id}/kernel-semantics.json`);
        mirror.bind(table, item.id);
        assert.equal(mirror.enabled("features"), item.id === "26.3");
        for (const kind of ["features", "load_features"])
            assert.equal(mirror.allowed(kind, "worldgen"), item.id === "26.3");
        if (item.id !== "26.3") {
            assert.equal(Object.hasOwn(table.kernels, "features"), false);
            assert.equal(json(`mc/profiles/${item.id}/kernel-mirror.lock`).methods
                .some((method) => method.kernel === "features"), false);
        }
    }
    const table = json("mc/profiles/26.3/kernel-semantics.json");
    mirror.bind(table, "26.3");
    assert.equal(mirror.allowed("features", "worldgen", "26.2"), false);
    table.kernels.features.enabled = false;
    assert.equal(mirror.allowed("features", "worldgen"), false);
    assert.equal(mirror.allowed("load_features", "worldgen"), false);
    assert.equal(mirror.allowed("terrain", "worldgen"), true);
    table.kernels.features.enabled = true;
    table.kernels.worldgen.enabled = false;
    assert.equal(mirror.allowed("features", "worldgen"), false);
});

test("missing or changed FEATURES methods refuse FEATURES without disabling existing families", () => {
    const index = lock.methods.findIndex((method) => method.kernel === "features");
    assert.ok(index >= 0, "FEATURES lock cannot silently omit the family");
    for (const methods of [lock.methods.filter((_, item) => item !== index),
        lock.methods.map((method, item) => item === index ? {...method, targetHash: "0".repeat(64)} : method)]) {
        const table = enableTable(profile, manifest, lockText, {...lock, methods});
        assert.equal(table.kernels.features.enabled, false);
        assert.equal(table.kernels.worldgen.enabled, true);
        assert.equal(table.kernels.noise.enabled, true);
    }
    const withoutWorldgen = {...profile, kernelMirror: {...profile.kernelMirror,
        enabled: {...profile.kernelMirror.enabled, worldgen: false}}};
    const table = enableTable(withoutWorldgen, manifest, lockText, lock);
    assert.equal(table.kernels.features.enabled, false);
    assert.ok(table.kernels.features.reasons.includes("DEPENDENCY:worldgen"));
});

test("raw FEATURES load and execution refuse a missing approval before mutation or transport", async () => {
    const context = vm.createContext({ArrayBuffer, Uint8Array, DataView, WebAssembly,
        GaiusKernelMirror: {enabled: (name) => name === "worldgen"}});
    vm.runInContext(read("web/kernels/worldgen-job.js"), context);
    const codec = context.GaiusWorldgenJob;
    const generator = codec.generator(1, new Uint8Array([1, 2]));
    const before = generator.inlineLeft;
    let dispatched = 0;
    const pool = {submit() { dispatched++; assert.fail("unapproved FEATURES dispatched"); }};
    await assert.rejects(codec.loadFeatures(pool, generator), (error) => error.code === "needs-vanilla");
    await assert.rejects(codec.features(pool, generator, new Uint8Array([1]), 0),
        (error) => error.code === "needs-vanilla");
    assert.equal(dispatched, 0);
    assert.equal(generator.inlineLeft, before);
});
