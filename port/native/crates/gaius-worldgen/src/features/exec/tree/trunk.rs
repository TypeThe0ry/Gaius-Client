//! Trunk placers.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.TrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.StraightTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.ForkingTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.GiantTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.MegaJungleTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.DarkOakTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.FancyTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.FancyTrunkPlacer$FoliageCoords
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.BendingTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.UpwardsBranchingTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.CherryTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.PoplarTrunkPlacer

use super::foliage::Attach;
use super::place::{SetKind, P};
use super::shared::{self, Lvl, PosExt};
use crate::features::dir::{Direction, Plane};
use crate::features::exec::cfg::{cfg, type_name, Cfg};
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::providers::{next_bounded, IntProv};
use crate::features::exec::{ExecError, Res};
use crate::features::hostmath::Math;
use crate::features::mth;
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;

/// `TrunkPlacer.trunkPlacerParts`: `base_height` 0..=32, `height_rand_a` and `height_rand_b` 0..=24.
#[derive(Clone, Copy, Debug)]
pub struct TrunkBase {
    pub base_height: i32,
    pub rand_a: i32,
    pub rand_b: i32,
}

impl TrunkBase {
    fn compile(c: &Cfg<'_>) -> Res<Self> {
        let field = |key: &str, hi: i32| -> Res<i32> {
            let v = c.i32(key)?;
            if !(0..=hi).contains(&v) {
                return Err(ExecError::Config(format!(
                    "{}.{key}: {v} is outside 0..={hi}",
                    c.what()
                )));
            }
            Ok(v)
        };
        Ok(Self {
            base_height: field("base_height", 32)?,
            rand_a: field("height_rand_a", 24)?,
            rand_b: field("height_rand_b", 24)?,
        })
    }
}

#[derive(Clone, Debug)]
pub struct CherryCfg {
    branch_count: IntProv,
    horizontal_length: IntProv,
    start: (i32, i32),
    second_start: (i32, i32),
    end_offset: IntProv,
}

#[derive(Clone, Debug)]
pub struct UpwardsCfg {
    steps: IntProv,
    probability: f32,
    length: IntProv,
    can_grow_through: BlockSet,
}

#[derive(Clone, Debug)]
pub enum Trunk {
    Straight(TrunkBase),
    Forking(TrunkBase),
    Giant(TrunkBase),
    MegaJungle(TrunkBase),
    DarkOak(TrunkBase),
    Fancy(TrunkBase),
    Bending {
        base: TrunkBase,
        min_height_for_leaves: i32,
        bend_length: IntProv,
    },
    Upwards {
        base: TrunkBase,
        cfg: Box<UpwardsCfg>,
    },
    Cherry {
        base: TrunkBase,
        cfg: Box<CherryCfg>,
    },
    Poplar {
        base: TrunkBase,
        above_branches: IntProv,
        branch_amount: IntProv,
    },
}

/// `UniformInt` as a direct codec (`min_inclusive`, `max_inclusive`, no `type`).
fn uniform_direct(c: &Cfg<'_>, key: &str) -> Res<(i32, i32)> {
    let u = cfg(c.req(key)?, key)?;
    let (min, max) = (u.i32("min_inclusive")?, u.i32("max_inclusive")?);
    if max < min {
        return Err(ExecError::Config(format!(
            "{key}: max_inclusive is below min_inclusive"
        )));
    }
    Ok((min, max))
}

