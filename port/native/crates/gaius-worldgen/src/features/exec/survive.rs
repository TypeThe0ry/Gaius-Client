//! `BlockState.canSurvive` for the block classes behind the `would_survive` predicates of the overworld closure.
//!
//! mirror-of: net.minecraft.world.level.block.VegetationBlock
//! mirror-of: net.minecraft.world.level.block.SaplingBlock
//! mirror-of: net.minecraft.world.level.block.MangrovePropaguleBlock
//! mirror-of: net.minecraft.world.level.block.FireflyBushBlock
//! mirror-of: net.minecraft.world.level.block.SugarCaneBlock
//! mirror-of: net.minecraft.world.level.block.CactusBlock
//!
//! Contract: none of these bodies reads light. They read the block state (and the fluid state of the block state)
//! at `pos`'s neighbours only: below for the vegetation family, above for the propagule's hanging variant and the
//! cactus, the four horizontal neighbours for the cactus and, one below, for sugar cane.

use super::env::{BlockSet, ExecEnv, FluidSet};
use super::placement::PlacementContext;
use super::stats::ExecStats;
use super::{ExecError, Res};
use crate::features::dir::Direction;
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::value::Value;

/// Tags the survive rules test. Block tags come from `FTAG`; the two fluid tags are built in (see `ExecEnv`).
#[derive(Clone, Debug)]
pub struct SurviveTags {
    supports_vegetation: BlockSet,
    supports_cactus: BlockSet,
    supports_sugar_cane: BlockSet,
    supports_sugar_cane_adjacently: BlockSet,
    supports_mangrove_propagule: BlockSet,
    supports_hanging_mangrove_propagule: BlockSet,
    lava: FluidSet,
    sugar_cane_adjacent_fluids: FluidSet,
}

impl SurviveTags {
    pub fn resolve(env: &ExecEnv) -> Res<Self> {
        Ok(Self {
            supports_vegetation: env.tag("minecraft:supports_vegetation")?.clone(),
            supports_cactus: env.tag("minecraft:supports_cactus")?.clone(),
            supports_sugar_cane: env.tag("minecraft:supports_sugar_cane")?.clone(),
            supports_sugar_cane_adjacently: env.tag("minecraft:supports_sugar_cane_adjacently")?.clone(),
            supports_mangrove_propagule: env.tag("minecraft:supports_mangrove_propagule")?.clone(),
            supports_hanging_mangrove_propagule: env.tag("minecraft:supports_hanging_mangrove_propagule")?.clone(),
            lava: env.fluid_tag("minecraft:lava")?,
            sugar_cane_adjacent_fluids: env.fluid_tag("minecraft:supports_sugar_cane_adjacently")?,
        })
    }
}

/// Which `canSurvive` body a block class runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurviveKind {
    /// `VegetationBlock.canSurvive`: the block below is in `supports_vegetation` (saplings, firefly bush).
    Vegetation,
    /// `DoublePlantBlock.canSurvive`: UPPER needs the same block LOWER below; LOWER uses vegetation support.
    DoublePlant {
        upper: bool,
    },
    /// `TallSeagrassBlock.canSurvive`: UPPER uses the double-plant rule; LOWER also needs full water at its position.
    TallSeagrass {
        upper: bool,
    },
    /// `MangrovePropaguleBlock.canSurvive`: hanging checks the block above, otherwise `mayPlaceOn` its own tag.
    MangrovePropagule,
    SugarCane,
    Cactus,
    /// The class does not override `canSurvive`: the base answer is always true.
    Always,
}

/// The state tested by a `would_survive` predicate: its block, the survive body of its class and the only own
/// property any of those bodies reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurviveState {
    pub block: u32,
    pub kind: SurviveKind,
    /// `hanging` of a mangrove propagule. The image has no per-block default state, so a bare block name means
    /// the vanilla default (`hanging=false`); an explicit `Properties.hanging` overrides it.
    pub hanging: bool,
}

fn first_state(env: &ExecEnv, block: u32) -> u32 {
    env.states.iter().position(|s| s.block == block).unwrap_or(0) as u32
}

impl SurviveState {
    pub fn compile(env: &ExecEnv, value: &Value) -> Res<Self> {
        let (block, props) = env.block_state_ref(value)?;
        let class = env.ir.blocks.blocks[block as usize].class_name.as_str();
        let overrides = env
            .ir
            .state_behavior(first_state(env, block))
            .map(|row| row.overrides_can_survive());
        let kind = match class {
            _ if overrides == Some(false) => SurviveKind::Always,
            "SaplingBlock" | "FireflyBushBlock" | "BushBlock" | "DryVegetationBlock" => SurviveKind::Vegetation,
            "DoublePlantBlock" | "TallFlowerBlock" => SurviveKind::DoublePlant {
                upper: props.iter().any(|(k, v)| k == "half" && v == "upper"),
            },
            "TallSeagrassBlock" => SurviveKind::TallSeagrass {
                upper: props.iter().any(|(k, v)| k == "half" && v == "upper"),
            },
            "MangrovePropaguleBlock" => SurviveKind::MangrovePropagule,
            "SugarCaneBlock" => SurviveKind::SugarCane,
            "CactusBlock" => SurviveKind::Cactus,
            other => {
                return Err(ExecError::Unsupported(format!(
                    "canSurvive of block class {other} ({})",
                    env.ir.blocks.blocks[block as usize].name
                )))
            }
        };
        let hanging = props.iter().any(|(k, v)| k == "hanging" && v == "true");
        Ok(Self { block, kind, hanging })
    }
}

