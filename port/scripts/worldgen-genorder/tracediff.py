#!/usr/bin/env python3
"""Trace diff of the FEATURES suffix: python3 tracediff.py A B [--context N]

A and B are traces written by FeaturesTrace263 (gaius.features.trace) or by a kernel that records the same format:
  CHUNK x z
  F <step> <featureIndex> <placedFeature> <rngDraws> <rngChainHash> <writes> <writeChainHash>
  R <bits> <value>            (only for chunks listed in gaius.features.trace.full)
  W <x> <y> <z> <stateId> <flags>
  A <x> <y> <z>              (placement-only application; F counts/hashes applications)
Per chunk the F segments are aligned by position. Reported per diverging chunk: the first segment whose (step, index,
draws, hash, writes, hash) differ, and, when both traces carry the single events of that segment, the first differing
event with the N events before it. Exit status 1 when any chunk diverges."""
import sys


def parse(path):
    chunks = {}
    cur = None
    seg = None
    with open(path) as f:
        for lineno, line in enumerate(f, 1):
            line = line.rstrip("\n")
            if line.startswith("CHUNK "):
                _, x, z = line.split(" ")
                key = (int(x), int(z))
                if key in chunks:
                    raise ValueError("%s:%d: duplicate chunk %s" % (path, lineno, key))
                cur = chunks[key] = []
                seg = None
            elif line.startswith("F "):
                if cur is None:
                    raise ValueError("%s:%d: feature before CHUNK" % (path, lineno))
                p = line.split(" ")
                seg = {"step": int(p[1]), "idx": int(p[2]), "name": p[3], "rng": (int(p[4]), p[5]), "wr": (int(p[6]), p[7]), "ev": []}
                cur.append(seg)
            elif line[:2] in ("R ", "W ", "A ") and seg is not None:
                seg["ev"].append(line)
    return chunks


def main():
    args = sys.argv[1:]
    ctx = int(args[args.index("--context") + 1]) if "--context" in args else 5
    A = parse(args[0])
    B = parse(args[1])
    # job order of the run (first appearance in A): the earliest diverging job is the root cause, later ones may only be
    # victims of its different world (their snapshots contain its results)
    keys = [k for k in A if k in B]
    bad = 0
    for key in keys:
        a, b = A[key], B[key]
        first = None
        for i in range(min(len(a), len(b))):
            sa, sb = a[i], b[i]
            if (sa["step"], sa["idx"], sa["name"], sa["rng"], sa["wr"], sa["ev"]) != (sb["step"], sb["idx"], sb["name"], sb["rng"], sb["wr"], sb["ev"]):
                first = i
                break
        if first is None and len(a) != len(b):
            first = min(len(a), len(b))
        if first is None:
            continue
        bad += 1
        print("%schunk %d,%d: first diverging feature segment #%d of %d/%d" % ("ROOT CAUSE (earliest diverging job) " if bad == 1 else "downstream ", key[0], key[1], first, len(a), len(b)))
        for tag, s in (("A", a[first] if first < len(a) else None), ("B", b[first] if first < len(b) else None)):
            if s is None:
                print("  %s: (segments end)" % tag)
            else:
                print("  %s: step %d index %d %s rng=%d/%s writes=%d/%s" % (tag, s["step"], s["idx"], s["name"], s["rng"][0], s["rng"][1], s["wr"][0], s["wr"][1]))
        if first < len(a) and first < len(b) and (a[first]["ev"] or b[first]["ev"]):
            ea, eb = a[first]["ev"], b[first]["ev"]
            for j in range(min(len(ea), len(eb))):
                if ea[j] != eb[j]:
                    print("  first differing event #%d: A=%s B=%s" % (j, ea[j], eb[j]))
                    for k in range(max(0, j - ctx), j):
                        print("    before: " + ea[k])
                    break
            else:
                print("  events equal up to %d (lengths %d/%d)" % (min(len(ea), len(eb)), len(ea), len(eb)))
    print("TRACEDIFF chunks=%d diverging=%d onlyA=%d onlyB=%d" % (len(keys), bad, len(set(A) - set(B)), len(set(B) - set(A))))
    sys.exit(1 if bad or set(A) != set(B) or not keys else 0)


if __name__ == "__main__":
    main()
