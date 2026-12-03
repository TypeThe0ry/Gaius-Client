import assert from "node:assert/strict";
import {execFileSync, spawnSync} from "node:child_process";
import {existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from "node:fs";
import {homedir, tmpdir} from "node:os";
import {delimiter, join} from "node:path";
import {test} from "node:test";
import {fileURLToPath} from "node:url";
import {knownDigest, readDigestPolicy, readPrivateKnown, serializeDigestPolicy} from "./known-policy.mjs";

const root = fileURLToPath(new URL("../../../", import.meta.url));
const profile = "26.3";
const policyDir = join(root, "port/scripts/link-gap");
const privatePath = join(policyDir, `known-${profile}.json`);
const published = join(policyDir, `known-${profile}.sha256`);
const asm = join(process.env.GAIUS_MAVEN_REPOSITORY ?? join(homedir(), ".m2/repository"),
  "org/ow2/asm/asm/9.8/asm-9.8.jar");

function withTemp(callback) {
  const temp = mkdtempSync(join(tmpdir(), "gaius-known-policy-test-"));
  try { callback(temp); } finally { rmSync(temp, {recursive: true, force: true}); }
}

test("public approvals reproduce the reviewed private key set when available", () => {
  const policy = readDigestPolicy(published, profile);
  assert.ok(policy.scan.size > 0 && policy.usage.size >= policy.scan.size);
  if (!existsSync(privatePath)) return;
  const legacy = readPrivateKnown(privatePath, profile);
  assert.equal(serializeDigestPolicy(profile, legacy.keys()), readFileSync(published, "utf8"));
  assert.equal(policy.scan.size, legacy.size);
});

test("approval digests bind the profile, consumer and whole scanner diagnostic", () => withTemp((temp) => {
  const key = "teavm-unresolved-method fixture.Receiver.run()V (missing supertype fixture.Parent)";
  const prefix = key.split(" (")[0];
  const path = join(temp, "sample.sha256");
  const text = serializeDigestPolicy(profile, [key]);
  writeFileSync(path, text);
  const {scan, usage} = readDigestPolicy(path, profile);
  assert.equal(scan.size, 1);
  assert.ok(scan.has(knownDigest(profile, "scan", key)));
  assert.ok(!scan.has(knownDigest(profile, "scan", prefix)));
  assert.ok(usage.has(knownDigest(profile, "usage", prefix)));
  assert.ok(!usage.has(knownDigest(profile, "usage", prefix.replace("run", "other"))));
  assert.throws(() => readDigestPolicy(path, "26.2"), /expected/);
  writeFileSync(path, text + text.split("\n")[1] + "\n");
  assert.throws(() => readDigestPolicy(path, profile), /duplicate/);
}));

test("link-gap scanner gates synthetic bytecode with the public policy format", () => withTemp((temp) => {
  const out = join(temp, "classes");
  const overlay = join(temp, "overlay");
  mkdirSync(overlay);
  writeFileSync(join(temp, "Reference.java"), "class Reference { Object make() { return new Missing(); } } class Missing {}\n");
  execFileSync("javac", ["-d", out, join(temp, "Reference.java")]);
  execFileSync("jar", ["--create", "--file", join(overlay, `client-named-${profile}-gaius.jar`),
    "-C", out, "Reference.class"]);
  const pom = join(temp, "pom.xml");
  const policy = join(temp, "known.sha256");
  const report = join(temp, "report.json");
  writeFileSync(pom, "<project/>\n");
  function run(...known) {
    const result = spawnSync(process.execPath, [join(root, "port/scripts/minecraft-link-gap-smoke.mjs"),
      "--profile", profile, "--overlay-dir", overlay, "--pom", pom, "--no-runtime-classes",
      "--no-teavm-classlib", "--expect-zero", "--report", report, ...known], {encoding: "utf8"});
    assert.ifError(result.error);
    return result;
  }
  let result = run("--no-known");
  assert.equal(result.status, 1, result.stdout + result.stderr);
  const issues = Object.keys(JSON.parse(readFileSync(report, "utf8")).issues);
  assert.ok(issues.length > 0 && issues.every((key) => key.includes("Missing")));
  writeFileSync(policy, serializeDigestPolicy(profile, issues));
  result = run("--known", policy);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /new=0 resolved=0/);
  writeFileSync(policy, serializeDigestPolicy(profile, issues.slice(1)));
  result = run("--known", policy);
  assert.equal(result.status, 1, result.stdout + result.stderr);
  assert.match(result.stdout, /new=1/);
  rmSync(policy);
  result = run("--known", policy);
  assert.equal(result.status, 2, result.stdout + result.stderr);
}));

test("ExtRefs matches exact and annotated alias approvals across the two formats", () => withTemp((temp) => {
  const legacy = join(temp, "known.json");
  const policy = join(temp, "known.sha256");
  const keys = ["teavm-unresolved-method fixture.Alias.run()V (missing supertype fixture.Parent)",
    "teavm-missing-method fixture.Receiver.exact()V"];
  writeFileSync(legacy, JSON.stringify({format: "gaius-link-gap-known/1", profile,
    groups: [{reason: "Fixture approval", issues: keys}]}));
  writeFileSync(policy, serializeDigestPolicy(profile, keys));
  const source = join(temp, "KnownPolicyProbe.java");
  writeFileSync(source, `
import java.io.IOException;
import java.nio.file.Path;
import java.util.Set;

class KnownPolicyProbe {
    public static void main(String[] args) throws IOException {
        for (int i = 0; i < 2; i++) {
            var known = ExtRefs.KnownIssues.load(Path.of(args[i]), args[2]);
            require(known.contains("missing-method", "M fixture.Receiver.exact()V", Set.of()));
            require(known.contains("missing-method", "M fixture.Receiver.run()V", Set.of("M fixture.Alias.run()V")));
            require(!known.contains("missing-method", "M fixture.Receiver.run()V", Set.of()));
            require(!known.contains("missing-method", "M fixture.Receiver.extra()V", Set.of("M fixture.Alias.extra()V")));
        }
        try {
            ExtRefs.KnownIssues.load(Path.of(args[1]), "26.2");
            throw new AssertionError("accepted a mismatched profile");
        } catch (IOException expected) { }
    }
    static void require(boolean condition) {
        if (!condition) throw new AssertionError("unexpected approval decision");
    }
}
`);
  execFileSync("javac", ["-cp", asm, "-d", temp, join(root, "port/tools/extrefs/ExtRefs.java"), source]);
  execFileSync("java", ["-cp", [temp, asm].join(delimiter), "KnownPolicyProbe", legacy, policy, profile]);
}));