impl Trunk {
    pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        const POSITIVE_MAX: i32 = i32::MAX / 2;
        let base = || TrunkBase::compile(c);
        Ok(match type_name(c)? {
            "straight_trunk_placer" => Self::Straight(base()?),
            "forking_trunk_placer" => Self::Forking(base()?),
            "giant_trunk_placer" => Self::Giant(base()?),
            "mega_jungle_trunk_placer" => Self::MegaJungle(base()?),
            "dark_oak_trunk_placer" => Self::DarkOak(base()?),
            "fancy_trunk_placer" => Self::Fancy(base()?),
            "bending_trunk_placer" => {
                let min_height = c.i32_or("min_height_for_leaves", 1)?;
                if !(1..=32).contains(&min_height) {
                    return Err(ExecError::Config("min_height_for_leaves".into()));
                }
                Self::Bending {
                    base: base()?,
                    min_height_for_leaves: min_height,
                    bend_length: IntProv::compile_in_range(c.req("bend_length")?, 1, 64)?,
                }
            }
            "upwards_branching_trunk_placer" => {
                let probability = c.f32("place_branch_per_log_probability")?;
                if !(0.0..=1.0).contains(&probability) {
                    return Err(ExecError::Config("place_branch_per_log_probability".into()));
                }
                Self::Upwards {
                    base: base()?,
                    cfg: Box::new(UpwardsCfg {
                        steps: IntProv::compile_in_range(c.req("extra_branch_steps")?, 1, POSITIVE_MAX)?,
                        probability,
                        length: IntProv::compile_in_range(c.req("extra_branch_length")?, 0, POSITIVE_MAX)?,
                        can_grow_through: env.block_set(c.req("can_grow_through")?)?,
                    }),
                }
            }
            "cherry_trunk_placer" => {
                let start = uniform_direct(c, "branch_start_offset_from_top")?;
                let span = start
                    .1
                    .checked_sub(start.0)
                    .ok_or_else(|| ExecError::Config("branch_start_offset_from_top range overflows i32".into()))?;
                if span < 1 {
                    return Err(ExecError::Config(
                        "Need at least 2 blocks variation for the branch starts to fit both branches".into(),
                    ));
                }
                Self::Cherry {
                    base: base()?,
                    cfg: Box::new(CherryCfg {
                        branch_count: IntProv::compile_in_range(c.req("branch_count")?, 1, 3)?,
                        horizontal_length: IntProv::compile_in_range(c.req("branch_horizontal_length")?, 0, 32)?,
                        start,
                        second_start: (start.0, start.1 - 1),
                        end_offset: IntProv::compile_in_range(c.req("branch_end_offset_from_top")?, -16, 16)?,
                    }),
                }
            }
            "poplar_trunk_placer" => Self::Poplar {
                base: base()?,
                above_branches: IntProv::compile_in_range(c.req("trunk_height_above_branches")?, 0, 8)?,
                branch_amount: IntProv::compile_in_range(c.req("branch_amount")?, 1, 4)?,
            },
            other => return Err(ExecError::Unsupported(format!("trunk placer {other}"))),
        })
    }

    fn base(&self) -> &TrunkBase {
        match self {
            Self::Straight(b)
            | Self::Forking(b)
            | Self::Giant(b)
            | Self::MegaJungle(b)
            | Self::DarkOak(b)
            | Self::Fancy(b) => b,
            Self::Bending { base, .. }
            | Self::Upwards { base, .. }
            | Self::Cherry { base, .. }
            | Self::Poplar { base, .. } => base,
        }
    }

    /// `TrunkPlacer.getTreeHeight`.
    pub fn tree_height<R: BitRandom>(&self, rng: &mut R) -> Res<i32> {
        let b = self.base();
        let a = next_bounded(rng, b.rand_a.wrapping_add(1))?;
        let c = next_bounded(rng, b.rand_b.wrapping_add(1))?;
        Ok(b.base_height.wrapping_add(a).wrapping_add(c))
    }

    /// `TrunkPlacer.validTreePos`, overridden by the upwards branching placer (`can_grow_through`).
    pub fn valid_tree_pos(&self, lv: &Lvl<'_>, pos: BlockPos) -> Res<bool> {
        if lv.valid_tree_pos(pos)? {
            return Ok(true);
        }
        match self {
            Self::Upwards { cfg, .. } => Ok(cfg.can_grow_through.contains(lv.info(pos)?.block)),
            _ => Ok(false),
        }
    }

    /// `TrunkPlacer.placeTrunk(level, setter, random, freeTreeHeight, origin, config)`.
    pub fn place_trunk<R: BitRandom>(&self, p: &mut P<'_, R>, free: i32, origin: BlockPos) -> Res<Vec<Attach>> {
        match self {
            Self::Straight(_) => {
                p.place_below_trunk(SetKind::Trunk, origin.below())?;
                for i in 0..free {
                    p.place_log(SetKind::Trunk, origin.offset(0, i, 0))?;
                }
                Ok(vec![Attach::new(origin.offset(0, free, 0), 0, false)])
            }
            Self::Forking(_) => forking(p, free, origin),
            Self::Giant(_) => giant(p, free, origin),
            Self::MegaJungle(_) => mega_jungle(p, free, origin),
            Self::DarkOak(_) => dark_oak(p, free, origin),
            Self::Fancy(_) => fancy(p, free, origin),
            Self::Bending {
                min_height_for_leaves,
                bend_length,
                ..
            } => bending(p, free, origin, *min_height_for_leaves, bend_length),
            Self::Upwards { cfg, .. } => upwards(p, free, origin, cfg),
            Self::Cherry { cfg, .. } => cherry(p, free, origin, cfg),
            Self::Poplar {
                above_branches,
                branch_amount,
                ..
            } => poplar(p, free, origin, above_branches, branch_amount),
        }
    }
}

