//! Per-block facts the write path needs and the baked image does not carry: points of interest, post-processing
//! positions and default states. Each table is a short list of block names checked against a JVM golden
//! (`golden/features/wp4/StateFlagsGolden.java`, fixture `state-flags.txt`) in the unit tests, so a vanilla change shows
//! up as a failing test instead of a silent difference.
//!
// mirror-of: net.minecraft.world.entity.ai.village.poi.PoiTypes
// mirror-of: net.minecraft.world.level.block.Blocks
// mirror-of: net.minecraft.world.level.block.state.BlockBehaviour

/// Blocks with at least one state that has a point of interest (`PoiTypes.hasPoi`). The write path does not model the
/// per-state rule (bed head, cauldron level, lightning rod power ...): any region write that involves one of these
/// blocks declines the chunk, which is exact and costs nothing for the implemented features.
pub const POI_BLOCKS: &[&str] = &[
    "minecraft:bee_nest",
    "minecraft:beehive",
    "minecraft:bell",
    "minecraft:black_bed",
    "minecraft:blast_furnace",
    "minecraft:blue_bed",
    "minecraft:brewing_stand",
    "minecraft:brown_bed",
    "minecraft:cartography_table",
    "minecraft:cauldron",
    "minecraft:composter",
    "minecraft:cyan_bed",
    "minecraft:exposed_lightning_rod",
    "minecraft:fletching_table",
    "minecraft:gray_bed",
    "minecraft:green_bed",
    "minecraft:grindstone",
    "minecraft:lava_cauldron",
    "minecraft:lectern",
    "minecraft:light_blue_bed",
    "minecraft:light_gray_bed",
    "minecraft:lightning_rod",
    "minecraft:lime_bed",
    "minecraft:lodestone",
    "minecraft:loom",
    "minecraft:magenta_bed",
    "minecraft:nether_portal",
    "minecraft:orange_bed",
    "minecraft:oxidized_lightning_rod",
    "minecraft:pink_bed",
    "minecraft:powder_snow_cauldron",
    "minecraft:purple_bed",
    "minecraft:red_bed",
    "minecraft:smithing_table",
    "minecraft:smoker",
    "minecraft:stonecutter",
    "minecraft:test_instance_block",
    "minecraft:barrel",
    "minecraft:waxed_exposed_lightning_rod",
    "minecraft:waxed_lightning_rod",
    "minecraft:waxed_oxidized_lightning_rod",
    "minecraft:waxed_weathered_lightning_rod",
    "minecraft:water_cauldron",
    "minecraft:weathered_lightning_rod",
    "minecraft:white_bed",
    "minecraft:yellow_bed",
];

/// The blocks of [`POI_BLOCKS`] for which every state has a point of interest (`PoiTypes.BEEHIVE` matches all states of
/// both): a write over or with one of them is logged exactly, without modelling a per-state rule (WP5, bee nests).
pub const ALWAYS_POI_BLOCKS: &[&str] = &["minecraft:bee_nest", "minecraft:beehive"];

/// Blocks whose `getPostProcessPos` is the position itself (`Blocks.postProcessSelf`).
pub const POST_PROCESS_SELF: &[&str] = &["minecraft:brown_mushroom", "minecraft:red_mushroom"];
/// Blocks whose `getPostProcessPos` is the position above (`Blocks.postProcessAbove`).
pub const POST_PROCESS_ABOVE: &[&str] = &["minecraft:soul_sand", "minecraft:magma_block"];

/// Default state of the blocks with properties that the implemented features name by their bare block name (the
/// image has no default-state column). Every other block with properties declines when it is needed.
pub const DEFAULT_PROPERTIES: &[(&str, &[(&str, &str)])] = &[
    ("minecraft:redstone_ore", &[("lit", "false")]),
    ("minecraft:deepslate_redstone_ore", &[("lit", "false")]),
    ("minecraft:infested_deepslate", &[("axis", "y")]),
    ("minecraft:grass_block", &[("snowy", "false")]),
    ("minecraft:water", &[("level", "0")]),
    ("minecraft:lava", &[("level", "0")]),
];

/// Bits of [`WorldTables::flags`].
pub mod flag {
    /// `BlockState.isAir()` (air, cave air, void air).
    pub const AIR: u8 = 1;
    /// `BlockState.hasBlockEntity()`.
    pub const BLOCK_ENTITY: u8 = 2;
    /// The block has a state with a point of interest.
    pub const POI_BLOCK: u8 = 4;
    /// `getPostProcessPos` is the position.
    pub const POST_SELF: u8 = 8;
    /// `getPostProcessPos` is the position above.
    pub const POST_ABOVE: u8 = 16;
    /// Every state of the block has a point of interest (a subset of [`POI_BLOCK`]).
    pub const POI_ALWAYS: u8 = 32;
}

/// Per-state tables the world needs for writes (shared between the environment and the worlds built from it).
#[derive(Debug)]
pub struct WorldTables {
    /// One byte of [`flag`] bits per global state id.
    pub flags: Vec<u8>,
    /// Per state: bit `k` set when heightmap type `k` counts the state. `None` when the image lacks the tags.
    pub hm_masks: Option<Vec<u8>>,
    pub air: u16,
    pub void_air: u16,
}

impl WorldTables {
    #[inline]
    pub fn is_air(&self, state: u16) -> bool {
        self.flags.get(usize::from(state)).is_some_and(|f| f & flag::AIR != 0)
    }
}
