import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {dirname, join} from "node:path";
import {test} from "node:test";
import {fileURLToPath} from "node:url";
import {coversProfile, readTargetSkips, targetSkipPath} from "../patchkit/patchkit.mjs";

const root = fileURLToPath(new URL("../../..", import.meta.url));
const gate = "port/scripts/check-build-log-skips.mjs";

function publicGate(rootCopy, target) {
  for (const dir of ["port/tools/src/main/java", "port/mc/shared/canonical",
    "port/mc/shared/renderpearl-1", "port/mc/shared/legacy-12111"]) {
    mkdirSync(join(rootCopy, dir), {recursive: true});
  }
  for (const file of [gate, "port/scripts/verification-profiles.mjs", "port/tools/patchkit/patchkit.mjs",
    "port/tools/patchkit/target-lock.mjs", "port/tools/sourcesets/sourcesets.mjs",
    "port/mc/shared/sourcesets.json", "port/versions/1.21.11.json", "port/versions/26.2.json",
    "port/versions/26.3.json", `port/tools/target-skips/${target}.policy`]) {
    const destination = join(rootCopy, file);
    mkdirSync(dirname(destination), {recursive: true});
    copyFileSync(join(root, file), destination);
  }
  return join(rootCopy, gate);
}

for (const target of ["js", "wasmgc"]) {
  const policy = readTargetSkips(target, root, `port/tools/target-skips/${target}.policy`);
  test(`${target} public policy preserves the private machine columns if available`, () => {
    const privateFile = join(root, `port/tools/target-skips/${target}.txt`);
    if (!existsSync(privateFile)) return;
    const legacy = readFileSync(privateFile, "utf8").split(/\r?\n/)
      .map((line) => line.replace(/#.*$/, "").trim()).filter(Boolean)
      .map((line) => line.split("|").slice(0, 2).map((field) => field.trim()));
    assert.deepEqual([...policy].map(([id, row]) => [id, row.profiles]), legacy);
  });
  for (const profile of ["1.21.11", "26.2", "26.3"]) {
    test(`${profile}/${target} G4 requires exactly the approved skips`, () => {
      const ids = [...policy].filter(([, row]) => coversProfile(row.profiles, profile)).map(([id]) => id);
      assert.ok(ids.length > 0);
      const temp = mkdtempSync(join(tmpdir(), "gaius-skip-policy-"));
      try {
        const log = join(temp, "build.log");
        const publicScript = publicGate(temp, target);
        function check(entries, script = publicScript) {
          writeFileSync(log, [...entries.map((id) => `PATCH_TARGET_SKIPPED ${id} target=${target}`),
            `PATCH_SUMMARY applied=0 dropped=0 bringupSkipped=0 targetSkipped=${entries.length}`, ""].join("\n"));
          const run = spawnSync(process.execPath, [script, "--profile", profile, "--target", target, log], {encoding: "utf8"});
          assert.ifError(run.error);
          return run;
        }
        const good = check(ids);
        assert.equal(good.status, 0, good.stdout + good.stderr);
        const local = check(ids, join(root, gate));
        assert.equal(local.status, 0, local.stdout + local.stderr);
        assert.equal(local.stdout, good.stdout);
        const extra = check([...ids, "Fixture.unknown"]);
        assert.equal(extra.status, 1, extra.stdout + extra.stderr);
        assert.match(extra.stdout, /Fixture\.unknown was skipped/);
        const missing = check(ids.slice(1));
        assert.equal(missing.status, 1, missing.stdout + missing.stderr);
        assert.match(missing.stdout, /build did not skip it/);
        const duplicate = check([...ids, ids[0]]);
        assert.equal(duplicate.status, 1, duplicate.stdout + duplicate.stderr);
        assert.match(duplicate.stdout, /was skipped for \S+ 2 times/);
      } finally {
        rmSync(temp, {recursive: true, force: true});
      }
    });
  }
}


test("the private list is authoritative while the public checkout uses sanitized policy", () => {
  const temp = mkdtempSync(join(tmpdir(), "gaius-skip-policy-"));
  try {
    const path = join(temp, "port/tools/target-skips");
    mkdirSync(path, {recursive: true});
    writeFileSync(join(path, "js.policy"), "Fixture.patch | * | Public rationale\n");
    assert.equal(readTargetSkips("js", temp).get("Fixture.patch").reason, "Public rationale");
    writeFileSync(join(path, "js.txt"), "Fixture.patch | * | Private rationale\n");
    assert.match(targetSkipPath("js", temp), /js\.txt$/);
    assert.equal(readTargetSkips("js", temp).get("Fixture.patch").reason, "Private rationale");
    writeFileSync(join(path, "js.txt"), "Fixture.patch | * |\n");
    assert.throws(() => readTargetSkips("js", temp), /js\.txt.*must be/);
  } finally {
    rmSync(temp, {recursive: true, force: true});
  }
});