fn axis_name(d: Direction) -> &'static str {
    match d {
        Direction::Down | Direction::Up => "y",
        Direction::North | Direction::South => "z",
        Direction::West | Direction::East => "x",
    }
}

/// `BlockState.trySetValue(RotatedPillarBlock.AXIS, axis)`: unchanged when the block has no such property.
fn try_axis(env: &ExecEnv, state: StateId, axis: &str) -> Res<StateId> {
    if shared::has_prop(env, state, "axis") {
        shared::with_prop(env, state, "axis", axis)
    } else {
        Ok(state)
    }
}

fn forking<R: BitRandom>(p: &mut P<'_, R>, free: i32, origin: BlockPos) -> Res<Vec<Attach>> {
    p.place_below_trunk(SetKind::Trunk, origin.below())?;
    let mut list = Vec::new();
    let dir = Plane::Horizontal.get_random_direction(&mut *p.rng);
    let branch_start = free
        .wrapping_sub(next_bounded(&mut *p.rng, 4)?)
        .wrapping_sub(if mutant("trunk-forking-branch-start") { 0 } else { 1 });
    let mut branch_len = 3i32.wrapping_sub(next_bounded(&mut *p.rng, 3)?);
    let (mut x, mut z) = (origin.x, origin.z);
    let mut end_y: Option<i32> = None;
    for i in 0..free {
        let y = origin.y.wrapping_add(i);
        if i >= branch_start && branch_len > 0 {
            x = x.wrapping_add(dir.step().x);
            z = z.wrapping_add(dir.step().z);
            branch_len -= 1;
        }
        if p.place_log(SetKind::Trunk, BlockPos::new(x, y, z))? {
            end_y = Some(y.wrapping_add(1));
        }
    }
    if let Some(ey) = end_y {
        list.push(Attach::new(BlockPos::new(x, ey, z), 1, false));
    }
    x = origin.x;
    z = origin.z;
    let dir2 = Plane::Horizontal.get_random_direction(&mut *p.rng);
    if dir2 != dir || mutant("trunk-forking-same-direction") {
        let start = branch_start.wrapping_sub(next_bounded(&mut *p.rng, 2)?).wrapping_sub(1);
        let mut len = 1i32.wrapping_add(next_bounded(&mut *p.rng, 3)?);
        let mut end_y: Option<i32> = None;
        let mut yy = start;
        while yy < free && len > 0 {
            if yy >= 1 {
                let y = origin.y.wrapping_add(yy);
                x = x.wrapping_add(dir2.step().x);
                z = z.wrapping_add(dir2.step().z);
                if p.place_log(SetKind::Trunk, BlockPos::new(x, y, z))? {
                    end_y = Some(y.wrapping_add(1));
                }
            }
            yy += 1;
            len -= 1;
        }
        if let Some(ey) = end_y {
            list.push(Attach::new(BlockPos::new(x, ey, z), 0, false));
        }
    }
    Ok(list)
}

