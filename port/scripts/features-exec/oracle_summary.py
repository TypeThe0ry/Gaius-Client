#!/usr/bin/env python3
"""Summarize and fail closed on a features oracle run."""
import json
import os
import re
import sys

if len(sys.argv) < 2:
    print("usage: oracle_summary.py <out dir> <seed:x0,z0,w,d>...", file=sys.stderr)
    sys.exit(2)
out = sys.argv[1]
pairs = sys.argv[2:]
if not pairs:
    print("ORACLE_GATE_FAIL: no jobs requested", file=sys.stderr)
    sys.exit(1)
run_cmp = os.environ.get("RUN_CMP", "1") == "1"
run_e2e = os.environ.get("RUN_E2E", "1") == "1"
skip_hs = os.environ.get("SKIP_HS", "0") == "1"
allow_mismatch = os.environ.get("ORACLE_ALLOW_MISMATCH", "0") == "1"
if not run_cmp and not run_e2e:
    print("ORACLE_GATE_FAIL: both cmp and e2e are disabled", file=sys.stderr)
    sys.exit(1)

tot = {
    "jobs": 0,
    "identical": 0,
    "mismatches": 0,
    "declined": 0,
    "errors": 0,
    "chunks": 0,
    "voxels": 0,
    "e2e_ok": 0,
    "regions": 0,
    "cmp_world_ok": 0,
    "e2e_jobs": 0,
    "e2e_handed": 0,
    "e2e_declined": 0,
    "structure_declined": 0,
    "regular_declined": 0,
    "structure_only_exempt_regions": 0,
    "e2e_structure_declined": 0,
    "e2e_regular_declined": 0,
    "e2e_structure_only_exempt_regions": 0,
    "raw_byte_checks": 0,
    "raw_byte_mismatches": 0,
}
failures = []
VOXELS_PER_CHUNK = 98_304
WORLD_JSON_KEYS = {
    "a",
    "b",
    "chunks",
    "differs",
    "voxels",
    "voxelsStateDiff",
    "voxelsTypeDiff",
    "chunkLists",
    "typeTransitions",
    "summaryA",
    "summaryB",
    "rawByteChecks",
    "rawByteMismatches",
    "rawByteFirstDiffs",
}
raw_bytes_required = os.environ.get("RAW_BYTES_REQUIRED", "0") == "1"


def nonnegative_json_int(value, label):
    if type(value) is not int or value < 0:
        raise ValueError(f"{label} must be a nonnegative integer")
    return value


def read_single_line(path, label):
    """Read exactly one UTF-8 record; reject BOMs, blank lines and trailers."""
    with open(path, encoding="utf-8", newline="") as stream:
        text = stream.read()
    if text.startswith("\ufeff"):
        raise ValueError(f"{label} has a UTF-8 BOM")
    if text.endswith("\n"):
        text = text[:-1]
    if not text or "\n" in text or "\r" in text:
        raise ValueError(f"{label} must contain exactly one line")
    return text


def read_lines(path, label):
    """Read UTF-8 lines with no BOM/CR/blank records and an optional final LF."""
    with open(path, encoding="utf-8", newline="") as stream:
        text = stream.read()
    if text.startswith("\ufeff"):
        raise ValueError(f"{label} has a UTF-8 BOM")
    if "\r" in text:
        raise ValueError(f"{label} contains a CR")
    if text.endswith("\n"):
        text = text[:-1]
    lines = text.split("\n")
    if not text or any(not line for line in lines):
        raise ValueError(f"{label} contains a blank line")
    return lines


def strict_json(path, label):
    """Decode one JSON value while rejecting duplicate object keys and constants."""
    def reject_duplicates(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"{label} contains duplicate key {key!r}")
            result[key] = value
        return result

    def reject_constant(value):
        raise ValueError(f"{label} contains invalid JSON constant {value}")

    with open(path, encoding="utf-8") as stream:
        text = stream.read()
    if text.startswith("\ufeff"):
        raise ValueError(f"{label} has a UTF-8 BOM")
    return json.loads(text, object_pairs_hook=reject_duplicates, parse_constant=reject_constant)


