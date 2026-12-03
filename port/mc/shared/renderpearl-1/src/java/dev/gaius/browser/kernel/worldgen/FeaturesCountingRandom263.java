package dev.gaius.browser.kernel.worldgen;

import net.minecraft.nbt.LongArrayTag;
import net.minecraft.nbt.NbtOps;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.levelgen.PositionalRandomFactory;
import net.minecraft.world.level.levelgen.XoroshiroRandomSource;

/** Counts prefix consumption while preserving the region's existing random stream. */
public final class FeaturesCountingRandom263 implements RandomSource {
    private final RandomSource delegate;
    private long draws;
    private boolean gaussian;

    public FeaturesCountingRandom263(RandomSource delegate) {
        if (delegate == null) throw new IllegalArgumentException("null region random");
        this.delegate = delegate;
    }

    public long draws() { return draws; }

    record State(long lo, long hi) {
        State {
            if ((lo | hi) == 0) throw new IllegalArgumentException("zero region random state");
        }

        RandomSource restore() { return new XoroshiroRandomSource(lo, hi); }
    }

    /** Vanilla's codec captures the two engine words, but does not include the Gaussian cache. */
    State continuation() { return gaussian ? null : capture(delegate); }

    static State capture(RandomSource source) {
        if (source == null || source.getClass() != XoroshiroRandomSource.class) return null;
        var tag = XoroshiroRandomSource.CODEC.encodeStart(NbtOps.INSTANCE, (XoroshiroRandomSource) source).result();
        if (!(tag.orElse(null) instanceof LongArrayTag array)) return null;
        long[] words = array.getAsLongArray();
        return words.length == 2 && (words[0] | words[1]) != 0 ? new State(words[0], words[1]) : null;
    }

    private void consumed() { if (draws != Long.MAX_VALUE) draws++; }
    @Override public RandomSource fork() { consumed(); return delegate.fork(); }
    @Override public PositionalRandomFactory forkPositional() { consumed(); return delegate.forkPositional(); }
    @Override public void setSeed(long seed) { consumed(); delegate.setSeed(seed); }
    @Override public int nextInt() { consumed(); return delegate.nextInt(); }
    @Override public int nextInt(int bound) { consumed(); return delegate.nextInt(bound); }
    @Override public long nextLong() { consumed(); return delegate.nextLong(); }
    @Override public boolean nextBoolean() { consumed(); return delegate.nextBoolean(); }
    @Override public float nextFloat() { consumed(); return delegate.nextFloat(); }
    @Override public double nextDouble() { consumed(); return delegate.nextDouble(); }
    @Override public double nextGaussian() { gaussian = true; consumed(); return delegate.nextGaussian(); }
    @Override public void consumeCount(int count) {
        if (count > 0) consumed();
        delegate.consumeCount(count);
    }
}