fn giant<R: BitRandom>(p: &mut P<'_, R>, free: i32, origin: BlockPos) -> Res<Vec<Attach>> {
    let below = origin.below();
    p.place_below_trunk(SetKind::Trunk, below)?;
    p.place_below_trunk(SetKind::Trunk, below.east())?;
    p.place_below_trunk(SetKind::Trunk, below.south())?;
    p.place_below_trunk(SetKind::Trunk, below.south().east())?;
    for i in 0..free {
        p.place_log_if_free(SetKind::Trunk, origin.offset(0, i, 0))?;
        if i < free - if mutant("trunk-giant-top-layer") { 0 } else { 1 } {
            p.place_log_if_free(SetKind::Trunk, origin.offset(1, i, 0))?;
            p.place_log_if_free(SetKind::Trunk, origin.offset(1, i, 1))?;
            p.place_log_if_free(SetKind::Trunk, origin.offset(0, i, 1))?;
        }
    }
    Ok(vec![Attach::new(origin.up(free), 0, true)])
}

fn mega_jungle<R: BitRandom>(p: &mut P<'_, R>, free: i32, origin: BlockPos) -> Res<Vec<Attach>> {
    let mut list = giant(p, free, origin)?;
    let mut branch_y = free.wrapping_sub(2).wrapping_sub(next_bounded(&mut *p.rng, 4)?);
    while branch_y > free / 2 {
        let angle = p.rng.next_float() * 6.2831855f32;
        let (mut dx, mut dz) = (0i32, 0i32);
        for i in 0..5 {
            dx = (1.5f32 + mth::cos(f64::from(angle)) * i as f32) as i32;
            dz = (1.5f32 + mth::sin(f64::from(angle)) * i as f32) as i32;
            let pos = origin.offset(dx, branch_y.wrapping_sub(3).wrapping_add(i / 2), dz);
            p.place_log(SetKind::Trunk, pos)?;
        }
        list.push(Attach::new(origin.offset(dx, branch_y, dz), -2, false));
        branch_y = branch_y.wrapping_sub(
            if mutant("trunk-mega-jungle-branch-step") {
                3i32
            } else {
                2i32
            }
            .wrapping_add(next_bounded(&mut *p.rng, 4)?),
        );
    }
    Ok(list)
}

fn dark_oak<R: BitRandom>(p: &mut P<'_, R>, free: i32, origin: BlockPos) -> Res<Vec<Attach>> {
    let mut list = Vec::new();
    let below = origin.below();
    p.place_below_trunk(SetKind::Trunk, below)?;
    p.place_below_trunk(SetKind::Trunk, below.east())?;
    p.place_below_trunk(SetKind::Trunk, below.south())?;
    p.place_below_trunk(SetKind::Trunk, below.south().east())?;
    let dir = Plane::Horizontal.get_random_direction(&mut *p.rng);
    let bend_start = free.wrapping_sub(next_bounded(&mut *p.rng, 4)?);
    let mut bend_len = 2i32.wrapping_sub(next_bounded(&mut *p.rng, 3)?);
    let (ox, oy, oz) = (origin.x, origin.y, origin.z);
    let (mut x, mut z) = (ox, oz);
    let top_y = oy.wrapping_add(free).wrapping_sub(1);
    for i in 0..free {
        if i >= bend_start && bend_len > 0 {
            x = x.wrapping_add(dir.step().x);
            z = z.wrapping_add(dir.step().z);
            bend_len -= 1;
        }
        let pos = BlockPos::new(x, oy.wrapping_add(i), z);
        if p.lv.is_air_or_leaves(pos)? {
            p.place_log(SetKind::Trunk, pos)?;
            p.place_log(SetKind::Trunk, pos.east())?;
            p.place_log(SetKind::Trunk, pos.south())?;
            p.place_log(SetKind::Trunk, pos.east().south())?;
        }
    }
    list.push(Attach::new(BlockPos::new(x, top_y, z), 0, true));
    for dx in -1..=2 {
        for dz in -1..=2 {
            if (0..=1).contains(&dx) && (0..=1).contains(&dz) {
                continue;
            }
            if next_bounded(&mut *p.rng, 3)? > 0 {
                continue;
            }
            let n = next_bounded(&mut *p.rng, 3)?.wrapping_add(2);
            for k in 0..n {
                p.place_log(
                    SetKind::Trunk,
                    BlockPos::new(
                        ox.wrapping_add(dx),
                        top_y.wrapping_sub(k).wrapping_sub(1),
                        oz.wrapping_add(dz),
                    ),
                )?;
            }
            list.push(Attach::new(
                BlockPos::new(ox.wrapping_add(dx), top_y, oz.wrapping_add(dz)),
                0,
                false,
            ));
        }
    }
    Ok(list)
}