def parse_compare(path):
    lines = read_lines(path, "cmp compare")
    match = re.fullmatch(
        r"COMPARE jobs=(\d+) identical=(\d+) mismatches=(\d+) declined=(\d+) errors=(\d+)",
        lines[0],
    )
    if not match:
        raise ValueError("expected one COMPARE record")
    pending_mismatch = False
    for line in lines[1:]:
        if re.fullmatch(r"DECLINED -?\d+ -?\d+", line):
            if pending_mismatch:
                raise ValueError("mismatch detail is incomplete")
        elif re.fullmatch(r"MISMATCH -?\d+ -?\d+ line \d+", line):
            if pending_mismatch:
                raise ValueError("duplicate mismatch detail")
            pending_mismatch = True
        elif line.startswith("  java: "):
            if not pending_mismatch:
                raise ValueError("unexpected java mismatch detail")
            pending_mismatch = "rust"
        elif line.startswith("  rust: "):
            if pending_mismatch != "rust":
                raise ValueError("unexpected rust mismatch detail")
            pending_mismatch = False
        else:
            raise ValueError("unparsed compare record")
    if pending_mismatch:
        raise ValueError("incomplete mismatch detail")
    return tuple(map(int, match.groups()))


def parse_trace(path):
    lines = read_lines(path, "cmp trace diff")
    summary = lines[-1]
    match = re.fullmatch(r"TRACEDIFF chunks=(\d+) diverging=(\d+) onlyA=(\d+) onlyB=(\d+)", summary)
    if not match:
        raise ValueError("expected one TRACEDIFF record")
    prefix = lines[:-1]
    if prefix:
        if len(prefix) != 3 or not re.fullmatch(
            r"ROOT CAUSE \(earliest diverging job\) chunk -?\d+,-?\d+: first diverging feature segment #\d+ of \d+/\d+",
            prefix[0],
        ):
            raise ValueError("unparsed trace diagnostic")
        for label, index in (("A", 1), ("B", 2)):
            if not re.fullmatch(
                rf"  {label}: step \d+ index \d+ \S+ rng=\d+/[0-9a-f]+ writes=\d+/[0-9a-f]+",
                prefix[index],
            ):
                raise ValueError("unparsed trace diagnostic")
    return tuple(map(int, match.groups()))


def parse_decline_reasons(encoded, declined):
    """Parse Java's Map.toString() reason counts; absent legacy maps classify all declines as regular."""
    if encoded is None:
        return None
    if not encoded:
        reasons = {}
    else:
        reasons = {}
        for item in encoded.split(", "):
            if "=" not in item:
                raise ValueError("malformed decline reason count")
            reason, count_text = item.rsplit("=", 1)
            if not reason or not re.fullmatch(r"[1-9]\d*", count_text):
                raise ValueError("malformed decline reason count")
            if reason in reasons:
                raise ValueError(f"duplicate decline reason {reason!r}")
            reasons[reason] = int(count_text)
    if sum(reasons.values()) != declined:
        raise ValueError("decline reason counts do not match declined jobs")
    return reasons


