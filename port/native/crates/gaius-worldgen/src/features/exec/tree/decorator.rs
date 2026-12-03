//! Tree decorators and the `TreeDecorator.Context`.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.TreeDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.TreeDecorator$Context
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.BeehiveDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.LeaveVineDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.TrunkVineDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.CocoaDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.AlterGroundDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.AttachedToLeavesDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.AttachedToLogsDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.PlaceOnGroundDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.PaleMossDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.CreakingHeartDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.ShelfMushroomDecorator
// mirror-of: net.minecraft.util.Util

use crate::features::random::mutant;
use std::collections::HashSet;

use super::place::Sets;
use super::prov::Prov;
use super::shared::{self, Lvl, PosExt, StateInfoExt};
use crate::features::dir::{Axis, Direction, Plane};
use crate::features::exec::cfg::{cfg, type_name, Cfg};
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::{FeatureSlot, Implemented};
use crate::features::exec::providers::{between_inclusive, next_bounded};
use crate::features::exec::world::WorldView;
use crate::features::exec::{ExecError, Res, HM_MOTION_BLOCKING_NO_LEAVES};
use crate::features::pos::BlockPos;
use crate::features::program::ProgramKind;
use crate::features::random::BitRandom;
use crate::features::util;
use crate::features::value::Value;

/// `TreeDecorator.Context`: the three position lists, each the iteration order of its `HashSet` sorted stably by Y.
pub struct DecoContext {
    pub logs: Vec<BlockPos>,
    pub leaves: Vec<BlockPos>,
    pub roots: Vec<BlockPos>,
}

impl DecoContext {
    pub fn new(sets: &Sets) -> Res<Self> {
        let mut logs: Vec<BlockPos> = sets.trunk.iter().cloned().collect();
        let mut leaves: Vec<BlockPos> = sets.foliage.iter().cloned().collect();
        let mut roots: Vec<BlockPos> = sets.roots.iter().cloned().collect();
        if !mutant("tree-decorator-unsorted") {
            crate::features::jdkhash::stable_sort_y(&mut logs, |p| p.y);
            crate::features::jdkhash::stable_sort_y(&mut leaves, |p| p.y);
            crate::features::jdkhash::stable_sort_y(&mut roots, |p| p.y);
        }
        Ok(Self { logs, leaves, roots })
    }

    /// `TreeFeature.getLowestTrunkOrRootOfTree`.
    pub fn lowest_trunk_or_root(&self) -> Vec<BlockPos> {
        let mut out = Vec::new();
        if self.roots.is_empty() {
            out.extend_from_slice(&self.logs);
        } else if !self.logs.is_empty() && self.roots[0].y == self.logs[0].y && !mutant("deco-lowest-roots-with-logs") {
            out.extend_from_slice(&self.logs);
            out.extend_from_slice(&self.roots);
        } else {
            out.extend_from_slice(&self.roots);
        }
        out
    }
}

#[derive(Clone, Debug)]
pub enum Deco {
    Beehive {
        probability: f32,
        nest: StateId,
    },
    LeaveVine {
        probability: f32,
        vine: StateId,
    },
    TrunkVine {
        vine: StateId,
    },
    Cocoa {
        probability: f32,
        cocoa: StateId,
    },
    AlterGround {
        provider: Prov,
    },
    AttachedToLeaves {
        probability: f32,
        exclusion_xz: i32,
        exclusion_y: i32,
        provider: Prov,
        required_empty: i32,
        directions: Vec<Direction>,
    },
    AttachedToLogs {
        probability: f32,
        provider: Prov,
        directions: Vec<Direction>,
    },
    PlaceOnGround {
        tries: i32,
        radius: i32,
        height: i32,
        provider: Prov,
    },
    PaleMoss {
        leaves_probability: f32,
        trunk_probability: f32,
        ground_probability: f32,
        patch: Box<Implemented>,
        hanging_moss: [StateId; 2],
    },
    CreakingHeart {
        probability: f32,
        heart: StateId,
    },
    ShelfMushroom {
        probability: f32,
        shelf: StateId,
    },
}

fn prob(c: &Cfg<'_>, key: &str) -> Res<f32> {
    let v = c.f32(key)?;
    if !(0.0..=1.0).contains(&v) {
        return Err(ExecError::Config(format!("{}.{key}: {v} is outside 0..=1", c.what())));
    }
    Ok(v)
}

