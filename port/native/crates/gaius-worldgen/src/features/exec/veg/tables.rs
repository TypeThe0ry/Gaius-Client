//! Per-environment tables of the WP6 features, built once from the decoded image: the default state of every block
//! (the baked `DEFAULT_STATE` flag), the `canSurvive` rule of every block class and the block tags the survive rules
//! and feature bodies test. Everything here is derived data; a missing tag or flag leaves the entry unusable
//! (an error when a feature needs it), never silently wrong.

use super::survive::Rule;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};

/// FBLK state flag bits added by WP6 (see `WorldgenFeatureExport263`): bit 7 `Block.defaultBlockState()`, bits 8..13
/// `Block.isShapeFullBlock(state.getFaceOcclusionShape(face))` for DOWN, UP, NORTH, SOUTH, WEST, EAST, bit 14
/// `BlockState.isSolidRender()` and bit 15 "the collision shape has no UP face".
pub const FLAG_DEFAULT_STATE: u64 = 1 << 7;
pub const FLAG_FACE_OCCLUDES_BASE: u32 = 8;
pub const FLAG_SOLID_RENDER: u64 = 1 << 14;
pub const FLAG_COLLISION_UP_EMPTY: u64 = 1 << 15;

/// The tags the survive rules read (`None` when the image does not bake the tag).
#[derive(Clone, Debug, Default)]
pub struct VegTags {
    pub supports_vegetation: Option<BlockSet>,
    pub supports_azalea: Option<BlockSet>,
    pub supports_dry_vegetation: Option<BlockSet>,
    pub supports_small_dripleaf: Option<BlockSet>,
    pub support_override_cactus_flower: Option<BlockSet>,
    pub supports_lily_pad: Option<BlockSet>,
    pub cannot_support_seagrass: Option<BlockSet>,
    pub overrides_mushroom_light_requirement: Option<BlockSet>,
}

#[derive(Clone, Debug, Default)]
pub struct VegTables {
    /// Per block index: the default state, or `None` when the image has no flagged state for the block.
    pub defaults: Vec<Option<StateId>>,
    /// Per block index: the `canSurvive` rule of its class.
    pub rules: Vec<Rule>,
    pub tags: VegTags,
    /// Per block index: class kind used by `instanceof` tests of the feature bodies.
    pub kinds: Vec<BlockKind>,
}

/// The block classes the WP6 bodies test with `instanceof`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BlockKind {
    #[default]
    Other,
    /// `DoublePlantBlock` and its subclasses.
    DoublePlant,
    /// `MossyCarpetBlock`.
    MossyCarpet,
    /// `LiquidBlock`.
    Liquid,
    /// `MultifaceBlock` and its subclasses.
    Multiface,
    /// `LeavesBlock` and its subclasses.
    Leaves,
}

impl VegTables {
    pub fn build(env: &ExecEnv) -> Self {
        let blocks = &env.ir.blocks;
        let mut defaults = vec![None; blocks.blocks.len()];
        for (i, s) in env.states.iter().enumerate() {
            if s.flags & FLAG_DEFAULT_STATE != 0 {
                if let (Some(slot), Ok(id)) = (defaults.get_mut(s.block as usize), StateId::try_from(i)) {
                    if slot.is_none() {
                        *slot = Some(id);
                    }
                }
            }
        }
        let mut rules = Vec::with_capacity(blocks.blocks.len());
        let mut kinds = Vec::with_capacity(blocks.blocks.len());
        for b in &blocks.blocks {
            let overrides = env
                .ir
                .metadata
                .behavior_of(&b.class_name)
                .map(|row| row.overrides_can_survive());
            rules.push(Rule::of_class(&b.class_name, overrides));
            kinds.push(kind_of_class(&b.class_name));
        }
        let t = |name: &str| env.tag(name).ok().cloned();
        let tags = VegTags {
            supports_vegetation: t("minecraft:supports_vegetation"),
            supports_azalea: t("minecraft:supports_azalea"),
            supports_dry_vegetation: t("minecraft:supports_dry_vegetation"),
            supports_small_dripleaf: t("minecraft:supports_small_dripleaf"),
            support_override_cactus_flower: t("minecraft:support_override_cactus_flower"),
            supports_lily_pad: t("minecraft:supports_lily_pad"),
            cannot_support_seagrass: t("minecraft:cannot_support_seagrass"),
            overrides_mushroom_light_requirement: t("minecraft:overrides_mushroom_light_requirement"),
        };
        Self {
            defaults,
            rules,
            tags,
            kinds,
        }
    }
}

fn kind_of_class(class: &str) -> BlockKind {
    match class {
        "DoublePlantBlock" | "TallFlowerBlock" | "TallSeagrassBlock" | "SmallDripleafBlock" => BlockKind::DoublePlant,
        "MossyCarpetBlock" => BlockKind::MossyCarpet,
        "LiquidBlock" => BlockKind::Liquid,
        "MultifaceBlock" | "MultifaceSpreadeableBlock" | "GlowLichenBlock" | "SculkVeinBlock" => BlockKind::Multiface,
        "LeavesBlock" | "MangroveLeavesBlock" | "TintedParticleLeavesBlock" | "UntintedParticleLeavesBlock" => {
            BlockKind::Leaves
        }
        _ => BlockKind::Other,
    }
}

/// Fork A baker bits (see `WorldgenFeatureExport263`): bit 48 `Block.isFaceFull(collisionShape, UP)` (snow layer
/// support) and bits 49..54 per face (DOWN, UP, NORTH, SOUTH, WEST, EAST) of `MultifaceBlock.canAttachTo`:
/// `isFaceFull(supportShape, face) || isFaceFull(collisionShape, face)`.
pub const FLAG_COLLISION_UP_FULL: u64 = 1 << 48;
pub const FLAG_CAN_ATTACH_BASE: u32 = 49;
