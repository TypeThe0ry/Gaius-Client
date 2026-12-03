//! `BlockColumnFeature`: stacked layers of a provider's blocks growing along a direction until a predicate fails.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.BlockColumnFeature

use super::bsp::Bsp;
use super::Compiled;
use crate::features::dir::Direction;
use crate::features::exec::cfg::{cfg, Cfg};
use crate::features::exec::env::ExecEnv;
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::ore::coordinate_overflow;
use crate::features::exec::predicate::{direction_from_name, Pred};
use crate::features::exec::providers::IntProv;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// Upper bound of the blocks of one column (a world is 384 high).
const MAX_COLUMN_BLOCKS: i64 = 4096;

#[derive(Clone, Debug)]
pub struct BlockColumn {
    direction: Direction,
    allowed: Pred,
    prioritize_tip: bool,
    layers: Vec<(IntProv, Bsp)>,
}

pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Compiled<BlockColumn>> {
    let Value::List(items) = c.req("layers")? else {
        return Err(ExecError::Config("layers must be a list".into()));
    };
    let mut layers = Vec::with_capacity(items.len());
    for item in items {
        let l = cfg(item, "block column layer")?;
        let height = IntProv::compile_in_range(l.req("height")?, 0, i32::MAX)?;
        match Bsp::compile(env, l.req("provider")?)? {
            Ok(p) => layers.push((height, p)),
            Err(m) => return Ok(Err(m)),
        }
    }
    if layers.is_empty() {
        return Err(ExecError::Config("block column without layers".into()));
    }
    Ok(Ok(BlockColumn {
        direction: direction_from_name(c.str("direction")?)?,
        allowed: Pred::compile(env, c.req("allowed_placement")?)?,
        // a required field of the codec (`Codec.BOOL.fieldOf`): vanilla rejects a configuration without it
        prioritize_tip: match c.req("prioritize_tip")? {
            Value::Bool(b) => *b,
            _ => return Err(ExecError::Config("prioritize_tip: expected bool".into())),
        },
        layers,
    }))
}

/// `BlockColumnFeature.truncate(heights, total, blockedAt, prioritizeTip)`: removes the `total - blockedAt` blocks
/// that do not fit, from the first layer on when the tip is prioritised and from the last layer otherwise.
fn truncate(heights: &mut [i32], total: i32, blocked_at: i32, prioritize_tip: bool) {
    let mut excess = total - blocked_at;
    let prioritize_tip = prioritize_tip != mutant("column-truncate-reversed");
    let step: isize = if prioritize_tip { 1 } else { -1 };
    let mut i: isize = if prioritize_tip { 0 } else { heights.len() as isize - 1 };
    let end: isize = if prioritize_tip { heights.len() as isize } else { -1 };
    while i != end && excess > 0 {
        let h = heights[i as usize];
        let take = h.min(excess);
        excess -= take;
        heights[i as usize] -= take;
        i += step;
    }
}

impl BlockColumn {
    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        let mut heights = vec![0i32; self.layers.len()];
        let mut total = 0i32;
        for (i, (height, _)) in self.layers.iter().enumerate() {
            heights[i] = height.sample(rng)?;
            total = total.wrapping_add(heights[i]);
        }
        // vanilla would walk billions of positions for such a column (a region write outside the write zone just returns
        // false); the kernel declines instead of looping: a real column never exceeds the height of the world
        if heights.iter().map(|h| i64::from(*h)).sum::<i64>() > MAX_COLUMN_BLOCKS {
            return Err(ExecError::Budget("block column length"));
        }
        if total == 0 || (crate::features::random::mutant("audit6-column-total-le1") && total == 1) {
            return Ok(false);
        }
        let step = self.direction.step();
        let start = if mutant("column-test-starts-at-origin") {
            origin
        } else {
            origin.relative(self.direction)
        };
        let mut probe = start;
        let mut k = 0i32;
        while k < total {
            if !self.allowed.test(&ctx.pctx, probe)? {
                truncate(&mut heights, total, k, self.prioritize_tip);
                break;
            }
            probe = BlockPos::new(
                probe.x.checked_add(step.x).ok_or_else(coordinate_overflow)?,
                probe.y.checked_add(step.y).ok_or_else(coordinate_overflow)?,
                probe.z.checked_add(step.z).ok_or_else(coordinate_overflow)?,
            );
            k += 1;
        }
        let mut at = origin;
        for (i, (_, provider)) in self.layers.iter().enumerate() {
            let h = heights[i];
            if h == 0 {
                continue;
            }
            for _ in 0..h {
                let state = provider.state(ctx, rng, at)?;
                ctx.set_block(&*rng, at, state, if mutant("column-flags-three") { 3 } else { 2 })?;
                at = BlockPos::new(
                    at.x.checked_add(step.x).ok_or_else(coordinate_overflow)?,
                    at.y.checked_add(step.y).ok_or_else(coordinate_overflow)?,
                    at.z.checked_add(step.z).ok_or_else(coordinate_overflow)?,
                );
            }
        }
        Ok(true)
    }
}