/// `FancyTrunkPlacer.treeShape`.
fn tree_shape(tree_height: i32, y: i32) -> f32 {
    if (y as f32)
        < (tree_height as f32)
            * if mutant("trunk-fancy-shape-cutoff") {
                0.4f32
            } else {
                0.3f32
            }
    {
        return -1.0;
    }
    let half = tree_height as f32 / 2.0f32;
    let d = half - y as f32;
    let mut v = mth::sqrt(half * half - d * d);
    if d == 0.0 {
        v = half;
    } else if d.abs() >= half {
        return 0.0;
    }
    v * 0.5f32
}

fn fancy_steps(d: BlockPos) -> i32 {
    d.x.wrapping_abs().max(d.y.wrapping_abs().max(d.z.wrapping_abs()))
}

/// `FancyTrunkPlacer.getLogAxis`.
fn fancy_axis(start: BlockPos, pos: BlockPos) -> &'static str {
    let dx = pos.x.wrapping_sub(start.x).wrapping_abs();
    let dz = pos.z.wrapping_sub(start.z).wrapping_abs();
    let m = dx.max(dz);
    if m > 0 {
        if dx == m {
            "x"
        } else {
            "z"
        }
    } else {
        "y"
    }
}

/// `FancyTrunkPlacer.makeLimb`.
fn fancy_limb<R: BitRandom>(p: &mut P<'_, R>, start: BlockPos, end: BlockPos, place: bool) -> Res<bool> {
    if !place && start == end {
        return Ok(true);
    }
    let d = end.offset(start.x.wrapping_neg(), start.y.wrapping_neg(), start.z.wrapping_neg());
    let steps = fancy_steps(d);
    let (fx, fy, fz) = (
        d.x as f32 / steps as f32,
        d.y as f32 / steps as f32,
        d.z as f32 / steps as f32,
    );
    let mut i = 0i32;
    while i <= steps {
        let pos = start.offset(
            mth::floor_f32(0.5f32 + i as f32 * fx),
            mth::floor_f32(0.5f32 + i as f32 * fy),
            mth::floor_f32(0.5f32 + i as f32 * fz),
        );
        if place {
            let axis = fancy_axis(start, pos);
            let env = p.lv.env();
            p.place_log_with(SetKind::Trunk, pos, |_, s| try_axis(env, s, axis))?;
        } else if !p.is_free(pos)? {
            return Ok(false);
        }
        i += 1;
    }
    Ok(true)
}

fn fancy_trim(height: i32, local_y: i32) -> bool {
    f64::from(local_y) >= f64::from(height) * if mutant("trunk-fancy-trim") { 0.25 } else { 0.2 }
}

