//! `BlockState.canSurvive` for the block classes the WP6 feature bodies can place, keyed by class name. A class that
//! overrides `canSurvive` but is not modelled here is [`Rule::Unsupported`]: a feature that could place such a state
//! compiles to "missing" (never a guess).
//!
// mirror-of: net.minecraft.world.level.block.VegetationBlock
// mirror-of: net.minecraft.world.level.block.AzaleaBlock
// mirror-of: net.minecraft.world.level.block.DryVegetationBlock
// mirror-of: net.minecraft.world.level.block.CactusFlowerBlock
// mirror-of: net.minecraft.world.level.block.DoublePlantBlock
// mirror-of: net.minecraft.world.level.block.TallSeagrassBlock
// mirror-of: net.minecraft.world.level.block.SmallDripleafBlock
// mirror-of: net.minecraft.world.level.block.SeagrassBlock
// mirror-of: net.minecraft.world.level.block.SeaPickleBlock
// mirror-of: net.minecraft.world.level.block.LilyPadBlock
// mirror-of: net.minecraft.world.level.block.LeafLitterBlock
// mirror-of: net.minecraft.world.level.block.CarpetBlock
// mirror-of: net.minecraft.world.level.block.MossyCarpetBlock
// mirror-of: net.minecraft.world.level.block.HangingRootsBlock
// mirror-of: net.minecraft.world.level.block.SporeBlossomBlock
// mirror-of: net.minecraft.world.level.block.BaseCoralPlantTypeBlock
// mirror-of: net.minecraft.world.level.block.BaseCoralWallFanBlock

use super::common::{
    collision_up_empty, face_sturdy, info_at, is_water_at, is_water_fluid, is_water_source_type, prop, state_at,
    SUPPORT_CENTER, SUPPORT_FULL,
};
use crate::features::dir::Direction;
use crate::features::exec::env::{BlockSet, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::world::WorldView;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;

/// Which tag `VegetationBlock.mayPlaceOn` tests for a class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Vegetation,
    Azalea,
    DryVegetation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    /// The class does not override `canSurvive` (always true).
    Always,
    /// `VegetationBlock.canSurvive`: `mayPlaceOn(below)` with the class's tag.
    Below(Support),
    /// `CactusFlowerBlock`: the below state is in `support_override_cactus_flower` or has a CENTER sturdy UP face.
    CactusFlower,
    /// `LilyPadBlock`: (the fluid below is in `supports_lily_pad` fluids or the block below in the block tag) and the
    /// fluid at the plant's own position is empty.
    LilyPad,
    /// `MushroomBlock`: `overrides_mushroom_light_requirement` below, or `getRawBrightness < 13` and a solid-render below.
    Mushroom,
    /// `SeagrassBlock` mayPlaceOn: sturdy UP and not in `cannot_support_seagrass`.
    Seagrass,
    /// `SeaPickleBlock`: below has a collision UP face or is sturdy UP.
    SeaPickle,
    /// `DoublePlantBlock` (and `TallFlowerBlock`): UPPER needs the same block LOWER below, LOWER the vegetation rule.
    DoublePlant,
    /// `TallSeagrassBlock`.
    TallSeagrass,
    /// `SmallDripleafBlock`.
    SmallDripleaf,
    /// `LeafLitterBlock`: below is sturdy UP.
    LeafLitter,
    /// `CarpetBlock`: below is not air.
    Carpet,
    /// `MossyCarpetBlock`.
    MossyCarpet,
    /// `HangingRootsBlock`: above is sturdy DOWN.
    HangingRoots,
    /// `SporeBlossomBlock`.
    SporeBlossom,
    /// `BaseCoralPlantBlock` / `BaseCoralFanBlock`: below is sturdy UP.
    CoralBelow,
    /// `BaseCoralWallFanBlock`: the block opposite to `facing` is sturdy towards `facing`.
    CoralWall,
    /// A class that overrides `canSurvive` and is not modelled (the class name).
    Unsupported(String),
}