def parse_handoff_report(path, label):
    lines = read_lines(path, label)
    match = re.fullmatch(
        r"HANDOFF(?: kernel=\S+)? jobs=(\d+) handed=(\d+) declined=(\d+)"
        r"(?:\{([^{}\r\n]*)\})? kernelErrors=(\d+) installFailures=(\d+)"
        r" tickRejected=(\d+) frontierNotReady=(\d+) worldDecline=(\S+)",
        lines[0],
    )
    if not match:
        raise ValueError("expected one HANDOFF record")
    tail_patterns = [
        r"HAZARDS totals over jobs: heightmapsPrimedBySuffix=\d+ poiLog=\d+ beOps=\d+ newTicks=\d+ voxelsInstalled=\d+ lightReads=\d+ lightNonZero=\d+ tickDedupeMatters=\d+ realWorldLeaks=\d+ \(leakcheck (?:on|off)\)",
        r"HEIGHTMAP masks in snapshots \(bit = Heightmap\.Types ordinal: [^)]+\): \{.*\}",
        r"TYPES steps6-10 \d+ \[.*\]",
        r"WARMUP skipped=\d+ measured=\d+",
        r"(?:prefix\(0-5\) java|snapshot encode|kernel total|  kernel decode|  kernel compute 6-10|  kernel diff encode|diff install|JAVA-SIDE \(enc\+install\)) +n=\d+ p50=[0-9]+\.[0-9]+ p95=[0-9]+\.[0-9]+ mean=[0-9]+\.[0-9]+ ms",
        r"snapshot bytes p50=\d+ p95=\d+  diff bytes p50=\d+ p95=\d+  voxels/diff p50=\d+ p95=\d+",
        r"snapshot encode split over all jobs \(mean ms/job\): sections=[0-9]+\.[0-9]+ block entities=[0-9]+\.[0-9]+ ticks=[0-9]+\.[0-9]+",
        r"direct container encodes=\d+ pack fallbacks=\d+",
        r"java-side overhead / vanilla suffix compute \(mean of per-chunk ratios\) = [0-9]+\.[0-9]+",
    ]
    for line in lines[1:]:
        if not any(re.fullmatch(pattern, line) for pattern in tail_patterns):
            raise ValueError("unparsed HANDOFF diagnostic")
    jobs, handed, declined, reasons, kernel_errors, install_failures, tick_rejected, frontier_not_ready, world_decline = match.groups()
    decline_reasons = parse_decline_reasons(reasons, int(declined))
    return tuple(
        [int(jobs), int(handed), int(declined), int(kernel_errors), int(install_failures), int(tick_rejected), int(frontier_not_ready), world_decline, decline_reasons]
    )

