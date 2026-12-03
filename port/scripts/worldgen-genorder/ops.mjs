#!/usr/bin/env node
// Same-order worldgen experiment (see GenOrder263.java): writes the op list both sides run.
//
//   node ops.mjs --centre <cx,cz> [--side 17] [--ring 1] --order rowmajor|spiral|reverse|shuffle:<n>
//        [--u-order same|rowmajor|spiral|shuffle:<n>] > ops.txt
//   node ops.mjs --from-ring <ring.json> [--centre cx,cz --side 17] > ops.txt
//
// The ops are "F x z" (decorate the chunk: ChunkStatus.FEATURES) for the square of side + 2 * ring chunks
// round the U square, in the chosen order, then "U x z" (ChunkStatus.FULL, dumped) for the side x side square
// in the --u-order. One blocking request at a time; FEATURES of a chunk writes into its 3x3, so the F order is
// the generation order; the U requests only light and promote chunks whose neighbours are already decorated.
// --from-ring turns the chunk-generation ring of a natural Worker run ({seq, x, z, phase, status} records of
// ChunkStatusTasks.generateFeatures / .full, recorded when the server was built with the debug flag) into ops:
// the F and U ops in the recorded order (an F where a chunk's FEATURES step began, a U where its FULL step began), restricted to the square when --centre is given.

import {readFileSync} from "node:fs";

function parseArgs(argv) {
  const o = {side: 17, ring: 1, order: "rowmajor", uOrder: "same", centre: null, fromRing: null};
  for (let i = 0; i < argv.length; i++) {
    const k = argv[i];
    if (k === "--centre") o.centre = argv[++i].split(",").map(Number);
    else if (k === "--side") o.side = Number(argv[++i]);
    else if (k === "--ring") o.ring = Number(argv[++i]);
    else if (k === "--order") o.order = argv[++i];
    else if (k === "--u-order") o.uOrder = argv[++i];
    else if (k === "--from-ring") o.fromRing = argv[++i];
    else throw new Error("unknown option " + k);
  }
  return o;
}

function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6D2B79F5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function square(cx, cz, half) {
  const out = [];
  for (let z = cz - half; z <= cz + half; z++) for (let x = cx - half; x <= cx + half; x++) out.push([x, z]);
  return out;
}

export function spiral(cx, cz, half) {
  const out = [[cx, cz]];
  let x = cx, z = cz;
  const total = (2 * half + 1) ** 2;
  let step = 1;
  const dirs = [[1, 0], [0, 1], [-1, 0], [0, -1]];
  let d = 0;
  while (out.length < total) {
    for (let rep = 0; rep < 2 && out.length < total; rep++) {
      for (let i = 0; i < step && out.length < total; i++) {
        x += dirs[d][0]; z += dirs[d][1];
        if (Math.abs(x - cx) <= half && Math.abs(z - cz) <= half) out.push([x, z]);
      }
      d = (d + 1) % 4;
    }
    step++;
    if (step > 4 * half + 8) break;
  }
  return out;
}

export function ordered(cx, cz, half, order) {
  const base = square(cx, cz, half);
  if (order === "rowmajor") return base;
  if (order === "reverse") return base.reverse();
  if (order === "spiral") return spiral(cx, cz, half);
  if (order.startsWith("shuffle:")) {
    const rand = mulberry32(Number(order.slice(8)) ^ 0x9e3779b9);
    for (let i = base.length - 1; i > 0; i--) {
      const j = Math.floor(rand() * (i + 1));
      [base[i], base[j]] = [base[j], base[i]];
    }
    return base;
  }
  throw new Error("unknown order " + order);
}

export function buildOps(o) {
  const lines = [];
  if (o.fromRing) {
    const ring = JSON.parse(readFileSync(o.fromRing, "utf8"));
    const records = Array.isArray(ring) ? ring : ring.chunkGenerationOrder || ring.ring || [];
    const half = Math.floor(o.side / 2);
    const inU = (x, z) => o.centre ? Math.abs(x - o.centre[0]) <= half && Math.abs(z - o.centre[1]) <= half : true;
    const inF = (x, z) => o.centre ? Math.abs(x - o.centre[0]) <= half + o.ring && Math.abs(z - o.centre[1]) <= half + o.ring : true;
    const seenF = new Set(), seenU = new Set();
    // the recorded order itself: an F op where a chunk's FEATURES step began, a U op where its FULL step began
    for (const r of records) {
      if (r.phase !== "begin") continue;
      const key = r.x + "," + r.z;
      if ((r.status === "minecraft:features" || r.status === "features") && !seenF.has(key) && inF(r.x, r.z)) {
        seenF.add(key); lines.push(`F ${r.x} ${r.z}`);
      } else if ((r.status === "minecraft:full" || r.status === "full") && !seenU.has(key) && inU(r.x, r.z)) {
        seenU.add(key); lines.push(`U ${r.x} ${r.z}`);
      }
    }
    return lines.join("\n") + "\n";
  }
  const [cx, cz] = o.centre;
  const half = Math.floor(o.side / 2);
  const f = ordered(cx, cz, half + o.ring, o.order);
  const uOrder = o.uOrder === "same" ? o.order : o.uOrder;
  const u = ordered(cx, cz, half, uOrder);
  for (const [x, z] of f) lines.push(`F ${x} ${z}`);
  for (const [x, z] of u) lines.push(`U ${x} ${z}`);
  return lines.join("\n") + "\n";
}

if (import.meta.url === `file://${process.argv[1]}`) {
  process.stdout.write(buildOps(parseArgs(process.argv.slice(2))));
}