fn fancy<R: BitRandom>(p: &mut P<'_, R>, free: i32, origin: BlockPos) -> Res<Vec<Attach>> {
    let height = free.wrapping_add(2);
    let trunk_height = mth::floor(f64::from(height) * 0.618);
    p.place_below_trunk(SetKind::Trunk, origin.below())?;
    let ratio = f64::from(1i32) * f64::from(height) / 13.0;
    let clusters = 1i32.min(mth::floor(1.382 + Math::pow(ratio, 2.0)));
    let branch_base_limit = origin.y.wrapping_add(trunk_height);
    let mut y = height.wrapping_sub(5);
    // (attachment, branch base y)
    let mut coords: Vec<(Attach, i32)> = vec![(Attach::new(origin.up(y), 0, false), branch_base_limit)];
    while y >= 0 {
        let shape = tree_shape(height, y);
        if shape >= 0.0 {
            for _ in 0..clusters {
                let len = 1.0 * f64::from(shape) * (f64::from(p.rng.next_float()) + 0.328);
                let angle = f64::from(p.rng.next_float() * 2.0f32) * std::f64::consts::PI;
                let dx = len * Math::sin(angle) + 0.5;
                let dz = len * Math::cos(angle) + 0.5;
                let tip = origin.offset(mth::floor(dx), y.wrapping_sub(1), mth::floor(dz));
                let top = tip.up(5);
                if fancy_limb(p, tip, top, false)? {
                    let ox = origin.x.wrapping_sub(tip.x);
                    let oz = origin.z.wrapping_sub(tip.z);
                    let base = f64::from(tip.y)
                        - Math::sqrt(f64::from(ox.wrapping_mul(ox).wrapping_add(oz.wrapping_mul(oz)))) * 0.381;
                    let base_y = if base > f64::from(branch_base_limit) {
                        branch_base_limit
                    } else {
                        base as i32
                    };
                    let start = BlockPos::new(origin.x, base_y, origin.z);
                    if fancy_limb(p, start, tip, false)? {
                        coords.push((Attach::new(tip, 0, false), start.y));
                    }
                }
            }
        }
        y -= 1;
    }
    fancy_limb(p, origin, origin.up(trunk_height), true)?;
    // makeBranches
    for (att, base) in &coords {
        let start = BlockPos::new(origin.x, *base, origin.z);
        if start != att.pos && fancy_trim(height, base.wrapping_sub(origin.y)) {
            fancy_limb(p, start, att.pos, true)?;
        }
    }
    let mut out = Vec::new();
    for (att, base) in &coords {
        if fancy_trim(height, base.wrapping_sub(origin.y)) {
            out.push(*att);
        }
    }
    Ok(out)
}

fn bending<R: BitRandom>(
    p: &mut P<'_, R>,
    free: i32,
    origin: BlockPos,
    min_height_for_leaves: i32,
    bend_length: &IntProv,
) -> Res<Vec<Attach>> {
    let dir = Plane::Horizontal.get_random_direction(&mut *p.rng);
    let last = free.wrapping_sub(1);
    let mut pos = origin;
    p.place_below_trunk(SetKind::Trunk, pos.below())?;
    let mut list = Vec::new();
    let mut i = 0i32;
    while i <= last {
        if i.wrapping_add(1)
            >= last.wrapping_add(next_bounded(
                &mut *p.rng,
                if mutant("trunk-bending-bend-draw") { 3 } else { 2 },
            )?)
        {
            pos = pos.relative(dir);
        }
        if p.lv.valid_tree_pos(pos)? {
            p.place_log(SetKind::Trunk, pos)?;
        }
        if i >= min_height_for_leaves + i32::from(mutant("trunk-bending-leaf-start")) {
            list.push(Attach::new(pos, 0, false));
        }
        pos = pos.above();
        i += 1;
    }
    let bend = bend_length.sample(&mut *p.rng)?;
    let mut j = 0i32;
    while j <= bend {
        if p.lv.valid_tree_pos(pos)? {
            p.place_log(SetKind::Trunk, pos)?;
        }
        list.push(Attach::new(pos, 0, false));
        pos = pos.relative(dir);
        j += 1;
    }
    Ok(list)
}

