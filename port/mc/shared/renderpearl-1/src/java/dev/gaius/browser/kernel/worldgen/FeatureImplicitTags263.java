package dev.gaius.browser.kernel.worldgen;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * Block tags that the FEATURES suffix code reads but no data pack field names. The baker bakes them into the IR.
 * Each work package fills only its own array (see out/chunkload/featdesign/codex-briefs/INDEX.md).
 */
final class FeatureImplicitTags263 {
    static final String[] WP1 = {
            "minecraft:air",
            "minecraft:base_stone_overworld",
            "minecraft:beneath_bamboo_podzol_replaceable",
            "minecraft:beneath_tree_podzol_replaceable",
            "minecraft:cannot_replace_below_tree_trunk",
            "minecraft:leaves",
            "minecraft:logs",
            "minecraft:replaceable_by_mushrooms",
            "minecraft:replaceable_by_trees"
    };

    static final String[] WP3 = {
            "minecraft:blocks_motion_in_heightmap",
            "minecraft:blocks_motion_in_heightmap_no_leaves",
            "minecraft:supports_cactus",
            "minecraft:supports_hanging_mangrove_propagule",
            "minecraft:supports_mangrove_propagule",
            "minecraft:supports_sugar_cane",
            "minecraft:supports_sugar_cane_adjacently",
            "minecraft:supports_vegetation"
    };

    static final String[] WP4_6 = {
            "minecraft:cannot_support_seagrass",
            "minecraft:cannot_support_snow_layer",
            "minecraft:coral_blocks",
            "minecraft:overrides_mushroom_light_requirement",
            "minecraft:support_override_cactus_flower",
            "minecraft:support_override_snow_layer",
            "minecraft:supports_azalea",
            "minecraft:supports_bamboo",
            "minecraft:supports_big_dripleaf",
            "minecraft:supports_dry_vegetation",
            "minecraft:supports_lily_pad",
            "minecraft:supports_small_dripleaf"
    };

    static final String[] WP5 = {
            "minecraft:prevents_nearby_leaf_decay",
            "minecraft:overrides_mushroom_light_requirement",
            "minecraft:snow",
            "minecraft:supports_cocoa"
    };

    /** WP6S (sculk): {@code BlockTags} read by SculkSpreader, SculkBlock, SculkVeinBlock and the vein spreader. */
    static final String[] WP6S = {
            "minecraft:fire",
            "minecraft:sculk_growth_inhibitors",
            "minecraft:sculk_replaceable",
            "minecraft:sculk_replaceable_world_gen"
    };

    private FeatureImplicitTags263() {
    }

    static String[] all() {
        List<String> all = new ArrayList<>();
        Collections.addAll(all, WP1);
        Collections.addAll(all, WP3);
        Collections.addAll(all, WP4_6);
        Collections.addAll(all, WP5);
        Collections.addAll(all, WP6S);
        Collections.sort(all);
        return all.toArray(new String[0]);
    }
}
