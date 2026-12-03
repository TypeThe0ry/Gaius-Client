package dev.gaius.browser.kernel.worldgen;

import java.util.List;
import net.minecraft.world.level.biome.FeatureSorter;
import net.minecraft.world.level.StructureManager;
import net.minecraft.world.level.WorldGenLevel;
import net.minecraft.world.level.chunk.ChunkAccess;

/** Optional, shape-checked ranged copy of vanilla decoration; the original method remains unchanged. */
public interface FeaturesRangeAccess263 {
    /** Older range-only seams have no GFIR source and must decline instead of failing method dispatch. */
    default List<FeatureSorter.StepFeatureData> gaius$featuresPerStep() {
        return null;
    }

    void gaius$applyBiomeDecorationRange(WorldGenLevel level, ChunkAccess chunk, StructureManager structures,
            int fromStep, int toStep);
}