for pair in pairs:
    try:
        seed, region = pair.split(":", 1)
        x0, z0, w, d = region.split(",")
        int(seed)
        int(x0)
        int(z0)
        width, depth = int(w), int(d)
        if width <= 0 or depth <= 0:
            raise ValueError("region width and depth must be positive")
        expected_chunks = width * depth
    except (ValueError, TypeError) as exc:
        failures.append(f"{pair}: malformed requested region: {exc}")
        continue
    tag = f"{seed}-{x0}-{z0}-{w}x{d}"
    tot["regions"] += 1
    line = [pair]
    cf = os.path.join(out, "cmp", tag + ".compare")
    compare_counts = None
    kernel_counts = None
    cmp_handoff_decline_reasons = None
    cmp_structure_declined = 0
    if run_cmp:
        if not os.path.exists(cf):
            failures.append(f"{pair}: missing cmp compare")
            line.append("cmp missing")
        else:
            try:
                kernel_counts = parse_compare(cf)
            except (OSError, UnicodeError, ValueError) as exc:
                failures.append(f"{pair}: malformed cmp compare: {exc}")
                line.append("cmp malformed")
            else:
                jobs, identical, mismatches, kernel_declined, errors = kernel_counts
                report_path = os.path.join(out, "cmp", tag + ".report")
                if not os.path.exists(report_path):
                    failures.append(f"{pair}: missing cmp handoff report")
                    line.append("cmp report missing")
                    compare_counts = None
                else:
                    try:
                        (
                            report_jobs,
                            report_handed,
                            report_declined,
                            kernel_errors,
                            install_failures,
                            tick_rejected,
                            frontier_not_ready,
                            world_decline,
                            cmp_handoff_decline_reasons,
                        ) = parse_handoff_report(report_path, "cmp handoff report")
                    except (OSError, UnicodeError, ValueError) as exc:
                        failures.append(f"{pair}: malformed cmp handoff report: {exc}")
                        line.append("cmp report malformed")
                        compare_counts = None
                    else:
                        if report_jobs != report_handed + report_declined:
                            failures.append(f"{pair}: cmp handoff counts do not conserve jobs")
                        if report_handed != jobs:
                            failures.append(
                                f"{pair}: cmp report handed={report_handed} does not match compare jobs={jobs}"
                            )
                        if kernel_errors or install_failures or tick_rejected or frontier_not_ready:
                            failures.append(f"{pair}: cmp handoff report contains execution hazards")
                        if world_decline != "null":
                            failures.append(f"{pair}: cmp worldDecline={world_decline}")
                        if cmp_handoff_decline_reasons is not None:
                            cmp_structure_declined = cmp_handoff_decline_reasons.get("structure start in suffix steps", 0)
                        compare_counts = (
                            report_jobs,
                            identical,
                            mismatches,
                            kernel_declined + report_declined,
                            errors,
                        )
                if compare_counts is None:
                    line.append("cmp malformed")
                else:
                    jobs, identical, mismatches, declined, errors = compare_counts
                    regular_declined = declined - cmp_structure_declined
                    if regular_declined < 0:
                        failures.append(f"{pair}: structure decline count exceeds total cmp declines")
                        regular_declined = declined
                    structure_only_exempt = declined > 0 and cmp_structure_declined == declined
                    for key, value in zip(
                        ("jobs", "identical", "mismatches", "declined", "errors"), compare_counts
                    ):
                        tot[key] += value
                    tot["structure_declined"] += cmp_structure_declined
                    tot["regular_declined"] += regular_declined
                    tot["structure_only_exempt_regions"] += int(structure_only_exempt)
                    if jobs == 0:
                        failures.append(f"{pair}: cmp jobs=0")
                    if identical == 0 and not allow_mismatch:
                        failures.append(f"{pair}: cmp identical=0")
                    if identical + mismatches + declined + errors != jobs:
                        failures.append(
                            f"{pair}: cmp counts do not conserve jobs "
                            f"({identical}+{mismatches}+{declined}+{errors}!={jobs})"
                        )
                    if jobs and regular_declined * 10 > jobs:
                        failures.append(f"{pair}: cmp regularDeclined={regular_declined}/{jobs} exceeds 10%")
                    if errors or (mismatches and not allow_mismatch):
                        failures.append(f"{pair}: cmp mismatches={mismatches} errors={errors}")
                    line.append(
                        "cmp jobs=%d identical=%d mismatches=%d declined=%d structureDeclined=%d regularDeclined=%d "
                        "structureOnlyExempt=%s errors=%d"
                        % (
                            *compare_counts[:4],
                            cmp_structure_declined,
                            regular_declined,
                            "yes" if structure_only_exempt else "no",
                            compare_counts[4],
                        )
                    )
    else:
        line.append("cmp disabled")

    trace_path = os.path.join(out, "cmp", tag + ".tracediff.txt")
    # No kernel jobs means the harness has no Rust trace to diff. Account for
    # that diagnostic boundary without relaxing the actual-dispatch gates.
    structure_only_no_dispatch = (
        run_cmp and compare_counts is not None and compare_counts[0] > 0
        and cmp_structure_declined == compare_counts[0]
        and compare_counts[3] == compare_counts[0]
        and kernel_counts == (0, 0, 0, 0, 0)
    )
    if structure_only_no_dispatch:
        traces_empty = True
        for suffix, label, required in (
            ("jvm.f.trace", "Java", True),
            ("rust.trace", "Rust", False),
        ):
            path = os.path.join(out, "cmp", tag + "." + suffix)
            try:
                empty = (not required and not os.path.exists(path)) or (
                    os.path.isfile(path) and os.path.getsize(path) == 0
                )
            except OSError:
                empty = False
            if not empty:
                failures.append(f"{pair}: structure-only zero-dispatch {label} trace is not empty")
                traces_empty = False
        line.append("TRACEDIFF not-applicable structure-only zero-dispatch "
                    + ("verified-empty" if traces_empty else "invalid-traces"))
    elif run_cmp:
        if not os.path.exists(trace_path):
            failures.append(f"{pair}: missing cmp trace diff")
            line.append("trace missing")
        else:
            try:
                trace_chunks, trace_diverging, trace_only_a, trace_only_b = parse_trace(trace_path)
            except (OSError, UnicodeError, ValueError) as exc:
                failures.append(f"{pair}: malformed cmp trace diff: {exc}")
                line.append("trace malformed")
            else:
                line.append(
                    "TRACEDIFF chunks=%d diverging=%d onlyA=%d onlyB=%d"
                    % (trace_chunks, trace_diverging, trace_only_a, trace_only_b)
                )
                if not allow_mismatch and (trace_diverging or trace_only_b):
                    failures.append(
                        f"{pair}: cmp trace mismatch diverging={trace_diverging} onlyB={trace_only_b}"
                    )
                if kernel_counts is not None and compare_counts is not None and not allow_mismatch:
                    jobs, identical, mismatches, declined, errors = compare_counts
                    # A declined JVM job has no Rust feature trace, so onlyA is the
                    # one allowed trace cardinality difference.
                    kernel_jobs, kernel_identical, kernel_mismatches, kernel_declined, kernel_errors = kernel_counts
                    if trace_chunks != kernel_identical or trace_only_a != kernel_declined:
                        failures.append(
                            f"{pair}: cmp trace counts do not match compare "
                            f"(chunks={trace_chunks}, identical={kernel_identical}, "
                            f"onlyA={trace_only_a}, declined={kernel_declined})"
                        )
                    if trace_chunks + trace_only_a != kernel_jobs - kernel_mismatches - kernel_errors:
                        failures.append(f"{pair}: cmp trace jobs are not conserved")

    kinds = []
    if run_cmp:
        kinds.append("cmp")
    if run_e2e:
        kinds.append("e2e")
    for kind in kinds:
        json_path = os.path.join(out, kind, tag + ".cmp.json")
        if not os.path.exists(json_path):
            if kind == "e2e":
                failures.append(f"{pair}: missing e2e world comparison")
            elif not skip_hs:
                failures.append(f"{pair}: missing cmp world comparison")
            line.append(f"{kind} world missing")
            continue
        try:
            world = strict_json(json_path, f"{kind} world json")
            if type(world) is not dict or not {"differs", "chunks", "voxels", "voxelsStateDiff"}.issubset(world):
                raise ValueError("world JSON has unexpected keys")
            if set(world) - WORLD_JSON_KEYS:
                raise ValueError("world JSON has unexpected keys")
            differs = world["differs"]
            if not isinstance(differs, dict):
                raise ValueError("differs must be an object")
            for key, value in differs.items():
                nonnegative_json_int(value, f"differs[{key!r}]")
            chunks = nonnegative_json_int(world["chunks"], "chunks")
            voxels = nonnegative_json_int(world["voxels"], "voxels")
            voxels_state_diff = nonnegative_json_int(
                world["voxelsStateDiff"], "voxelsStateDiff"
            )
            raw_byte_checks = nonnegative_json_int(world.get("rawByteChecks", 0), "rawByteChecks")
            raw_byte_mismatches = nonnegative_json_int(world.get("rawByteMismatches", 0), "rawByteMismatches")
            raw_byte_first_diffs = world.get("rawByteFirstDiffs", [])
            if not isinstance(raw_byte_first_diffs, list) or len(raw_byte_first_diffs) != raw_byte_mismatches:
                raise ValueError("rawByteFirstDiffs must match rawByteMismatches")
        except (OSError, ValueError, KeyError, TypeError) as exc:
            failures.append(f"{pair}: malformed {kind} world json: {exc}")
            line.append(f"{kind} world malformed")
            continue
        diff = {key: value for key, value in differs.items() if value}
        if raw_bytes_required and raw_byte_checks != chunks:
            failures.append(
                f"{pair}: {kind} exact raw-byte comparisons={raw_byte_checks}, expected one per chunk ({chunks})"
            )
        if raw_bytes_required and raw_byte_mismatches != differs.get("RAW nbt bytes (no light)", 0):
            failures.append(
                f"{pair}: {kind} raw-byte mismatch count disagrees with RAW NBT diff count"
            )
        tot["raw_byte_checks"] += raw_byte_checks
        tot["raw_byte_mismatches"] += raw_byte_mismatches
        poicmp_path = os.path.join(out, kind, tag + ".poicmp")
        if not os.path.exists(poicmp_path):
            failures.append(f"{pair}: missing {kind} POI comparison")
            poi = "poilog missing"
        else:
            try:
                poi = read_single_line(poicmp_path, f"{kind} POI comparison")
            except (OSError, UnicodeError, ValueError) as exc:
                failures.append(f"{pair}: malformed {kind} POI comparison: {exc}")
                poi = "poilog malformed"
            if poi != "poilog identical":
                failures.append(f"{pair}: {kind} world/POI differs")
        expected_voxels = expected_chunks * VOXELS_PER_CHUNK
        if chunks != expected_chunks or voxels != expected_voxels:
            failures.append(
                f"{pair}: {kind} world size invalid chunks={chunks} voxels={voxels} "
                f"expected_chunks={expected_chunks} expected_voxels={expected_voxels}"
            )
        ok = not diff and voxels_state_diff == 0 and poi == "poilog identical"
        if not ok and not allow_mismatch:
            failures.append(f"{pair}: {kind} world/POI differs")
        if kind == "e2e":
            tot["chunks"] += chunks
            tot["voxels"] += voxels
            tot["e2e_ok"] += int(ok)
            report_path = os.path.join(out, "e2e", tag + ".report")
            hand = ""
            e2e_structure_declined = 0
            if not os.path.exists(report_path):
                failures.append(f"{pair}: missing e2e report")
            else:
                try:
                    (
                        e2e_jobs,
                        e2e_handed,
                        e2e_declined,
                        kernel_errors,
                        install_failures,
                        tick_rejected,
                        frontier_not_ready,
                        world_decline,
                        e2e_decline_reasons,
                    ) = parse_handoff_report(report_path, "e2e handoff report")
                except (OSError, UnicodeError, ValueError) as exc:
                    failures.append(f"{pair}: malformed e2e report: {exc}")
                else:
                    tot["e2e_jobs"] += e2e_jobs
                    tot["e2e_handed"] += e2e_handed
                    tot["e2e_declined"] += e2e_declined
                    if e2e_decline_reasons is not None:
                        e2e_structure_declined = e2e_decline_reasons.get("structure start in suffix steps", 0)
                    e2e_regular_declined = e2e_declined - e2e_structure_declined
                    if e2e_regular_declined < 0:
                        failures.append(f"{pair}: structure decline count exceeds total e2e declines")
                        e2e_regular_declined = e2e_declined
                    e2e_structure_only_exempt = e2e_declined > 0 and e2e_structure_declined == e2e_declined
                    tot["e2e_structure_declined"] += e2e_structure_declined
                    tot["e2e_regular_declined"] += e2e_regular_declined
                    tot["e2e_structure_only_exempt_regions"] += int(e2e_structure_only_exempt)
                    if e2e_jobs == 0:
                        failures.append(f"{pair}: e2e jobs=0")
                    if e2e_handed == 0:
                        failures.append(f"{pair}: e2e handed=0")
                    if e2e_handed + e2e_declined != e2e_jobs:
                        failures.append(
                            f"{pair}: e2e counts do not conserve jobs "
                            f"({e2e_handed}+{e2e_declined}!={e2e_jobs})"
                        )
                    if e2e_jobs and e2e_regular_declined * 10 > e2e_jobs:
                        failures.append(
                            f"{pair}: e2e regularDeclined={e2e_regular_declined}/{e2e_jobs} exceeds 10%"
                        )
                    if kernel_errors > e2e_declined:
                        failures.append(
                            f"{pair}: e2e kernelErrors={kernel_errors} exceeds declined={e2e_declined}"
                        )
                    if install_failures or tick_rejected or frontier_not_ready:
                        failures.append(
                            f"{pair}: e2e execution hazards installFailures={install_failures} "
                            f"tickRejected={tick_rejected} frontierNotReady={frontier_not_ready}"
                        )
                    if world_decline != "null":
                        failures.append(f"{pair}: e2e worldDecline={world_decline}")
                    if run_cmp and compare_counts is not None and not allow_mismatch:
                        cmp_jobs, cmp_identical, cmp_mismatches, cmp_declined, cmp_errors = compare_counts
                        if (e2e_jobs, e2e_handed, e2e_declined) != (
                            cmp_jobs,
                            cmp_identical,
                            cmp_declined,
                        ):
                            failures.append(
                                f"{pair}: e2e handoff counts do not match cmp "
                                f"(e2e={e2e_jobs}/{e2e_handed}/{e2e_declined}, "
                                f"cmp={cmp_jobs}/{cmp_identical}/{cmp_declined})"
                            )
                        if cmp_handoff_decline_reasons is not None and e2e_decline_reasons is not None:
                            e2e_structure_declined = e2e_decline_reasons.get("structure start in suffix steps", 0)
                            if cmp_structure_declined != e2e_structure_declined:
                                failures.append(
                                    f"{pair}: structure-start decline count differs between cmp and e2e "
                                    f"({cmp_structure_declined} != {e2e_structure_declined})"
                                )
                    hand = (
                        " jobs=%s handed=%s declined=%s structureDeclined=%s regularDeclined=%s structureOnlyExempt=%s "
                        "kernelErrors=%s installFailures=%s "
                        "tickRejected=%s frontierNotReady=%s worldDecline=%s"
                    ) % (
                        e2e_jobs,
                        e2e_handed,
                        e2e_declined,
                        e2e_structure_declined,
                        e2e_regular_declined,
                        "yes" if e2e_structure_only_exempt else "no",
                        kernel_errors,
                        install_failures,
                        tick_rejected,
                        frontier_not_ready,
                        world_decline,
                    )
            line.append(
                "e2e %s chunks=%d voxels=%d rawBytes=%d/%d rawByteDiffs=%d%s %s"
                % ("IDENTICAL" if ok else "DIFF " + json.dumps(diff), chunks, voxels,
                   raw_byte_checks, chunks, raw_byte_mismatches, hand, poi)
            )
        else:
            tot["cmp_world_ok"] += int(ok)
            line.append("cmp-world %s rawBytes=%d/%d rawByteDiffs=%d" % (
                "IDENTICAL" if ok else "DIFF " + json.dumps(diff),
                raw_byte_checks, chunks, raw_byte_mismatches))
    print(" | ".join(line))

