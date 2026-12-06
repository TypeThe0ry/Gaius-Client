#!/usr/bin/env python3
"""matrix.py <out-root>: HotSpot (hs/) against Wasm (wa/) for every seed/order/kernel pair found; prints one row per pair."""
import glob, json, os, subprocess, sys, tempfile
root = sys.argv[1]
items = ["blocks(full state)", "blocks(type only)", "biomes", "heightmaps", "block_entities", "block_ticks", "fluid_ticks",
         "PostProcessing", "structures", "NBT key hash (any)", "sections states hash", "RAW nbt bytes (no light)",
         "CAN nbt text (no light)", "LIGHT"]
here = os.path.dirname(os.path.abspath(__file__))
rows = []
with tempfile.TemporaryDirectory(prefix="gaius-worldgen-cmp-") as tmpdir:
    for wa in sorted([f for f in glob.glob(root + "/wa/*-on.txt") + glob.glob(root + "/wa/*-off.txt") if "/log-" not in f]):
        base = os.path.basename(wa)[:-4]
        seed, order, kern = base.rsplit("-", 2)
        hs = root + "/hs/%s-%s.txt" % (seed, order)
        if not os.path.exists(hs):
            continue
        out = os.path.join(tmpdir, "cmp-%s.json" % base)
        subprocess.run([sys.executable, here + "/cmp.py", hs, wa, "--json", out], stdout=subprocess.DEVNULL, check=True)
        with open(out) as fh:
            d = json.load(fh)
        rows.append((seed, order, kern, d))
print("%-10s %-9s %-4s %6s %6s  %s" % ("seed", "order", "kern", "chunks", "vox", "chunks differing per item (non-zero only)"))
bad = 0
for seed, order, kern, d in rows:
    nz = {k: v for k, v in d["differs"].items() if v}
    bad += bool(nz)
    print("%-10s %-9s %-4s %6d %6d  %s" % (seed, order, kern, d["chunks"], d["voxelsStateDiff"], nz or "identical (all 14 items)"))
print("pairs=%d with differences=%d" % (len(rows), bad))