fn int_range(c: &Cfg<'_>, key: &str, lo: i32, hi: i32, default: Option<i32>) -> Res<i32> {
    let v = match default {
        Some(d) => c.i32_or(key, d)?,
        None => c.i32(key)?,
    };
    if v < lo || v > hi {
        return Err(ExecError::Config(format!(
            "{}.{key}: {v} is outside {lo}..={hi}",
            c.what()
        )));
    }
    Ok(v)
}

fn directions(c: &Cfg<'_>) -> Res<Vec<Direction>> {
    let Value::List(items) = c.req("directions")? else {
        return Err(ExecError::Config("directions must be a list".into()));
    };
    if items.is_empty() {
        return Err(ExecError::Config("Directions list must not be empty".into()));
    }
    items
        .iter()
        .map(|v| match v {
            Value::Str(s) => crate::features::exec::predicate::direction_from_name(s),
            _ => Err(ExecError::Config("direction name".into())),
        })
        .collect()
}

fn state_of_props(env: &ExecEnv, block: &str, props: &[(&str, &str)]) -> Res<StateId> {
    let mut s = shared::default_state(env, block)?;
    for (k, v) in props {
        s = shared::with_prop(env, s, k, v)?;
    }
    Ok(s)
}

impl Deco {
    pub fn compile(env: &ExecEnv, v: &Value) -> Res<Self> {
        let c = cfg(v, "tree decorator")?;
        Ok(match type_name(&c)? {
            "beehive" => Self::Beehive {
                probability: prob(&c, "probability")?,
                nest: state_of_props(env, "minecraft:bee_nest", &[("facing", "south")])?,
            },
            "leave_vine" => Self::LeaveVine {
                probability: prob(&c, "probability")?,
                vine: shared::default_state(env, "minecraft:vine")?,
            },
            "trunk_vine" => Self::TrunkVine {
                vine: shared::default_state(env, "minecraft:vine")?,
            },
            "cocoa" => Self::Cocoa {
                probability: prob(&c, "probability")?,
                cocoa: shared::default_state(env, "minecraft:cocoa")?,
            },
            "alter_ground" => Self::AlterGround {
                provider: Prov::compile(env, c.req("provider")?)?,
            },
            "attached_to_leaves" => Self::AttachedToLeaves {
                probability: prob(&c, "probability")?,
                exclusion_xz: int_range(&c, "exclusion_radius_xz", 0, 16, None)?,
                exclusion_y: int_range(&c, "exclusion_radius_y", 0, 16, None)?,
                provider: Prov::compile(env, c.req("block_provider")?)?,
                required_empty: int_range(&c, "required_empty_blocks", 0, 16, None)?,
                directions: directions(&c)?,
            },
            "attached_to_logs" => Self::AttachedToLogs {
                probability: prob(&c, "probability")?,
                provider: Prov::compile(env, c.req("block_provider")?)?,
                directions: directions(&c)?,
            },
            "place_on_ground" => Self::PlaceOnGround {
                tries: int_range(&c, "tries", 1, i32::MAX, Some(128))?,
                radius: int_range(&c, "radius", 0, i32::MAX, Some(2))?,
                height: int_range(&c, "height", 0, i32::MAX, Some(1))?,
                provider: Prov::compile(env, c.req("block_state_provider")?)?,
            },
            "pale_moss" => {
                let patch = env
                    .ir
                    .programs
                    .nodes
                    .iter()
                    .find(|n| {
                        n.kind == ProgramKind::Configured && n.name.as_deref() == Some("minecraft:pale_moss_patch")
                    })
                    .ok_or_else(|| ExecError::Registry("configured feature pale_moss_patch".into()))?;
                let patch = match FeatureSlot::compile(env, &patch.value) {
                    FeatureSlot::Implemented(f) => Box::new(f),
                    FeatureSlot::NotImplemented(t) => {
                        return Err(ExecError::Unsupported(format!("pale moss patch feature {t}")))
                    }
                    FeatureSlot::Broken(e) => return Err(e),
                };
                Self::PaleMoss {
                    leaves_probability: prob(&c, "leaves_probability")?,
                    trunk_probability: prob(&c, "trunk_probability")?,
                    ground_probability: prob(&c, "ground_probability")?,
                    patch,
                    hanging_moss: [
                        state_of_props(env, "minecraft:pale_hanging_moss", &[("tip", "false")])?,
                        state_of_props(env, "minecraft:pale_hanging_moss", &[("tip", "true")])?,
                    ],
                }
            }
            "creaking_heart" => Self::CreakingHeart {
                probability: prob(&c, "probability")?,
                heart: state_of_props(
                    env,
                    "minecraft:creaking_heart",
                    &[("creaking_heart_state", "dormant"), ("natural", "true")],
                )?,
            },
            "shelf_mushroom" => Self::ShelfMushroom {
                probability: prob(&c, "probability")?,
                shelf: shared::default_state(env, "minecraft:shelf_mushroom")?,
            },
            other => return Err(ExecError::Unsupported(format!("tree decorator {other}"))),
        })
    }