print(
    "TOTAL regions=%(regions)d jobs=%(jobs)d identical=%(identical)d mismatches=%(mismatches)d "
    "declined=%(declined)d errors=%(errors)d e2e_identical=%(e2e_ok)d chunks=%(chunks)d "
    "voxels=%(voxels)d e2e_jobs=%(e2e_jobs)d e2e_handed=%(e2e_handed)d e2e_declined=%(e2e_declined)d"
    " structure_declined=%(structure_declined)d regular_declined=%(regular_declined)d"
    " structure_only_exempt_regions=%(structure_only_exempt_regions)d"
    " e2e_structure_declined=%(e2e_structure_declined)d e2e_regular_declined=%(e2e_regular_declined)d"
    " e2e_structure_only_exempt_regions=%(e2e_structure_only_exempt_regions)d"
    " raw_byte_checks=%(raw_byte_checks)d raw_byte_mismatches=%(raw_byte_mismatches)d"
    % tot
)
if run_cmp:
    if tot["jobs"] <= 0:
        failures.append("total cmp jobs=0")
    if tot["identical"] <= 0 and not allow_mismatch:
        failures.append("total cmp identical=0")
    if tot["identical"] + tot["mismatches"] + tot["declined"] + tot["errors"] != tot["jobs"]:
        failures.append("total cmp counts do not conserve jobs")
    if tot["structure_declined"] + tot["regular_declined"] != tot["declined"]:
        failures.append("total cmp decline classes do not conserve jobs")
if run_e2e:
    if tot["e2e_jobs"] <= 0:
        failures.append("total e2e jobs=0")
    if tot["e2e_handed"] + tot["e2e_declined"] != tot["e2e_jobs"]:
        failures.append("total e2e counts do not conserve jobs")
    if tot["e2e_structure_declined"] + tot["e2e_regular_declined"] != tot["e2e_declined"]:
        failures.append("total e2e decline classes do not conserve jobs")
if failures:
    print("ORACLE_GATE_FAIL", file=sys.stderr)
    for failure in failures:
        print(f"- {failure}", file=sys.stderr)
    sys.exit(1)