impl Rule {
    /// The rule of a block class. `overrides` is the FMET verdict (`None` = class unknown to the table).
    pub fn of_class(class: &str, overrides: Option<bool>) -> Self {
        if overrides == Some(false) {
            return Self::Always;
        }
        match class {
            "BushBlock"
            | "TallGrassBlock"
            | "FlowerBlock"
            | "EyeblossomBlock"
            | "FireflyBushBlock"
            | "FlowerBedBlock"
            | "SweetBerryBushBlock"
            | "SaplingBlock" => Self::Below(Support::Vegetation),
            "AzaleaBlock" => Self::Below(Support::Azalea),
            "DryVegetationBlock" | "ShortDryGrassBlock" | "TallDryGrassBlock" => Self::Below(Support::DryVegetation),
            "CactusFlowerBlock" => Self::CactusFlower,
            "LilyPadBlock" => Self::LilyPad,
            "MushroomBlock" => Self::Mushroom,
            "SeagrassBlock" => Self::Seagrass,
            "SeaPickleBlock" => Self::SeaPickle,
            "DoublePlantBlock" | "TallFlowerBlock" => Self::DoublePlant,
            "TallSeagrassBlock" => Self::TallSeagrass,
            "SmallDripleafBlock" => Self::SmallDripleaf,
            "LeafLitterBlock" => Self::LeafLitter,
            "CarpetBlock" => Self::Carpet,
            "MossyCarpetBlock" => Self::MossyCarpet,
            "HangingRootsBlock" => Self::HangingRoots,
            "SporeBlossomBlock" => Self::SporeBlossom,
            "CoralPlantBlock" | "CoralFanBlock" | "BaseCoralPlantBlock" | "BaseCoralFanBlock" => Self::CoralBelow,
            "CoralWallFanBlock" | "BaseCoralWallFanBlock" => Self::CoralWall,
            other => Self::Unsupported(other.to_owned()),
        }
    }
}

fn tag_has(set: &Option<BlockSet>, block: u32, what: &str) -> Res<bool> {
    match set {
        Some(s) => Ok(s.contains(block)),
        None => Err(ExecError::Registry(format!(
            "block tag {what} is not baked into the image"
        ))),
    }
}

/// `VegetationBlock.canSurvive(state, level, pos)` = `mayPlaceOn(level.getBlockState(below), level, below)`.
fn below_rule(ctx: &FeatureCtx<'_>, support: Support, pos: BlockPos) -> Res<bool> {
    let below = info_at(ctx, pos.below())?;
    let tags = &ctx.env.veg.tags;
    match support {
        Support::Vegetation => tag_has(&tags.supports_vegetation, below.block, "supports_vegetation"),
        Support::Azalea => tag_has(&tags.supports_azalea, below.block, "supports_azalea"),
        Support::DryVegetation => tag_has(&tags.supports_dry_vegetation, below.block, "supports_dry_vegetation"),
    }
}

