package dev.gaius.browser.kernel.worldgen;

import net.minecraft.util.RandomSource;

/** Optional snapshot access to the region's current subtick sequence without consuming it. */
public interface FeaturesRegionAccess263 {
    long gaius$subTickCount();

    void gaius$setSubTickCount(long value);

    RandomSource gaius$regionRandom();

    void gaius$setRegionRandom(RandomSource random);
}
