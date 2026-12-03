//! `SimpleBlockFeature`: place the state of a provider if it can survive, handling double plants.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.SimpleBlockFeature
// mirror-of: net.minecraft.world.level.block.DoublePlantBlock

use super::bsp::Bsp;
use super::carpet::Carpet;
use super::common::{bool_name, info_at, is_water_at, prop, state_at, try_with_prop, with_prop};
use super::survive::can_survive;
use super::tables::BlockKind;
use super::Compiled;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::world::TickKind;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

#[derive(Clone, Debug)]
pub struct SimpleBlock {
    provider: Bsp,
    schedule_tick: bool,
    /// `MossyCarpetBlock.placeAt` of the pale moss carpet (present when the provider can yield it).
    carpet: Option<Carpet>,
}

pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Compiled<SimpleBlock>> {
    let schedule_tick = c.bool_or("schedule_tick", mutant("simple-block-default-tick"))?;
    let provider = match Bsp::compile(env, c.req("to_place")?)? {
        Ok(p) => p,
        Err(m) => return Ok(Err(m)),
    };
    // every state the provider can yield must have a modelled `canSurvive` and place routine
    let mut states = Vec::new();
    provider.possible_states(&mut states);
    let mut carpet = None;
    for s in states {
        let info = env.state(s)?;
        if let super::survive::Rule::Unsupported(class) = &env.veg.rules[info.block as usize] {
            return Ok(Err(format!("canSurvive of {class}")));
        }
        if env.veg.kinds[info.block as usize] == BlockKind::MossyCarpet {
            match Carpet::compile(env)? {
                Some(c) => carpet = Some(c),
                None => {
                    return Ok(Err(
                        "MossyCarpetBlock.placeAt (the region random is not yet oracle-verified, see veg::carpet)"
                            .into(),
                    ))
                }
            }
        }
    }
    Ok(Ok(SimpleBlock {
        provider,
        schedule_tick,
        carpet,
    }))
}

/// `DoublePlantBlock.copyWaterloggedFrom(level, pos, state)`.
fn copy_waterlogged(ctx: &FeatureCtx<'_>, pos: BlockPos, state: StateId) -> Res<StateId> {
    if prop(ctx.env, state, "waterlogged").is_some() {
        let water = is_water_at(ctx, pos)?;
        with_prop(ctx.env, state, "waterlogged", bool_name(water))
            .ok_or_else(|| ExecError::Config("waterlogged property".into()))
    } else {
        Ok(state)
    }
}

/// `DoublePlantBlock.placeAt(level, state, pos, flags)`.
pub fn place_double_plant(
    ctx: &FeatureCtx<'_>,
    rng: &impl BitRandom,
    state: StateId,
    pos: BlockPos,
    flags: i32,
) -> Res<()> {
    let above = pos.above();
    let lower = try_with_prop(ctx.env, state, "half", "lower");
    let lower = copy_waterlogged(ctx, pos, lower)?;
    ctx.set_block(rng, pos, lower, flags)?;
    if mutant("simple-block-double-plant-lower-only") {
        return Ok(());
    }
    let upper = try_with_prop(ctx.env, state, "half", "upper");
    let upper = copy_waterlogged(ctx, above, upper)?;
    ctx.set_block(rng, above, upper, flags)?;
    Ok(())
}

impl SimpleBlock {
    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        let Some(state) = self.provider.optional_state(ctx, rng, pos)? else {
            return Ok(false);
        };
        if !can_survive(ctx, state, pos)? && !mutant("simple-block-ignores-survive") {
            return Ok(false);
        }
        let env = ctx.env;
        let info = env.state(state)?;
        if env.veg.kinds[info.block as usize] == BlockKind::DoublePlant {
            let above_state = state_at(ctx, pos.above())?;
            let above = env.state(above_state)?;
            // `above.isAir() || (state.getFluidState().equals(above.getFluidState()) && above.canBeReplaced())`
            let same_fluid = info.fluid == above.fluid && info.fluid_amount == above.fluid_amount;
            let ok = above.is_air() || (same_fluid && above.replaceable());
            if !ok && !mutant("simple-block-double-plant-ignores-above") {
                return Ok(false);
            }
            place_double_plant(ctx, rng, state, pos, 2)?;
        } else if let (BlockKind::MossyCarpet, Some(carpet)) = (env.veg.kinds[info.block as usize], &self.carpet) {
            carpet.place_at(ctx, &*rng, pos, 2)?;
        } else {
            ctx.set_block(rng, pos, state, 2)?;
        }
        if self.schedule_tick && !mutant("simple-block-tick-skipped") {
            // `level.scheduleTick(pos, level.getBlockState(pos).getBlock(), 1)`
            let placed = info_at(ctx, pos)?;
            let id = env.ir.blocks.blocks[placed.block as usize].registry_id
                + u32::from(crate::features::random::mutant("audit6-simple-tick-id-plus1"));
            ctx.world.schedule_tick(TickKind::Block, id, pos)?;
        }
        Ok(true)
    }
}
