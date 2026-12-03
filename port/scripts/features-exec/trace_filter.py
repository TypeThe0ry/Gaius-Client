#!/usr/bin/env python3
"""Drops the empty structure segments of a fake-kernel trace: python3 trace_filter.py in out

FeaturesDecorate263 opens a segment `F <step> 1000+n structure ...` for every structure of a step even when the chunk has
no start there; the Rust kernel never places structures (such a chunk is declined before), so those segments are
removed from the Java trace. A structure segment that did draw or write is kept and will show up in the diff."""
import sys

keep = True
with open(sys.argv[1]) as src, open(sys.argv[2], "w") as dst:
    for line in src:
        if line.startswith("F "):
            p = line.split(" ")
            empty = p[3] == "structure" and p[4] == "0" and p[6] == "0"
            keep = not empty
        elif line.startswith("CHUNK "):
            keep = True
        if keep:
            dst.write(line)