/// `BlockState.canSurvive(level, pos)` of `state` placed at `pos` (the state is not in the world yet).
pub fn can_survive(ctx: &FeatureCtx<'_>, state: StateId, pos: BlockPos) -> Res<bool> {
    let env = ctx.env;
    let info = env.state(state)?;
    let rule = env
        .veg
        .rules
        .get(info.block as usize)
        .ok_or_else(|| ExecError::Registry("block index outside the survive table".into()))?;
    let tags = &env.veg.tags;
    match rule {
        Rule::Always => Ok(true),
        Rule::Below(s) => below_rule(ctx, *s, pos),
        Rule::CactusFlower => {
            let below = info_at(ctx, pos.below())?;
            Ok((!mutant("survive-cactus-flower-no-override")
                && tag_has(
                    &tags.support_override_cactus_flower,
                    below.block,
                    "support_override_cactus_flower",
                )?)
                || face_sturdy(below, Direction::Up, SUPPORT_CENTER))
        }
        Rule::LilyPad => {
            let below_pos = pos.below();
            let at_below = info_at(ctx, below_pos)?;
            let at_pos = info_at(ctx, pos)?;
            // FluidTags.SUPPORTS_LILY_PAD = [minecraft:water] (the source type only); a fluid tag, built in
            let fluid_ok = if mutant("survive-lily-pad-allows-flowing") {
                is_water_fluid(env, at_below)
            } else {
                is_water_source_type(env, at_below)
            };
            let block_ok = tag_has(&tags.supports_lily_pad, at_below.block, "supports_lily_pad")?;
            // `(fluid below in the tag || block below in the tag) && fluid at the plant's own position is empty`
            Ok((fluid_ok || block_ok) && (at_pos.fluid == 0 || mutant("survive-lily-pad-fluid-above-ignored")))
        }
        Rule::Mushroom => {
            let below = info_at(ctx, pos.below())?;
            if tag_has(
                &tags.overrides_mushroom_light_requirement,
                below.block,
                "overrides_mushroom_light_requirement",
            )? {
                return Ok(true);
            }
            // LevelReader.getRawBrightness(pos, 0) < 13 in a chunk that has not been lit: see `raw_brightness`
            Ok(super::common::solid_render(below) && raw_brightness(ctx, pos)? < 13)
        }
        Rule::Seagrass => seagrass_support(ctx, pos),
        Rule::SeaPickle => {
            let below = info_at(ctx, pos.below())?;
            if mutant("survive-sea-pickle-sturdy-only") {
                return Ok(face_sturdy(below, Direction::Up, SUPPORT_FULL));
            }
            Ok(!collision_up_empty(below) || face_sturdy(below, Direction::Up, SUPPORT_FULL))
        }
        Rule::DoublePlant => {
            let upper = prop(env, state, "half") == Some("upper");
            if upper {
                double_upper(ctx, state, pos)
            } else {
                below_rule(ctx, Support::Vegetation, pos)
            }
        }
        Rule::TallSeagrass => {
            if prop(env, state, "half") == Some("upper") {
                return double_upper(ctx, state, pos);
            }
            let here = info_at(ctx, pos)?;
            Ok(seagrass_support(ctx, pos)?
                && (mutant("survive-tall-seagrass-no-water") || (is_water_fluid(env, here) && here.fluid_amount == 8)))
        }
        Rule::SmallDripleaf => {
            if prop(env, state, "half") == Some("upper") {
                return double_upper(ctx, state, pos);
            }
            let below = info_at(ctx, pos.below())?;
            if tag_has(&tags.supports_small_dripleaf, below.block, "supports_small_dripleaf")? {
                return Ok(true);
            }
            let here = info_at(ctx, pos)?;
            Ok(is_water_source_type(env, here) && below_rule(ctx, Support::Vegetation, pos)?)
        }
        Rule::LeafLitter => Ok(face_sturdy(
            info_at(ctx, pos.below())?,
            Direction::Up,
            if mutant("survive-leaf-litter-center") {
                SUPPORT_CENTER
            } else {
                SUPPORT_FULL
            },
        )),
        Rule::Carpet => Ok(if mutant("survive-carpet-needs-solid") {
            info_at(ctx, pos.below())?.solid()
        } else {
            !info_at(ctx, pos.below())?.is_air()
        }),
        Rule::MossyCarpet => {
            let below_pos = pos.below();
            let below_state = state_at(ctx, below_pos)?;
            let below = env.state(below_state)?;
            let base = prop(env, state, "bottom") == Some("true");
            if base && !mutant("survive-mossy-carpet-base-ignored") {
                Ok(!below.is_air())
            } else {
                Ok(below.block == info.block && prop(env, below_state, "bottom") == Some("true"))
            }
        }
        Rule::HangingRoots => Ok(if mutant("survive-hanging-roots-below") {
            face_sturdy(info_at(ctx, pos.below())?, Direction::Up, SUPPORT_FULL)
        } else {
            face_sturdy(info_at(ctx, pos.above())?, Direction::Down, SUPPORT_FULL)
        }),
        Rule::SporeBlossom => {
            let above = info_at(ctx, pos.above())?;
            Ok(face_sturdy(above, Direction::Down, SUPPORT_CENTER)
                && (mutant("survive-spore-blossom-allows-water") || !is_water_at(ctx, pos)?))
        }
        Rule::CoralBelow => Ok(face_sturdy(info_at(ctx, pos.below())?, Direction::Up, SUPPORT_FULL)),
        Rule::CoralWall => {
            let facing = match prop(env, state, "facing") {
                Some("north") => Direction::North,
                Some("south") => Direction::South,
                Some("west") => Direction::West,
                Some("east") => Direction::East,
                Some("up") => Direction::Up,
                Some("down") => Direction::Down,
                _ => return Err(ExecError::Config("wall coral without a facing".into())),
            };
            let support = if mutant("survive-coral-wall-ignores-facing") {
                pos.below()
            } else {
                pos.relative(facing.opposite())
            };
            Ok(face_sturdy(info_at(ctx, support)?, facing, SUPPORT_FULL))
        }
        Rule::Unsupported(class) => Err(ExecError::Unsupported(format!("canSurvive of block class {class}"))),
    }
}