    /// `TreeDecorator.place(context)`.
    pub fn place<R: BitRandom>(&self, p: &mut Dp<'_, R>, cx: &DecoContext) -> Res<()> {
        match self {
            Self::Beehive { probability, nest } => beehive(p, cx, *probability, *nest),
            Self::LeaveVine { probability, vine } => leave_vine(p, cx, *probability, *vine),
            Self::TrunkVine { vine } => trunk_vine(p, cx, *vine),
            Self::Cocoa { probability, cocoa } => place_cocoa(p, cx, *probability, *cocoa),
            Self::AlterGround { provider } => alter_ground(p, cx, provider),
            Self::AttachedToLeaves {
                probability,
                exclusion_xz,
                exclusion_y,
                provider,
                required_empty,
                directions,
            } => attached_to_leaves(
                p,
                cx,
                (*probability, *exclusion_xz, *exclusion_y, *required_empty),
                provider,
                directions,
            ),
            Self::AttachedToLogs {
                probability,
                provider,
                directions,
            } => attached_to_logs(p, cx, *probability, provider, directions),
            Self::PlaceOnGround {
                tries,
                radius,
                height,
                provider,
            } => place_on_ground(p, cx, (*tries, *radius, *height), provider),
            Self::PaleMoss {
                leaves_probability,
                trunk_probability,
                ground_probability,
                patch,
                hanging_moss,
            } => pale_moss(
                p,
                cx,
                (*leaves_probability, *trunk_probability, *ground_probability),
                patch,
                hanging_moss,
            ),
            Self::CreakingHeart { probability, heart } => creaking_heart(p, cx, *probability, *heart),
            Self::ShelfMushroom { probability, shelf } => shelf_mushroom(p, cx, *probability, *shelf),
        }
    }
}

/// What a decorator works on: the level view, the shared random source and the decoration set (`None` for the fallen
/// tree, whose context setter only writes the level).
pub struct Dp<'a, R: BitRandom> {
    pub lv: Lvl<'a>,
    pub rng: &'a mut R,
    pub deco: Option<&'a mut crate::features::jdkhash::JdkHashSet<BlockPos>>,
}