fn upwards<R: BitRandom>(p: &mut P<'_, R>, free: i32, origin: BlockPos, cfg: &UpwardsCfg) -> Res<Vec<Attach>> {
    let mut list = Vec::new();
    for i in 0..free {
        let y = origin.y.wrapping_add(i);
        let pos = BlockPos::new(origin.x, y, origin.z);
        if p.place_log(SetKind::Trunk, pos)? && i < free - 1 && p.rng.next_float() < cfg.probability {
            let dir = Plane::Horizontal.get_random_direction(&mut *p.rng);
            let len = cfg.length.sample(&mut *p.rng)?;
            let second = cfg.length.sample(&mut *p.rng)?;
            let branch_len = 0i32.max(len.wrapping_sub(second).wrapping_sub(1));
            let steps = cfg.steps.sample(&mut *p.rng)?;
            upwards_branch(p, free, &mut list, pos, y, dir, branch_len, steps)?;
        }
        if i == free - 1 {
            list.push(Attach::new(
                BlockPos::new(origin.x, y.wrapping_add(1), origin.z),
                0,
                false,
            ));
        }
    }
    Ok(list)
}

#[allow(clippy::too_many_arguments)]
fn upwards_branch<R: BitRandom>(
    p: &mut P<'_, R>,
    free: i32,
    list: &mut Vec<Attach>,
    mut cursor: BlockPos,
    y: i32,
    dir: Direction,
    branch_len: i32,
    mut steps: i32,
) -> Res<()> {
    let mut top = y.wrapping_add(branch_len);
    let (mut x, mut z) = (cursor.x, cursor.z);
    let mut k = branch_len;
    while k < free && steps > 0 {
        if k >= 1 {
            let yy = y.wrapping_add(k);
            x = x.wrapping_add(dir.step().x);
            z = z.wrapping_add(dir.step().z);
            top = yy;
            cursor = BlockPos::new(x, yy, z);
            if p.place_log(SetKind::Trunk, cursor)? {
                top = top.wrapping_add(1);
            }
            list.push(Attach::new(cursor, 0, false));
        }
        k += 1;
        steps -= 1;
    }
    if top.wrapping_sub(y) > 1 {
        let at = BlockPos::new(x, top, z);
        list.push(Attach::new(at, 0, false));
        list.push(Attach::new(at.offset(0, -2, 0), 0, false));
    }
    Ok(())
}

fn cherry<R: BitRandom>(p: &mut P<'_, R>, free: i32, origin: BlockPos, cfg: &CherryCfg) -> Res<Vec<Attach>> {
    let uniform = |r: &mut R, (min, max): (i32, i32)| -> Res<i32> {
        Ok(next_bounded(r, max.wrapping_sub(min).wrapping_add(1))?.wrapping_add(min))
    };
    p.place_below_trunk(SetKind::Trunk, origin.below())?;
    let first = 0i32.max(free.wrapping_sub(1).wrapping_add(uniform(&mut *p.rng, cfg.start)?));
    let mut second = 0i32.max(
        free.wrapping_sub(1)
            .wrapping_add(uniform(&mut *p.rng, cfg.second_start)?),
    );
    if second >= first {
        second += 1;
    }
    let branches = cfg.branch_count.sample(&mut *p.rng)?;
    let three = branches == 3;
    let two_or_more = branches >= 2;
    let trunk_height = if three {
        free
    } else if two_or_more {
        first.max(second).wrapping_add(1)
    } else {
        first.wrapping_add(1)
    };
    for i in 0..trunk_height {
        p.place_log(SetKind::Trunk, origin.up(i))?;
    }
    let mut list = Vec::new();
    if three {
        list.push(Attach::new(origin.up(trunk_height), 0, false));
    }
    let dir = Plane::Horizontal.get_random_direction(&mut *p.rng);
    let a = cherry_branch(p, cfg, free, origin, dir, first, first < trunk_height - 1)?;
    list.push(a);
    if two_or_more {
        let b = cherry_branch(p, cfg, free, origin, dir.opposite(), second, second < trunk_height - 1)?;
        list.push(b);
    }
    Ok(list)
}

