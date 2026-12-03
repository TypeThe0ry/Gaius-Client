#!/usr/bin/env python3
"""Compare two same-order dumps (jvm-run.sh / genorder.mjs output): python3 cmp.py A B [--json out] [--examples N]

Per chunk (matched by x,z) it compares: block states (global id mapped to the state's name, so the id->name
tables of the two runs are what is compared), block types (state name without properties), biomes (names),
heightmaps, the hashes of every saved NBT key, block entities / ticks / post-processing text, the saved
chunk NBT bytes without light (RAW: map order included), its canonical text (CAN) and the light (LIGHT, reported
separately). Prints a table of how many chunks differ per item and the commonest block transitions."""
import sys, re, json, collections, gzip, hashlib, os


def parse(path):
    chunks = {}
    table = {}
    cur = None
    summary = ""
    in_table = False
    with open(path) as f:
        for line in f:
            line = line.rstrip("\n")
            if in_table:
                if line == "ENDTABLE":
                    in_table = False
                elif line:
                    i, name = line.split("\t", 1)
                    table[int(i)] = name
                continue
            if line == "TABLE":
                in_table = True
                continue
            if line.startswith("SUMMARY "):
                summary = line[8:]
                continue
            if line.startswith("CHUNK "):
                _, x, z, status = line.split(" ", 3)
                cur = {"x": int(x), "z": int(z), "status": status, "K": {}, "S": {}, "TXT": {}, "HM": {}}
                chunks[(int(x), int(z))] = cur
            elif cur is None:
                continue
            elif line.startswith("VOX "):
                cur["VOX"] = line[4:]
            elif line.startswith("BN "):
                cur["BN"] = line[3:].split("|")
            elif line.startswith("BIO "):
                cur["BIO"] = line[4:]
            elif line.startswith("HM "):
                _, name, h, vals = line.split(" ", 3)
                cur["HM"][name] = (h, vals)
            elif line.startswith("K "):
                _, k, n, h = line.split(" ")
                cur["K"][k] = (n, h)
            elif line.startswith("TXT "):
                _, k, t = line.split(" ", 2)
                cur["TXT"][k] = t
            elif line.startswith("S "):
                p = line.split(" ")
                cur["S"][p[1]] = (p[3], p[5], p[7])
            elif line.startswith("KEYS "):
                _, sub, order = (line.split(" ", 2) + [""])[:3]
                cur.setdefault("KEYS", {})[sub] = order
            elif line.startswith("LIGHT "):
                cur["LIGHT"] = line[6:]
            elif line.startswith("CAN "):
                cur["CAN"] = line[4:]
            elif line.startswith("RAW "):
                cur["RAW"] = line[4:]
    return chunks, table, summary


def rle(s):
    out = []
    for tok in s.split(","):
        if not tok:
            continue
        a, b = tok.split("*")
        out.append((int(a), int(b)))
    return out


def expand(s, table):
    out = []
    for i, n in rle(s):
        out.extend([table.get(i, "?%d" % i)] * n)
    return out


def base(name):
    # "Block{minecraft:stone}[...]" -> "minecraft:stone"
    m = re.match(r"Block\{([^}]*)\}", name)
    return m.group(1) if m else name


