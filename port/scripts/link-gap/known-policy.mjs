import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {pathToFileURL} from "node:url";

const header = (profile) => `gaius-link-gap-known-sha256/1 ${profile}`;

export function knownDigest(profile, scope, key) {
  return createHash("sha256").update(`${header(profile)}\0${scope}\0${key}`, "utf8").digest("hex");
}

export function readPrivateKnown(path, profile) {
  const list = JSON.parse(readFileSync(path, "utf8"));
  if (list.format !== "gaius-link-gap-known/1" || list.profile !== profile || !Array.isArray(list.groups)) {
    throw new Error(`${path}: expected a private known-issue list for ${profile}`);
  }
  const reasons = new Map();
  for (const group of list.groups) {
    if (typeof group.reason !== "string" || !group.reason.trim() || !Array.isArray(group.issues)) {
      throw new Error(`${path}: every group needs a reason and an issue array`);
    }
    for (const key of group.issues) {
      if (typeof key !== "string" || !key.trim() || reasons.has(key)) {
        throw new Error(`${path}: invalid or duplicate issue key`);
      }
      reasons.set(key, group.reason);
    }
  }
  return reasons;
}

export function readDigestPolicy(path, profile) {
  const lines = readFileSync(path, "utf8").split(/\r\n|[\r\n]/);
  if (lines.at(-1) === "") lines.pop();
  const [firstLine, ...rows] = lines;
  if (firstLine !== header(profile)) throw new Error(`${path}: expected ${header(profile)}`);
  const entries = {scan: new Set(), usage: new Set()};
  for (const [index, row] of rows.entries()) {
    const match = /^(scan|usage) ([a-f0-9]{64})$/.exec(row);
    if (!match || entries[match[1]].has(match[2])) {
      throw new Error(`${path}:${index + 2}: invalid or duplicate approval digest`);
    }
    entries[match[1]].add(match[2]);
  }
  return entries;
}

export function serializeDigestPolicy(profile, keys) {
  const scan = new Set();
  const usage = new Set();
  for (const key of keys) {
    scan.add(knownDigest(profile, "scan", key));
    usage.add(knownDigest(profile, "usage", key));
    // ExtRefs historically accepts an exact key or the prefix before a scanner annotation.
    for (const annotation of key.matchAll(/ \(/g)) {
      usage.add(knownDigest(profile, "usage", key.slice(0, annotation.index)));
    }
  }
  return [header(profile), ...[...scan].sort().map((id) => `scan ${id}`),
    ...[...usage].sort().map((id) => `usage ${id}`), ""].join("\n");
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [profile, path, ...rest] = process.argv.slice(2);
  if (!/^\d+(?:\.\d+)+$/.test(profile ?? "") || !path || rest.length) {
    console.error("Usage: node known-policy.mjs <profile> <reviewed-private-json>");
    process.exitCode = 2;
  } else {
    try {
      process.stdout.write(serializeDigestPolicy(profile, readPrivateKnown(path, profile).keys()));
    } catch (error) {
      console.error(error.message);
      process.exitCode = 2;
    }
  }
}