/// `DoublePlantBlock.canSurvive` for the UPPER half: the block below is the same block in its LOWER half.
fn double_upper(ctx: &FeatureCtx<'_>, state: StateId, pos: BlockPos) -> Res<bool> {
    let below_state = state_at(ctx, pos.below())?;
    let below = ctx.env.state(below_state)?;
    let me = ctx.env.state(state)?;
    if mutant("survive-double-upper-ignores-block") {
        return Ok(prop(ctx.env, below_state, "half") == Some("lower"));
    }
    Ok(below.block == me.block && prop(ctx.env, below_state, "half") == Some("lower"))
}

/// `SeagrassBlock.mayPlaceOn` of the below state (the same body in `TallSeagrassBlock`).
fn seagrass_support(ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
    let below = info_at(ctx, pos.below())?;
    let cannot = tag_has(
        &ctx.env.veg.tags.cannot_support_seagrass,
        below.block,
        "cannot_support_seagrass",
    )?;
    Ok(face_sturdy(below, Direction::Up, SUPPORT_FULL) && (!cannot || mutant("survive-seagrass-ignores-tag")))
}

/// `LevelReader.getRawBrightness(pos, 0)` during the FEATURES status of a window without lit chunks (the job declines
/// windows beyond `INITIALIZE_LIGHT`). `WorldGenRegion` forwards to the real level's light engine,
/// which has no data for a column that was never lit: block light is 0 and sky light is 15 at every y (probe:
/// `FeaturesSynthProbe263`, fixture `wp6/light-probe.txt`: 15 at all 383 y of 54 columns, and the same histogram over every
/// real read of the oracle runs, `FEATURES_RAW_BRIGHTNESS`), so the answer is `max(0, 15 - 0) = 15`. A position outside the
/// build height is not part of the probe and declines. Initialized windows validate this branch before commit.
pub fn raw_brightness(ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<i32> {
    if mutant("wp6-mushroom-brightness-zero") {
        return Ok(0);
    }
    let min = ctx.world.min_y();
    if i64::from(pos.y) < i64::from(min) || i64::from(pos.y) >= i64::from(min) + i64::from(ctx.world.height()) {
        return Err(ExecError::Unsupported(
            "getRawBrightness outside the build height".into(),
        ));
    }
    ctx.world.record_brightness_read(pos, false);
    Ok(15)
}