fn cherry_branch<R: BitRandom>(
    p: &mut P<'_, R>,
    cfg: &CherryCfg,
    free: i32,
    origin: BlockPos,
    dir: Direction,
    start_offset: i32,
    flag: bool,
) -> Res<Attach> {
    // the axis modifier closes over the first branch direction; the opposite direction has the same axis
    let mut cursor = origin.offset(0, start_offset, 0);
    let end_y = free.wrapping_sub(1).wrapping_add(cfg.end_offset.sample(&mut *p.rng)?);
    let at_top = flag || end_y < start_offset;
    let h_len = cfg
        .horizontal_length
        .sample(&mut *p.rng)?
        .wrapping_add(i32::from(at_top));
    let end_pos = BlockPos::new(
        origin.x.wrapping_add(dir.step().x.wrapping_mul(h_len)),
        origin.y.wrapping_add(dir.step().y.wrapping_mul(h_len)),
        origin.z.wrapping_add(dir.step().z.wrapping_mul(h_len)),
    )
    .up(end_y);
    let n = if at_top { 2 } else { 1 };
    let axis = axis_name(dir);
    for _ in 0..n {
        cursor = cursor.relative(dir);
        p.place_log_with(SetKind::Trunk, cursor, |s, st| try_axis(s.lv.env(), st, axis))?;
    }
    let vdir = if end_pos.y > cursor.y {
        Direction::Up
    } else {
        Direction::Down
    };
    loop {
        let dist = cursor.x.wrapping_sub(end_pos.x).wrapping_abs()
            + cursor.y.wrapping_sub(end_pos.y).wrapping_abs()
            + cursor.z.wrapping_sub(end_pos.z).wrapping_abs();
        if dist == 0 {
            break;
        }
        let frac = end_pos.y.wrapping_sub(cursor.y).wrapping_abs() as f32 / dist as f32;
        let vertical = p.rng.next_float() < frac;
        cursor = cursor.relative(if vertical { vdir } else { dir });
        if vertical {
            p.place_log(SetKind::Trunk, cursor)?;
        } else {
            p.place_log_with(SetKind::Trunk, cursor, |s, st| try_axis(s.lv.env(), st, axis))?;
        }
    }
    Ok(Attach::new(end_pos.above(), 0, false))
}

fn poplar<R: BitRandom>(
    p: &mut P<'_, R>,
    free: i32,
    origin: BlockPos,
    above: &IntProv,
    amount: &IntProv,
) -> Res<Vec<Attach>> {
    p.place_below_trunk(SetKind::Trunk, origin.below())?;
    let branch_y = free.wrapping_sub(above.sample(&mut *p.rng)?);
    for i in 0..free {
        p.place_log(SetKind::Trunk, origin.up(i))?;
        let dirs: Vec<Direction> = Direction::all_shuffled(&mut *p.rng)
            .into_iter()
            .filter(|d| d.axis().is_horizontal())
            .collect();
        if branch_y.wrapping_sub(1) == i {
            let n = amount.sample(&mut *p.rng)?;
            for j in 0..n {
                let d = *dirs
                    .get(j as usize)
                    .ok_or_else(|| ExecError::Bound("poplar branch amount exceeds the directions".into()))?;
                let axis = axis_name(d);
                p.place_log_with(SetKind::Trunk, origin.up(i).relative(d), |s, st| {
                    try_axis(s.lv.env(), st, axis)
                })?;
            }
        }
    }
    Ok(vec![Attach::new(origin.up(branch_y), 0, false)])
}