impl<R: BitRandom> Dp<'_, R> {
    /// `TreeDecorator.Context.setBlock`: the decoration set and `level.setBlock(pos, state, 19)`.
    pub fn deco_set(&mut self, pos: BlockPos, state: StateId) -> Res<()> {
        if let Some(set) = self.deco.as_mut() {
            set.insert(pos);
        }
        self.lv
            .f
            .set_block(&*self.rng, pos, state, super::place::BLOCK_UPDATE_FLAGS)?;
        Ok(())
    }

    /// `TreeDecorator.Context.isAir`.
    pub fn deco_is_air(&self, pos: BlockPos) -> Res<bool> {
        self.lv.is_air(pos)
    }

    /// `TreeDecorator.Context.isReplaceable` (`BlockState.canBeReplaced()`).
    pub fn deco_is_replaceable(&self, pos: BlockPos) -> Res<bool> {
        Ok(self.lv.info(pos)?.replaceable())
    }

    /// `TreeDecorator.Context.isWaterOrWaterNearby`.
    pub fn deco_water_nearby(&self, pos: BlockPos) -> Res<bool> {
        let w = self.lv.sh.water_block;
        for q in [pos, pos.east(), pos.west(), pos.north(), pos.south()] {
            if self.lv.is_block(q, w)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `TreeDecorator.Context.placeVine(pos, property)`: the default vine with one face set.
    fn place_vine(&mut self, pos: BlockPos, vine: StateId, face: &str) -> Res<()> {
        let s = shared::with_prop(self.lv.env(), vine, face, "true")?;
        self.deco_set(pos, s)
    }
}

fn beehive<R: BitRandom>(p: &mut Dp<'_, R>, cx: &DecoContext, probability: f32, nest: StateId) -> Res<()> {
    let (leaves, logs) = (&cx.leaves, &cx.logs);
    if logs.is_empty() {
        return Ok(());
    }
    if p.rng.next_float() >= probability {
        return Ok(());
    }
    let y = if let Some(first_leaf) = leaves.first() {
        first_leaf
            .y
            .wrapping_sub(1)
            .max(logs[0].y.wrapping_add(if mutant("deco-beehive-min-y") { 0 } else { 1 }))
    } else {
        let draw = next_bounded(&mut *p.rng, 3)?;
        logs[0].y.wrapping_add(1).wrapping_add(draw).min(logs[logs.len() - 1].y)
    };
    // SPAWN_DIRECTIONS: the horizontal directions except the opposite of the worldgen facing (south): east, south, west
    let spawn = [
        Direction::East,
        Direction::South,
        if mutant("deco-beehive-spawn-directions") {
            Direction::North
        } else {
            Direction::West
        },
    ];
    let mut candidates: Vec<BlockPos> = Vec::new();
    for log in logs.iter().filter(|l| l.y == y) {
        for d in spawn {
            candidates.push(log.relative(d));
        }
    }
    if candidates.is_empty() {
        return Ok(());
    }
    util::shuffle(&mut candidates, &mut *p.rng);
    let mut found = None;
    for c in &candidates {
        if p.deco_is_air(*c)? && p.deco_is_air(c.relative(Direction::South))? {
            found = Some(*c);
            break;
        }
    }
    if let Some(pos) = found {
        p.deco_set(pos, nest)?;
        // WorldGenRegion.getBlockEntity turns the dummy marker into a real BeehiveBlockEntity, which then stores 2 or 3 bees
        let count = 2i32.wrapping_add(if mutant("deco-beehive-bee-count-draw") {
            0
        } else {
            next_bounded(&mut *p.rng, 2)?
        });
        let mut ticks = Vec::new();
        for _ in 0..count {
            ticks.push(next_bounded(&mut *p.rng, 599)?);
        }
        p.lv.f.world.beehive_entity(pos, &ticks)?;
    }
    Ok(())
}

/// `LeaveVineDecorator.addHangingVine`.
fn hanging_vine<R: BitRandom>(p: &mut Dp<'_, R>, mut pos: BlockPos, vine: StateId, face: &str) -> Res<()> {
    p.place_vine(pos, vine, face)?;
    let mut left = if mutant("deco-hanging-vine-length") { 3 } else { 4 };
    pos = pos.below();
    while p.deco_is_air(pos)? && left > 0 {
        p.place_vine(pos, vine, face)?;
        pos = pos.below();
        left -= 1;
    }
    Ok(())
}

fn leave_vine<R: BitRandom>(p: &mut Dp<'_, R>, cx: &DecoContext, probability: f32, vine: StateId) -> Res<()> {
    for pos in &cx.leaves {
        for (at, face) in [
            (pos.west(), "east"),
            (pos.east(), "west"),
            (pos.north(), "south"),
            (pos.south(), "north"),
        ] {
            if mutant("deco-leave-vine-short-circuit") {
                if p.deco_is_air(at)? && p.rng.next_float() < probability {
                    hanging_vine(p, at, vine, face)?;
                }
            } else if p.rng.next_float() < probability && p.deco_is_air(at)? {
                hanging_vine(p, at, vine, face)?;
            }
        }
    }
    Ok(())
}

fn trunk_vine<R: BitRandom>(p: &mut Dp<'_, R>, cx: &DecoContext, vine: StateId) -> Res<()> {
    for pos in &cx.logs {
        for (at, face) in [
            (pos.west(), "east"),
            (pos.east(), "west"),
            (pos.north(), "south"),
            (pos.south(), "north"),
        ] {
            if next_bounded(&mut *p.rng, 3)? > i32::from(mutant("deco-trunk-vine-chance")) && p.deco_is_air(at)? {
                p.place_vine(at, vine, face)?;
            }
        }
    }
    Ok(())
}

fn place_cocoa<R: BitRandom>(p: &mut Dp<'_, R>, cx: &DecoContext, probability: f32, cocoa: StateId) -> Res<()> {
    if p.rng.next_float() >= probability {
        return Ok(());
    }
    let Some(first) = cx.logs.first() else {
        return Ok(());
    };
    let y0 = first.y;
    for pos in cx
        .logs
        .iter()
        .filter(|l| l.y.wrapping_sub(y0) <= if mutant("deco-cocoa-height") { 1 } else { 2 })
    {
        for dir in Plane::Horizontal.directions() {
            if p.rng.next_float() <= 0.25f32 {
                let opposite = dir.opposite();
                let opposite = if mutant("deco-cocoa-side") { *dir } else { opposite };
                let at = pos.offset(opposite.step().x, 0, opposite.step().z);
                if p.deco_is_air(at)? {
                    let age = next_bounded(&mut *p.rng, 3)?;
                    let env = p.lv.env();
                    let s = shared::with_prop(env, cocoa, "age", &age.to_string())?;
                    let s = shared::with_prop(env, s, "facing", direction_name(*dir))?;
                    p.deco_set(at, s)?;
                }
            }
        }
    }
    Ok(())
}

fn direction_name(d: Direction) -> &'static str {
    match d {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

fn alter_ground<R: BitRandom>(p: &mut Dp<'_, R>, cx: &DecoContext, provider: &Prov) -> Res<()> {
    let list = cx.lowest_trunk_or_root();
    let Some(first) = list.first() else {
        return Ok(());
    };
    let y0 = first.y;
    for pos in list.iter().filter(|q| q.y == y0) {
        alter_circle(p, provider, pos.west().north())?;
        alter_circle(p, provider, pos.offset(2, 0, 0).north())?;
        alter_circle(p, provider, pos.west().offset(0, 0, 2))?;
        alter_circle(p, provider, pos.offset(2, 0, 0).offset(0, 0, 2))?;
        for _ in 0..if mutant("deco-alter-ground-attempts") { 4 } else { 5 } {
            let r = next_bounded(&mut *p.rng, 64)?;
            let (dx, dz) = (r % 8, r / 8);
            if dx == 0 || dx == 7 || dz == 0 || dz == 7 {
                alter_circle(p, provider, pos.offset(-3 + dx, 0, -3 + dz))?;
            }
        }
    }
    Ok(())
}

fn alter_circle<R: BitRandom>(p: &mut Dp<'_, R>, provider: &Prov, pos: BlockPos) -> Res<()> {
    for dx in -2i32..=2 {
        for dz in -2i32..=2 {
            if dx.abs() == 2 && dz.abs() == 2 && !mutant("deco-alter-circle-corners") {
                continue;
            }
            alter_block(p, provider, pos.offset(dx, 0, dz))?;
        }
    }
    Ok(())
}

fn alter_block<R: BitRandom>(p: &mut Dp<'_, R>, provider: &Prov, pos: BlockPos) -> Res<()> {
    let mut y = 2i32;
    while y >= -3 {
        let at = pos.up(y);
        if let Some(s) = provider.optional_state(&p.lv, &mut *p.rng, at)? {
            p.deco_set(at, s)?;
            break;
        } else if !p.deco_is_air(at)? && y < i32::from(mutant("deco-alter-block-break")) {
            break;
        }
        y -= 1;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn attached_to_leaves<R: BitRandom>(
    p: &mut Dp<'_, R>,
    cx: &DecoContext,
    (probability, xz, y, required): (f32, i32, i32, i32),
    provider: &Prov,
    directions: &[Direction],
) -> Res<()> {
    let mut exclusion: HashSet<BlockPos> = HashSet::new();
    let mut leaves = cx.leaves.clone();
    util::shuffle(&mut leaves, &mut *p.rng);
    for pos in leaves {
        let dir = directions[next_bounded(&mut *p.rng, directions.len() as i32)? as usize];
        let at = pos.relative(dir);
        if exclusion.contains(&at) {
            continue;
        }
        if p.rng.next_float() < probability && has_required_empty(p, pos, dir, required)? {
            let (lo, hi) = (at.offset(-xz, -y, -xz), at.offset(xz, y, xz));
            for x in lo.x..=hi.x {
                for yy in lo.y..=hi.y {
                    for z in lo.z..=hi.z {
                        exclusion.insert(BlockPos::new(x, yy, z));
                    }
                }
            }
            let s = provider.state(&p.lv, &mut *p.rng, at)?;
            p.deco_set(at, s)?;
        }
    }
    Ok(())
}

fn has_required_empty<R: BitRandom>(p: &Dp<'_, R>, pos: BlockPos, dir: Direction, required: i32) -> Res<bool> {
    for i in 1..=required {
        let s = dir.step();
        if !p.deco_is_air(pos.offset(s.x.wrapping_mul(i), s.y.wrapping_mul(i), s.z.wrapping_mul(i)))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn attached_to_logs<R: BitRandom>(
    p: &mut Dp<'_, R>,
    cx: &DecoContext,
    probability: f32,
    provider: &Prov,
    directions: &[Direction],
) -> Res<()> {
    let mut logs = cx.logs.clone();
    util::shuffle(&mut logs, &mut *p.rng);
    for pos in logs {
        let dir = directions[next_bounded(&mut *p.rng, directions.len() as i32)? as usize];
        let at = pos.relative(dir);
        if p.rng.next_float() <= probability && p.deco_is_air(at)? {
            let s = provider.state(&p.lv, &mut *p.rng, at)?;
            p.deco_set(at, s)?;
        }
    }
    Ok(())
}

fn place_on_ground<R: BitRandom>(
    p: &mut Dp<'_, R>,
    cx: &DecoContext,
    (tries, radius, height): (i32, i32, i32),
    provider: &Prov,
) -> Res<()> {
    let list = cx.lowest_trunk_or_root();
    let Some(first) = list.first() else {
        return Ok(());
    };
    let y = first.y;
    let (mut min_x, mut max_x, mut min_z, mut max_z) = (first.x, first.x, first.z, first.z);
    for q in list.iter().filter(|q| q.y == y) {
        min_x = min_x.min(q.x);
        max_x = max_x.max(q.x);
        min_z = min_z.min(q.z);
        max_z = max_z.max(q.z);
    }
    let radius = if mutant("deco-place-on-ground-radius") {
        0
    } else {
        radius
    };
    let (lo_x, hi_x) = (min_x.wrapping_sub(radius), max_x.wrapping_add(radius));
    let (lo_y, hi_y) = (y.wrapping_sub(height), y.wrapping_add(height));
    let (lo_z, hi_z) = (min_z.wrapping_sub(radius), max_z.wrapping_add(radius));
    for _ in 0..tries {
        let x = between_inclusive(&mut *p.rng, lo_x, hi_x)?;
        let yy = between_inclusive(&mut *p.rng, lo_y, hi_y)?;
        let z = between_inclusive(&mut *p.rng, lo_z, hi_z)?;
        place_above(p, BlockPos::new(x, yy, z), provider)?;
    }
    Ok(())
}

/// `PlaceOnGroundDecorator.attemptToPlaceBlockAbove`.
fn place_above<R: BitRandom>(p: &mut Dp<'_, R>, pos: BlockPos, provider: &Prov) -> Res<()> {
    let above = pos.above();
    let vine = p.lv.sh.vine;
    let a = p.lv.info(above)?;
    if (a.is_air() || a.block == vine)
        && p.lv.info(pos)?.solid_render()
        && p.lv.f.world.heightmap(HM_MOTION_BLOCKING_NO_LEAVES, pos.x, pos.z)? <= above.y
    {
        let s = provider.state(&p.lv, &mut *p.rng, above)?;
        p.deco_set(above, s)?;
    }
    Ok(())
}

fn hanging_moss<R: BitRandom>(p: &mut Dp<'_, R>, mut pos: BlockPos, states: &[StateId; 2]) -> Res<()> {
    while p.deco_is_air(pos.below())? {
        if f64::from(p.rng.next_float()) < 0.5 {
            break;
        }
        p.deco_set(pos, states[0])?;
        pos = pos.below();
    }
    p.deco_set(pos, states[1])
}

fn pale_moss<R: BitRandom>(
    p: &mut Dp<'_, R>,
    cx: &DecoContext,
    (leaves_p, trunk_p, ground_p): (f32, f32, f32),
    patch: &Implemented,
    moss: &[StateId; 2],
) -> Res<()> {
    let mut logs = cx.logs.clone();
    util::shuffle(&mut logs, &mut *p.rng);
    if logs.is_empty() {
        return Ok(());
    }
    // Collections.min keeps the first minimal element of the shuffled list
    let mut lowest = logs[0];
    for q in &logs[1..] {
        if q.y < lowest.y {
            lowest = *q;
        }
    }
    if p.rng.next_float() < ground_p {
        let ctx = p.lv.f;
        patch.place(ctx, &mut *p.rng, lowest.above())?;
    }
    for pos in &cx.logs {
        if p.rng.next_float() < trunk_p {
            let below = pos.below();
            if p.deco_is_air(below)? {
                hanging_moss(p, below, moss)?;
            }
        }
    }
    for pos in &cx.leaves {
        if p.rng.next_float() < leaves_p {
            let below = pos.below();
            if p.deco_is_air(below)? {
                hanging_moss(p, below, moss)?;
            }
        }
    }
    Ok(())
}

fn creaking_heart<R: BitRandom>(p: &mut Dp<'_, R>, cx: &DecoContext, probability: f32, heart: StateId) -> Res<()> {
    if cx.logs.is_empty() {
        return Ok(());
    }
    if p.rng.next_float() >= probability {
        return Ok(());
    }
    let mut copy = cx.logs.clone();
    util::shuffle(&mut copy, &mut *p.rng);
    let mut found = None;
    'outer: for pos in &copy {
        for d in Direction::values() {
            if !p.lv.is_logs(pos.relative(*d))? {
                continue 'outer;
            }
        }
        found = Some(*pos);
        break;
    }
    if let Some(pos) = found {
        p.deco_set(pos, heart)?;
    }
    Ok(())
}

fn shelf_mushroom<R: BitRandom>(p: &mut Dp<'_, R>, cx: &DecoContext, probability: f32, shelf: StateId) -> Res<()> {
    if p.rng.next_float() >= probability {
        return Ok(());
    }
    let logs = &cx.logs;
    if logs.is_empty() {
        return Ok(());
    }
    let shelf_block = p.lv.env().state(shelf)?.block;
    if logs[0].y == logs[logs.len() - 1].y {
        // placeOnFallenLog
        let (first, last) = (logs[0], logs[logs.len() - 1]);
        let dirs = if first.x != last.x {
            [Direction::North, Direction::South]
        } else {
            [Direction::East, Direction::West]
        };
        for pos in logs {
            for d in dirs {
                if p.rng.next_float() > 0.25f32 {
                    continue;
                }
                let at = pos.offset(d.step().x, 0, d.step().z);
                if !(p.deco_is_replaceable(at)? && !p.deco_water_nearby(at)?) {
                    continue;
                }
                if horizontally_adjacent_shelf(p, at, shelf_block)?
                    || horizontally_adjacent_shelf(p, *pos, shelf_block)?
                {
                    continue;
                }
                place_shelf(p, at, d, shelf)?;
            }
        }
    } else {
        // placeOnStandingTree
        let d0 = Plane::Horizontal.get_random_direction(&mut *p.rng);
        let dirs = [d0, d0.clockwise(Axis::Y)];
        let y0 = logs[0].y;
        for pos in logs {
            let dy = pos.y.wrapping_sub(y0);
            if !(1..=4).contains(&dy) {
                continue;
            }
            for d in dirs {
                if p.rng.next_float() > 0.25f32 {
                    continue;
                }
                let at = pos.offset(d.step().x, 0, d.step().z);
                if !(p.deco_is_replaceable(at)? && !p.deco_water_nearby(at)?) {
                    continue;
                }
                if p.lv.is_block(at.below(), shelf_block)? {
                    continue;
                }
                place_shelf(p, at, d, shelf)?;
                break;
            }
        }
    }
    Ok(())
}

fn horizontally_adjacent_shelf<R: BitRandom>(p: &Dp<'_, R>, pos: BlockPos, shelf_block: u32) -> Res<bool> {
    for d in Plane::Horizontal.directions() {
        if p.lv.is_block(pos.relative(*d), shelf_block)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn place_shelf<R: BitRandom>(p: &mut Dp<'_, R>, pos: BlockPos, dir: Direction, shelf: StateId) -> Res<()> {
    let age = next_bounded(&mut *p.rng, 2)?;
    let env = p.lv.env();
    let s = shared::with_prop(env, shelf, "age", &age.to_string())?;
    let s = shared::with_prop(env, s, "facing", direction_name(dir))?;
    p.deco_set(pos, s)
}