impl SurviveKind {
    /// Keep the historical five-row execution counters stable; the two double-plant kinds are vegetation bodies.
    fn stats_index(self) -> usize {
        match self {
            Self::Vegetation | Self::DoublePlant { .. } | Self::TallSeagrass { .. } => 0,
            Self::MangrovePropagule => 1,
            Self::SugarCane => 2,
            Self::Cactus => 3,
            Self::Always => 4,
        }
    }
}

/// The extension point for later work packages: `canSurvive` of one resolved state at a position.
pub trait SurviveRules {
    fn can_survive(&self, ctx: &PlacementContext<'_>, state: &SurviveState, pos: BlockPos) -> Res<bool>;
}

/// The bodies of the 26.3 classes listed in [`SurviveKind`].
#[derive(Clone, Copy, Debug, Default)]
pub struct VanillaSurvive;

impl SurviveRules for VanillaSurvive {
    fn can_survive(&self, ctx: &PlacementContext<'_>, st: &SurviveState, pos: BlockPos) -> Res<bool> {
        let result = self.evaluate(ctx, st, pos)?;
        if let Some(stats) = ctx.stats {
            let k = st.kind.stats_index();
            ExecStats::bump(
                if result {
                    &stats.survive_true[k]
                } else {
                    &stats.survive_false[k]
                },
                1,
            );
        }
        Ok(result)
    }
}

impl VanillaSurvive {
    fn evaluate(&self, ctx: &PlacementContext<'_>, st: &SurviveState, pos: BlockPos) -> Res<bool> {
        if st.kind == SurviveKind::Always {
            return Ok(true);
        }
        let tags = ctx.env.survive.as_ref().map_err(Clone::clone)?;
        match st.kind {
            SurviveKind::Always => Ok(true),
            SurviveKind::Vegetation => vegetation(ctx, &tags.supports_vegetation, pos),
            SurviveKind::DoublePlant { upper } => {
                if upper {
                    double_plant_upper(ctx, st.block, pos)
                } else {
                    vegetation(ctx, &tags.supports_vegetation, pos)
                }
            }
            SurviveKind::TallSeagrass { upper } => {
                if upper {
                    double_plant_upper(ctx, st.block, pos)
                } else {
                    tall_seagrass_lower(ctx, pos)
                }
            }
            SurviveKind::MangrovePropagule => {
                if st.hanging {
                    Ok(tags
                        .supports_hanging_mangrove_propagule
                        .contains(ctx.state(pos.above())?.block))
                } else {
                    // SaplingBlock.canSurvive -> mayPlaceOn(below) with the propagule's own tag
                    vegetation(ctx, &tags.supports_mangrove_propagule, pos)
                }
            }
            SurviveKind::SugarCane => {
                let below = pos.below();
                let below_state = *ctx.state(below)?;
                if below_state.block == st.block {
                    return Ok(true);
                }
                if tags.supports_sugar_cane.contains(below_state.block) {
                    for dir in HORIZONTAL {
                        let n = below.relative(dir);
                        let s = *ctx.state(n)?;
                        if tags.sugar_cane_adjacent_fluids.contains(s.fluid)
                            || (!mutant("audit-cane-skip-adjacent-block-tag")
                                && tags.supports_sugar_cane_adjacently.contains(s.block))
                        {
                            return Ok(true);
                        }
                    }
                }
                Ok(false)
            }
            SurviveKind::Cactus => {
                for dir in HORIZONTAL {
                    let s = *ctx.state(pos.relative(dir))?;
                    if s.solid() || tags.lava.contains(s.fluid) {
                        return Ok(false);
                    }
                }
                let below = *ctx.state(pos.below())?;
                if below.block == st.block || tags.supports_cactus.contains(below.block) {
                    Ok(!ctx.state(pos.above())?.liquid())
                } else {
                    Ok(false)
                }
            }
        }
    }
}

/// `Direction.Plane.HORIZONTAL` iteration order.
const HORIZONTAL: [Direction; 4] = [Direction::North, Direction::East, Direction::South, Direction::West];

fn vegetation(ctx: &PlacementContext<'_>, supports: &BlockSet, pos: BlockPos) -> Res<bool> {
    let below = ctx.state(pos.below())?;
    if mutant("would-survive-ignores-tag") {
        // mutant: any non-air block supports the plant
        return Ok(!below.is_air());
    }
    Ok(supports.contains(below.block))
}

/// `DoublePlantBlock.canSurvive` for the UPPER half: below must be this block's LOWER half.
fn double_plant_upper(ctx: &PlacementContext<'_>, block: u32, pos: BlockPos) -> Res<bool> {
    let below = ctx.state(pos.below())?;
    Ok(below.block == block
        && super::veg::common::prop(ctx.env, ctx.world.state_id(pos.below())?, "half") == Some("lower"))
}

/// `TallSeagrassBlock.canSurvive` for the LOWER half: its superclass support rule plus a full water block at `pos`.
fn tall_seagrass_lower(ctx: &PlacementContext<'_>, pos: BlockPos) -> Res<bool> {
    let below = ctx.state(pos.below())?;
    let cannot =
        ctx.env.veg.tags.cannot_support_seagrass.as_ref().ok_or_else(|| {
            ExecError::Registry("block tag cannot_support_seagrass is not baked into the image".into())
        })?;
    let supports = below.face_sturdy_full(Direction::Up as usize) && !cannot.contains(below.block);
    let here = ctx.state(pos)?;
    Ok(supports && super::veg::common::is_water_source_type(ctx.env, here) && here.fluid_amount == 8)
}
