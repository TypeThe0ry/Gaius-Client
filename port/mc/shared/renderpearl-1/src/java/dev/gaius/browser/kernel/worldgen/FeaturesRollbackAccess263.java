package dev.gaius.browser.kernel.worldgen;

import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.ticks.SavedTick;

/** Accessors added to the 26.3 chunk classes for exact FEATURES transaction rollback. */
public final class FeaturesRollbackAccess263 {
    private FeaturesRollbackAccess263() {
    }

    public interface HeightmapAccess {
        void gaius$restoreHeightmap(Heightmap.Types type, Heightmap previous, long[] raw, boolean present);
    }

    public interface TickAccess {
        void gaius$removeScheduledTick(SavedTick<?> tick);
    }
}
