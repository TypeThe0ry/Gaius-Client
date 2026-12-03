package dev.gaius.browser.kernel.worldgen;

import dev.gaius.browser.kernel.worldgen.FeaturesBuf263.R;
import java.util.ArrayList;
import java.util.List;

/**
 * Oracle kernel of the WP4 slice (JVM diagnostics only): runs a reference kernel (the vanilla-code fake kernel) and a
 * candidate kernel (the Rust process) on the same snapshot, compares the two diff frames in canonical text form and
 * returns the reference diff, so one wrong job cannot cascade into later snapshots. Select with
 * {@code -Dgaius.features.kernel=both:<command>}. Counters and the first differing line of each mismatching job are
 * written by {@link FeaturesHotSpot263} ({@code -Dgaius.features.compare=<file>}).
 */
public final class FeaturesCompareKernel263 implements FeaturesKernel263 {
    private final FeaturesKernel263 reference;
    private final FeaturesKernel263 candidate;
    public int jobs;
    public int identical;
    public int mismatches;
    public int declined;
    public int errors;
    public final List<String> log = new ArrayList<>();
    /** {@code -Dgaius.features.dumpdiff=<dir>}: the reference diff of every job is written as {@code chunk-<x>-<z>.fdf1}. */
    private static final String DUMP_DIR = System.getProperty("gaius.features.dumpdiff");

    public FeaturesCompareKernel263(FeaturesKernel263 reference, FeaturesKernel263 candidate) {
        this.reference = reference;
        this.candidate = candidate;
    }

    @Override
    public String name() {
        return "compare(" + reference.name() + "," + candidate.name() + ")";
    }

    @Override
    public byte[] run(byte[] snapshot) throws Exception {
        byte[] expected = reference.run(snapshot);
        jobs++;
        int cx = le32(snapshot, 5);
        int cz = le32(snapshot, 9);
        if (DUMP_DIR != null) {
            java.nio.file.Path dir = java.nio.file.Path.of(DUMP_DIR);
            java.nio.file.Files.createDirectories(dir);
            java.nio.file.Files.write(dir.resolve("chunk-" + cx + "-" + cz + ".fdf1"), expected);
        }
        byte[] actual;
        try {
            actual = candidate.run(snapshot);
        } catch (IllegalStateException e) {
            if (e.getMessage() != null && e.getMessage().contains("declined")) {
                declined++;
                log.add("DECLINED " + cx + " " + cz);
            } else {
                errors++;
                log.add("ERROR " + cx + " " + cz + " " + e);
            }
            return expected;
        } catch (Exception e) {
            errors++;
            log.add("ERROR " + cx + " " + cz + " " + e);
            return expected;
        }
        String a = canonicalDiff(expected);
        String b = canonicalDiff(actual);
        if (a.equals(b)) {
            identical++;
        } else {
            mismatches++;
            String[] la = a.split("\n");
            String[] lb = b.split("\n");
            int i = 0;
            while (i < la.length && i < lb.length && la[i].equals(lb[i])) {
                i++;
            }
            log.add("MISMATCH " + cx + " " + cz + " line " + i + "\n  java: " + (i < la.length ? clip(la[i]) : "<end>")
                    + "\n  rust: " + (i < lb.length ? clip(lb[i]) : "<end>"));
        }
        return expected;
    }

    private static String clip(String line) {
        return line.length() > 400 ? line.substring(0, 400) + "..." : line;
    }

    private static int le32(byte[] b, int at) {
        return (b[at] & 0xff) | (b[at + 1] & 0xff) << 8 | (b[at + 2] & 0xff) << 16 | (b[at + 3] & 0xff) << 24;
    }

    /** One line per diff item; the random draw count of the header is left out (it is not part of the world). */
    public static String canonicalDiff(byte[] diff) {
        StringBuilder out = new StringBuilder(1 << 14);
        R r = new R(diff);
        out.append("magic ").append(Integer.toHexString(r.i32())).append(" v").append(r.u8()).append('\n');
        out.append("chunk ").append(r.i32()).append(' ').append(r.i32()).append('\n');
        r.i64();
        for (int k = 0; k < 9; k++) {
            int nSec = r.vi();
            for (int j = 0; j < nSec; j++) {
                int si = r.vi();
                int mode = r.u8();
                out.append("S ").append(k).append(' ').append(si).append(' ').append(mode);
                if (mode == 0) {
                    int n = r.vi();
                    out.append(' ').append(n);
                    for (int v = 0; v < n; v++) {
                        out.append(' ').append(r.u16()).append(':').append(r.vi());
                    }
                } else {
                    int n = r.vi();
                    int[] palette = new int[n];
                    for (int i = 0; i < n; i++) {
                        palette[i] = r.vi();
                    }
                    int bits = r.u8();
                    if (bits == 0) {
                        out.append(" uniform ").append(palette[0]);
                    } else {
                        int count = r.vi();
                        long[] raw = new long[count];
                        for (int i = 0; i < count; i++) {
                            raw[i] = r.i64();
                        }
                        int per = 64 / bits;
                        long mask = (1L << bits) - 1;
                        for (int i = 0; i < 4096; i++) {
                            int idx = (int) ((raw[i / per] >>> ((i % per) * bits)) & mask);
                            out.append(i == 0 ? " " : ",").append(palette[idx]);
                        }
                    }
                }
                out.append('\n');
            }
            int mask = r.u8();
            for (int t = 0; t < 8; t++) {
                if ((mask & (1 << t)) != 0) {
                    int n = r.vi();
                    out.append("H ").append(k).append(' ').append(t).append(' ').append(n);
                    for (int i = 0; i < n; i++) {
                        out.append(' ').append(Long.toHexString(r.i64()));
                    }
                    out.append('\n');
                }
            }
            int nBe = r.vi();
            for (int j = 0; j < nBe; j++) {
                int op = r.u8();
                out.append("B ").append(k).append(' ').append(op).append(' ').append(r.i32()).append(' ').append(r.i32()).append(' ')
                        .append(r.i32());
                if (op != 2) {
                    byte[] payload = r.bytes(r.vi());
                    out.append(' ');
                    for (byte b : payload) {
                        out.append(String.format("%02x", b & 0xff));
                    }
                }
                out.append('\n');
            }
            int nPost = r.vi();
            for (int j = 0; j < nPost; j++) {
                out.append("M ").append(k).append(' ').append(r.i32()).append(' ').append(r.i32()).append(' ').append(r.i32()).append('\n');
            }
            for (int pass = 0; pass < 2; pass++) {
                int n = r.vi();
                for (int j = 0; j < n; j++) {
                    out.append("T").append(pass).append(' ').append(k).append(' ').append(r.vi()).append(' ').append(r.i32()).append(' ')
                            .append(r.i32()).append(' ').append(r.i32()).append(' ').append(r.u8()).append('\n');
                }
            }
        }
        int nPoi = r.vi();
        for (int j = 0; j < nPoi; j++) {
            out.append("P ").append(r.i32()).append(' ').append(r.i32()).append(' ').append(r.i32()).append(' ').append(r.vi()).append(' ')
                    .append(r.vi()).append('\n');
        }
        if (r.more()) {
            out.append("TRAILING\n");
        }
        return out.toString();
    }

    public String report() {
        StringBuilder sb = new StringBuilder();
        sb.append("COMPARE jobs=").append(jobs).append(" identical=").append(identical).append(" mismatches=").append(mismatches)
                .append(" declined=").append(declined).append(" errors=").append(errors).append('\n');
        for (String line : log) {
            sb.append(line).append('\n');
        }
        return sb.toString();
    }
}