def main():
    args = sys.argv[1:]
    a_path, b_path = args[0], args[1]
    jout = args[args.index("--json") + 1] if "--json" in args else None
    nex = int(args[args.index("--examples") + 1]) if "--examples" in args else 3
    raw_a_dir = args[args.index("--raw-a-dir") + 1] if "--raw-a-dir" in args else None
    raw_b_dir = args[args.index("--raw-b-dir") + 1] if "--raw-b-dir" in args else None
    if (raw_a_dir is None) != (raw_b_dir is None):
        raise SystemExit("--raw-a-dir and --raw-b-dir must be supplied together")
    A, ta, sa = parse(a_path)
    B, tb, sb = parse(b_path)
    keys = sorted(set(A) & set(B))
    only_a = sorted(set(A) - set(B))
    only_b = sorted(set(B) - set(A))
    items = ["blocks(full state)", "blocks(type only)", "biomes", "heightmaps", "block_entities", "block_ticks",
             "fluid_ticks", "PostProcessing", "structures", "NBT key hash (any)", "sections states hash",
             "RAW nbt bytes (no light)", "CAN nbt text (no light)", "LIGHT"]
    diff = {k: [] for k in items}
    trans = collections.Counter()
    typetrans = collections.Counter()
    nvox = 0
    nvox_state = 0
    nvox_type = 0
    per_chunk_vox = {}
    raw_checked = 0
    raw_issues = {}

    def raw_path(directory, key):
        return os.path.join(directory, "chunk_%d_%d.nbt.gz" % key)

    def load_raw(directory, key):
        path = raw_path(directory, key)
        with gzip.open(path, "rb") as stream:
            return stream.read()

    for key in keys:
        a, b = A[key], B[key]
        va = expand(a["VOX"], ta)
        vb = expand(b["VOX"], tb)
        nvox += len(va)
        dstate = 0
        dtype = 0
        if va != vb:
            diff["blocks(full state)"].append(key)
            for sa_, sb_ in zip(va, vb):
                if sa_ != sb_:
                    dstate += 1
                    trans[(sa_, sb_)] += 1
                    ba, bb = base(sa_), base(sb_)
                    if ba != bb:
                        dtype += 1
                        typetrans[(ba, bb)] += 1
            if dtype:
                diff["blocks(type only)"].append(key)
        nvox_state += dstate
        nvox_type += dtype
        per_chunk_vox[key] = (dstate, dtype)
        if [a["BN"][i] for i, _ in [(x, 0) for x in range(0)]] or True:
            ba_ = expand(a["BIO"], {i: n for i, n in enumerate(a["BN"])})
            bb_ = expand(b["BIO"], {i: n for i, n in enumerate(b["BN"])})
            if ba_ != bb_:
                diff["biomes"].append(key)
        if a["HM"] != b["HM"]:
            diff["heightmaps"].append(key)
        for tk, item in (("block_entities", "block_entities"), ("block_ticks", "block_ticks"),
                         ("fluid_ticks", "fluid_ticks"), ("PostProcessing", "PostProcessing")):
            if a["TXT"].get(tk) != b["TXT"].get(tk):
                diff[item].append(key)
        if a["K"].get("structures") != b["K"].get("structures"):
            diff["structures"].append(key)
        if a["K"] != b["K"]:
            diff["NBT key hash (any)"].append(key)
        sa_s = {y: v[0] for y, v in a["S"].items()}
        sb_s = {y: v[0] for y, v in b["S"].items()}
        if sa_s != sb_s:
            diff["sections states hash"].append(key)
        raw_mismatch = a.get("RAW") != b.get("RAW")
        if raw_mismatch:
            diff["RAW nbt bytes (no light)"].append(key)
            raw_issues[key] = {"record_a": a.get("RAW"), "record_b": b.get("RAW")}
        if raw_a_dir is not None:
            try:
                raw_a = load_raw(raw_a_dir, key)
                raw_b = load_raw(raw_b_dir, key)
            except (OSError, EOFError) as exc:
                raw_mismatch = True
                if key not in diff["RAW nbt bytes (no light)"]:
                    diff["RAW nbt bytes (no light)"].append(key)
                raw_issues[key] = {"error": str(exc)}
            else:
                raw_checked += 1
                for side, record, data in (("a", a.get("RAW"), raw_a), ("b", b.get("RAW"), raw_b)):
                    try:
                        length_text, digest = record.split(" ", 1)
                        valid = int(length_text) == len(data) and digest == hashlib.sha256(data).hexdigest()
                    except (AttributeError, ValueError):
                        valid = False
                    if not valid:
                        if not raw_mismatch:
                            diff["RAW nbt bytes (no light)"].append(key)
                        raw_mismatch = True
                        raw_issues.setdefault(key, {})[side + "_record"] = "length or SHA-256 mismatch"
                if raw_a != raw_b:
                    if not raw_mismatch:
                        diff["RAW nbt bytes (no light)"].append(key)
                    raw_mismatch = True
                    offset = next((index for index, (left, right) in enumerate(zip(raw_a, raw_b)) if left != right),
                                  min(len(raw_a), len(raw_b)))
                    raw_issues.setdefault(key, {}).update({
                        "offset": offset,
                        "length_a": len(raw_a),
                        "length_b": len(raw_b),
                    })
        if a.get("CAN") != b.get("CAN"):
            diff["CAN nbt text (no light)"].append(key)
        if a.get("LIGHT") != b.get("LIGHT"):
            diff["LIGHT"].append(key)
    n = len(keys)
    print("A=%s\nB=%s" % (a_path, b_path))
    print("summary A: %s\nsummary B: %s" % (sa, sb))
    print("chunks compared %d (only A %d, only B %d)" % (n, len(only_a), len(only_b)))
    for it in items:
        print("  %-28s differs in %4d / %d chunks" % (it, len(diff[it]), n))
    print("  voxels: %d total, %d differ in full state (%.4f%%), %d differ in block type (%.4f%%)" % (
        nvox, nvox_state, 100.0 * nvox_state / max(nvox, 1), nvox_type, 100.0 * nvox_type / max(nvox, 1)))
    if nvox_state:
        vs = sorted(per_chunk_vox.values(), key=lambda t: t[0])
        nz = [v[0] for v in vs if v[0]]
        print("  differing chunks: median %d, max %d voxels" % (nz[len(nz) // 2], nz[-1]))
    for title, c in (("top type transitions A->B", typetrans), ("top state-only transitions A->B", trans)):
        if c:
            print("  " + title)
            for (x, y), cnt in c.most_common(12):
                print("    %7d  %s -> %s" % (cnt, x if title.startswith("top type") else x[:60], y if title.startswith("top type") else y[:60]))
    for it in items:
        if diff[it] and nex:
            print("  e.g. %s: %s" % (it, " ".join("%d,%d" % k for k in diff[it][:nex])))
    if raw_a_dir is not None:
        print("  RAW_BYTES exact_buffer_checks=%d mismatches=%d" % (raw_checked, len(raw_issues)))
        for (x, z), issue in list(raw_issues.items())[:nex]:
            if "offset" in issue:
                print("  RAW_BYTES first-diff chunk=%d,%d offset=%d lengths=%d/%d" % (
                    x, z, issue["offset"], issue["length_a"], issue["length_b"]))
            elif "error" in issue:
                print("  RAW_BYTES missing-or-invalid chunk=%d,%d error=%s" % (x, z, issue["error"]))
            else:
                print("  RAW_BYTES record-mismatch chunk=%d,%d details=%s" % (x, z, issue))
    if jout:
        json.dump({"a": a_path, "b": b_path, "chunks": n, "differs": {k: len(v) for k, v in diff.items()},
                   "voxels": nvox, "voxelsStateDiff": nvox_state, "voxelsTypeDiff": nvox_type,
                   "chunkLists": {k: ["%d,%d" % c for c in v] for k, v in diff.items()},
                   "typeTransitions": [[x, y, c] for (x, y), c in typetrans.most_common(40)],
                   "summaryA": sa, "summaryB": sb, "rawByteChecks": raw_checked,
                   "rawByteMismatches": len(raw_issues),
                   "rawByteFirstDiffs": [{"chunk": "%d,%d" % key, **issue}
                                         for key, issue in raw_issues.items()]}, open(jout, "w"), indent=1)


if __name__ == "__main__":
    main()
