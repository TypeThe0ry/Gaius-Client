package dev.gaius.browser.kernel.worldgen;

/**
 * Per-feature trace of the vanilla feature code, the data side of the trace diff: for every placed feature application
 * (decoration step, global feature index, placed feature name) the count and a chained hash of its RNG draws and of its
 * block writes, optionally every single event. A Rust kernel records the same segments from its own run on the same
 * snapshot; {@code port/scripts/worldgen-genorder/tracediff.py} aligns the two traces and names the first diverging segment
 * and event. Recording is a wrapper only (random source subclass, section subclass, region subclass): no bytecode agent.
 */
public final class FeaturesTrace263 {
    private final StringBuilder out = new StringBuilder(1 << 16);
    private final boolean full;
    private final boolean applicationsOnly;
    private int step = -1;
    private int index;
    private String name;
    private long rngN;
    private long rngH;
    private long writeN;
    private long writeH;
    private long applicationN;
    private long applicationH;
    private final StringBuilder events = new StringBuilder();

    public FeaturesTrace263(boolean full) {
        this(full, false);
    }

    /** Placement-only trace: the F payload counts Feature.place applications instead of block writes. */
    public FeaturesTrace263(boolean full, boolean applicationsOnly) {
        this.full = full;
        this.applicationsOnly = applicationsOnly;
    }

    public void chunk(int x, int z) {
        end();
        out.append("CHUNK ").append(x).append(' ').append(z).append('\n');
    }

    public void begin(int stepIndex, int featureIndex, String featureName) {
        end();
        step = stepIndex;
        index = featureIndex;
        name = featureName;
        rngN = 0;
        rngH = 0xcbf29ce484222325L;
        writeN = 0;
        writeH = 0xcbf29ce484222325L;
        applicationN = 0;
        applicationH = 0xcbf29ce484222325L;
        events.setLength(0);
    }

    public void end() {
        if (step < 0) {
            return;
        }
        out.append("F ").append(step).append(' ').append(index).append(' ').append(name).append(' ').append(rngN).append(' ')
                .append(Long.toHexString(rngH)).append(' ').append(applicationsOnly ? applicationN : writeN).append(' ')
                .append(Long.toHexString(applicationsOnly ? applicationH : writeH)).append('\n');
        if (full && events.length() > 0) {
            out.append(events);
        }
        step = -1;
    }

    public void rng(int bits, int value) {
        rngN++;
        rngH = (rngH ^ (((long) bits << 32) | (value & 0xffffffffL))) * 0x100000001b3L;
        if (full && step >= 0) {
            events.append("R ").append(bits).append(' ').append(value).append('\n');
        }
    }

    public void write(int x, int y, int z, int stateId, int flags) {
        // setBlock events (flag 0x1000) and raw section writes are both counted as writes; the hash covers
        // position and state only, so the region path and the section path of the same voxel agree
        writeN++;
        writeH = (writeH ^ (((long) x * 31 + y) * 31 + z) * 0x9e3779b97f4a7c15L ^ stateId) * 0x100000001b3L;
        if (full && step >= 0) {
            events.append("W ").append(x).append(' ').append(y).append(' ').append(z).append(' ').append(stateId).append(' ').append(flags).append('\n');
        }
    }

    /** Records an immutable coordinate snapshot at the Feature.place call boundary. */
    public void application(int x, int y, int z) {
        applicationN++;
        applicationH = (applicationH ^ x) * 0x100000001b3L;
        applicationH = (applicationH ^ y) * 0x100000001b3L;
        applicationH = (applicationH ^ z) * 0x100000001b3L;
            if (full && step >= 0) {
            events.append("A ").append(x).append(' ').append(y).append(' ').append(z).append('\n');
        }
    }

    public String text() {
        end();
        return out.toString();
    }
}
