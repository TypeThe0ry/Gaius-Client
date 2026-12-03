//! `FallenTreeFeature`: a stump and a fallen log with decorators.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.FallenTreeFeature

use super::decorator::{Deco, DecoContext, Dp};
use super::prov::Prov;
use super::shared::{self, Lvl, PosExt, TreeShared};
use crate::features::dir::{Direction, Plane};
use crate::features::exec::cfg::Cfg;
use crate::features::exec::disk::mark_above_for_post_processing;
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::providers::{next_bounded, IntProv};
use crate::features::exec::{ExecError, Res};
use crate::features::jdkhash::{stable_sort_y, JdkHashSet};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;
use crate::features::value::Value;

#[derive(Clone, Debug)]
pub struct FallenCfg {
    trunk_provider: Prov,
    log_length: IntProv,
    stump: Vec<Deco>,
    log: Vec<Deco>,
    sh: TreeShared,
}

impl FallenCfg {
    pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        let list = |key: &str| -> Res<Vec<Deco>> {
            match c.req(key)? {
                Value::List(items) => items.iter().map(|v| Deco::compile(env, v)).collect(),
                _ => Err(ExecError::Config(format!("{key} must be a list"))),
            }
        };
        Ok(Self {
            trunk_provider: Prov::compile(env, c.req("trunk_provider")?)?,
            log_length: IntProv::compile_in_range(c.req("log_length")?, 0, 16)?,
            stump: list("stump_decorators")?,
            log: list("log_decorators")?,
            sh: TreeShared::new(env)?,
        })
    }
}

fn axis_name(d: Direction) -> &'static str {
    match d {
        Direction::Down | Direction::Up => "y",
        Direction::North | Direction::South => "z",
        Direction::West | Direction::East => "x",
    }
}

fn is_over_solid_ground(lv: &Lvl<'_>, pos: BlockPos) -> Res<bool> {
    Ok(lv.info(pos.below())?.face_sturdy_full(Direction::Up as usize))
}

fn may_place_on(lv: &Lvl<'_>, pos: BlockPos) -> Res<bool> {
    Ok(lv.valid_tree_pos(pos)? && is_over_solid_ground(lv, pos)?)
}

/// `FallenTreeFeature.placeLogBlock`: `setBlockAndUpdate` (flags 3), then `markAboveForPostProcessing`.
fn place_log_block<R: BitRandom>(
    cfg: &FallenCfg,
    lv: &Lvl<'_>,
    rng: &mut R,
    pos: BlockPos,
    axis: Option<&str>,
) -> Res<()> {
    let mut state: StateId = cfg.trunk_provider.state(lv, rng, pos)?;
    if let Some(axis) = axis {
        if shared::has_prop(lv.env(), state, "axis") {
            state = shared::with_prop(lv.env(), state, "axis", axis)?;
        }
    }
    lv.f.set_block(&*rng, pos, state, 3)?;
    mark_above_for_post_processing(lv.f, pos)
}

fn decorate_logs<R: BitRandom>(lv: &Lvl<'_>, rng: &mut R, set: &JdkHashSet<BlockPos>, decorators: &[Deco]) -> Res<()> {
    if decorators.is_empty() {
        return Ok(());
    }
    let mut logs: Vec<BlockPos> = set.iter().cloned().collect();
    stable_sort_y(&mut logs, |p| p.y);
    let cx = DecoContext {
        logs,
        leaves: Vec::new(),
        roots: Vec::new(),
    };
    let mut dp = Dp {
        lv: *lv,
        rng,
        deco: None,
    };
    for d in decorators {
        d.place(&mut dp, &cx)?;
    }
    Ok(())
}

/// `FallenTreeFeature.place`.
pub fn place_fallen<R: BitRandom>(cfg: &FallenCfg, f: &FeatureCtx<'_>, rng: &mut R, origin: BlockPos) -> Res<bool> {
    let lv = Lvl { f, sh: &cfg.sh };
    // placeStump
    place_log_block(cfg, &lv, rng, origin, None)?;
    let mut stump = JdkHashSet::new();
    stump.insert(origin);
    decorate_logs(&lv, rng, &stump, &cfg.stump)?;
    let dir = Plane::Horizontal.get_random_direction(rng);
    let len = cfg
        .log_length
        .sample(rng)?
        .wrapping_sub(if mutant("fallen-length-minus-two") { 1 } else { 2 });
    let step = 2i32.wrapping_add(next_bounded(rng, if mutant("fallen-step-draw") { 3 } else { 2 })?);
    let s = dir.step();
    let mut pos = BlockPos::new(
        origin.x.wrapping_add(s.x.wrapping_mul(step)),
        origin.y,
        origin.z.wrapping_add(s.z.wrapping_mul(step)),
    );
    // setGroundHeightForFallenLogStartPos
    pos = pos.up(1);
    for _ in 0..if mutant("fallen-ground-search") { 5 } else { 6 } {
        if may_place_on(&lv, pos)? {
            break;
        }
        pos = pos.below();
    }
    // canPlaceEntireFallenLog
    let mut gap = 0;
    let mut cursor = pos;
    let mut can = true;
    for _ in 0..len.max(0) {
        if !lv.valid_tree_pos(cursor)? {
            can = false;
            break;
        }
        if !is_over_solid_ground(&lv, cursor)? {
            gap += 1;
            if gap > if mutant("fallen-gap-limit") { 3 } else { 2 } {
                can = false;
                break;
            }
        } else {
            gap = 0;
        }
        cursor = cursor.relative(dir);
    }
    if can {
        // placeFallenLog: the cursor was restored to the start of the log
        let mut set = JdkHashSet::new();
        let axis = axis_name(dir);
        let mut at = pos;
        for _ in 0..len.max(0) {
            place_log_block(cfg, &lv, rng, at, Some(axis))?;
            set.insert(at);
            at = at.relative(dir);
        }
        if set.counters().tie_break_hit {
            return Err(ExecError::Unsupported(
                "hash set tie break (identity hash order)".into(),
            ));
        }
        decorate_logs(&lv, rng, &set, &cfg.log)?;
    }
    Ok(true)
}
