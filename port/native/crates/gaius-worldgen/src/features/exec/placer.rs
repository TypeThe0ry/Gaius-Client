//! `FeaturePlacer`: the iterative, depth-first application of a placement list.
//!
//! mirror-of: net.minecraft.world.level.levelgen.placement.FeaturePlacer

use super::placement::{Modifier, PlacedProgram, PlacementContext};
use super::stats::ExecStats;
use super::{budget, ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

/// The `Feature.place` callback: receives the shared random source and the position, returns whether it placed.
pub type PlaceCallback<'a, R> = &'a mut dyn FnMut(&mut R, BlockPos) -> Res<bool>;

pub struct FeaturePlacer;

impl FeaturePlacer {
    /// `FeaturePlacer.place(placed, random, origin, checkBiome)`: with an empty list the feature is applied at the
    /// origin; otherwise the explicit stack pops the last position, runs its modifier, pushes the outputs in
    /// reverse (so the first output is processed first) and, after the last modifier, applies the feature to every
    /// output in order, OR-ing the results without short-circuit. `ctx.top_feature` selects `placeWithBiomeCheck`.
    pub fn place<R: BitRandom>(
        ctx: &PlacementContext<'_>,
        rng: &mut R,
        program: &PlacedProgram,
        origin: BlockPos,
        cb: PlaceCallback<'_, R>,
    ) -> Res<bool> {
        Self::place_modifiers(ctx, rng, &program.modifiers, origin, cb)
    }

    pub fn place_modifiers<R: BitRandom>(
        ctx: &PlacementContext<'_>,
        rng: &mut R,
        mods: &[Modifier],
        origin: BlockPos,
        cb: PlaceCallback<'_, R>,
    ) -> Res<bool> {
        if mods.is_empty() {
            return cb(rng, origin);
        }
        let mut placed = false;
        let mut stack: Vec<(BlockPos, usize)> = vec![(origin, 0)];
        let mut modified: Vec<BlockPos> = Vec::new();
        let mut pops = 0usize;
        let mut applied = 0usize;
        loop {
            let next = if mutant("placer-breadth-first") {
                if stack.is_empty() {
                    None
                } else {
                    Some(stack.remove(0))
                }
            } else {
                stack.pop()
            };
            let Some((pos, index)) = next else { break };
            pops += 1;
            if pops > budget::PLACER_POPS {
                return Err(ExecError::Budget("placer pops"));
            }
            modified.clear();
            mods[index].apply(ctx, rng, pos, &mut modified)?;
            if let Some(st) = ctx.stats {
                let k = mods[index].kind();
                ExecStats::bump(&st.modifier_calls[k], 1);
                ExecStats::bump(&st.modifier_outputs[k], modified.len() as u64);
            }
            let next_index = index + 1;
            if next_index < mods.len() {
                if stack.len() + modified.len() > budget::PLACER_POPS {
                    return Err(ExecError::Budget("placer stack"));
                }
                if mutant("placer-forward-push") {
                    for &q in &modified {
                        stack.push((q, next_index));
                    }
                } else {
                    for &q in modified.iter().rev() {
                        stack.push((q, next_index));
                    }
                }
            } else {
                applied += modified.len();
                if applied > budget::PLACER_POPS {
                    return Err(ExecError::Budget("placer applications"));
                }
                for &q in &modified {
                    placed |= cb(rng, q)?;
                }
            }
        }
        Ok(placed)
    }
}
