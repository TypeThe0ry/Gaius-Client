//! `SpeleothemFeature` (pointed dripstone / sulfur spike on a base block) and `SpeleothemClusterFeature` (a cluster of
//! columns with stalactites, stalagmites and pools), with `SpeleothemUtils` and `levelgen.Column.scan`.
//!
//! The cluster samples its heights with `ClampedNormalFloat`, i.e. `nextGaussian`: the pending second value of a
//! Marsaglia pair stays in the one `WorldgenRandom` of the decoration pass and is consumed by whatever draws the next
//! gaussian (the same feature's next column or a later feature); nothing here resets it.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.SpeleothemFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SpeleothemClusterFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SpeleothemUtils
// mirror-of: net.minecraft.world.level.levelgen.Column
// mirror-of: net.minecraft.util.valueproviders.ClampedNormalFloat

use super::common::{info_at, is_water_at, is_water_fluid, with_prop};
use super::Compiled;
use crate::features::dir::Direction;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::providers::{between_inclusive, FloatProv, IntProv};
use crate::features::exec::{ExecError, Res};
use crate::features::mth;
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// The horizontal directions in `Direction.Plane.HORIZONTAL` order.
const HORIZONTAL: [Direction; 4] = [Direction::North, Direction::East, Direction::South, Direction::West];

/// `SpeleothemThickness` in the order of the table below (`tip_merge, tip, frustum, middle, base`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Thickness {
    TipMerge = 0,
    Tip = 1,
    Frustum = 2,
    Middle = 3,
    Base = 4,
}

const THICKNESS_NAMES: [&str; 5] = ["tip_merge", "tip", "frustum", "middle", "base"];

/// What both features share: the base block, the pointed block and the blocks the base may replace.
#[derive(Clone, Debug)]
pub struct Common {
    /// `baseBlock.getBlock()`.
    base_block: u32,
    /// `Block.defaultBlockState()` of the base block (what `placeBaseBlockIfPossible` writes).
    base_state: StateId,
    /// `pointedBlock.getBlock()`.
    pointed_block: u32,
    /// `createPointedBlock(direction, thickness, block)` with `waterlogged` false / true:
    /// `[vertical direction (down, up)][thickness][waterlogged]`.
    pointed: [[[StateId; 2]; 5]; 2],
    replaceable: BlockSet,
    water: u32,
    lava: u32,
    base_stone: BlockSet,
}

impl Common {
    fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        let base_state = env.state_from_value(c.req("base_block")?)?;
        let pointed_state = env.state_from_value(c.req("pointed_block")?)?;
        let base_block = env.state(base_state)?.block;
        let pointed_block = env.state(pointed_state)?.block;
        let default_pointed = env.default_state(pointed_block)?;
        let mut pointed = [[[0; 2]; 5]; 2];
        for (d, dir) in ["down", "up"].into_iter().enumerate() {
            for (t, thickness) in THICKNESS_NAMES.into_iter().enumerate() {
                for (w, wl) in ["false", "true"].into_iter().enumerate() {
                    let s = with_prop(env, default_pointed, "vertical_direction", dir)
                        .and_then(|s| with_prop(env, s, "thickness", thickness))
                        .and_then(|s| with_prop(env, s, "waterlogged", wl))
                        .ok_or_else(|| {
                            ExecError::Config("pointed block lacks vertical_direction/thickness/waterlogged".into())
                        })?;
                    pointed[d][t][w] = s;
                }
            }
        }
        Ok(Self {
            base_block,
            base_state: env.default_state(base_block)?,
            pointed_block,
            pointed,
            replaceable: env.block_set(c.req("replaceable_blocks")?)?,
            water: env.block_index("minecraft:water")?,
            lava: env.block_index("minecraft:lava")?,
            base_stone: env.tag("minecraft:base_stone_overworld")?.clone(),
        })
    }

    /// `SpeleothemUtils.isBase(state, baseBlock, replaceable)`.
    fn is_base(&self, block: u32) -> bool {
        block == self.base_block || self.replaceable.contains(block)
    }

    /// `SpeleothemUtils.isEmptyOrWater(level, pos)`.
    fn empty_or_water(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        let i = info_at(ctx, pos)?;
        Ok(i.is_air() || i.block == self.water)
    }

    /// `SpeleothemUtils.placeBaseBlockIfPossible(level, pos, baseBlock, replaceable)`.
    fn place_base_if_possible(&self, ctx: &FeatureCtx<'_>, rng: &impl BitRandom, pos: BlockPos) -> Res<bool> {
        if self.replaceable.contains(info_at(ctx, pos)?.block) {
            ctx.set_block(rng, pos, self.base_state, 2)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// `SpeleothemUtils.growSpeleothem(level, pos, dir, height, mergeTip, base, pointed, replaceable)`.
    fn grow(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &impl BitRandom,
        pos: BlockPos,
        dir: Direction,
        height: i32,
        merge_tip: bool,
    ) -> Res<()> {
        if !self.is_base(info_at(ctx, pos.relative(dir.opposite()))?.block) {
            return Ok(());
        }
        let mut cursor = pos;
        // `buildBaseToTipColumn`: base, `height - 3` middles, frustum, tip (merged or not), one block each
        let mut steps: Vec<Thickness> = Vec::new();
        if height >= 3 {
            steps.push(Thickness::Base);
            for _ in 0..(height - 3) {
                steps.push(Thickness::Middle);
            }
        }
        if height >= 2 {
            steps.push(Thickness::Frustum);
        }
        if height >= 1 {
            steps.push(if merge_tip && !mutant("speleothem-merge-ignored") {
                Thickness::TipMerge
            } else {
                Thickness::Tip
            });
        }
        let d = usize::from(dir == Direction::Up);
        for t in steps {
            // the consumer: `state.is(pointedBlock)` (always) -> waterlogged = `level.isWaterAt(mutable)`
            let wet = if mutant("speleothem-waterlogged-ignored") {
                false
            } else {
                is_water_at(ctx, cursor)?
            };
            ctx.set_block(rng, cursor, self.pointed[d][t as usize][usize::from(wet)], 2)?;
            cursor = cursor.relative(dir);
        }
        Ok(())
    }
}

/// `SpeleothemFeature`.
#[derive(Clone, Debug)]
pub struct Single {
    common: Common,
    chance_of_taller_generation: f32,
    chance_of_directional_spread: f32,
    chance_of_spread_radius2: f32,
    chance_of_spread_radius3: f32,
}

fn chance(c: &Cfg<'_>, key: &str, default: f32) -> Res<f32> {
    let v = match c.get(key) {
        None => default,
        Some(Value::F32(f)) => *f,
        Some(_) => return Err(ExecError::Config(format!("{}.{key}: expected f32", c.what()))),
    };
    if !(0.0..=1.0).contains(&v) {
        return Err(ExecError::Config(format!("{}.{key} must be in 0..=1", c.what())));
    }
    Ok(v)
}

impl Single {
    fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        Ok(Self {
            common: Common::compile(env, c)?,
            chance_of_taller_generation: chance(c, "chance_of_taller_generation", 0.2)?,
            chance_of_directional_spread: chance(c, "chance_of_directional_spread", 0.7)?,
            chance_of_spread_radius2: chance(c, "chance_of_spread_radius2", 0.5)?,
            chance_of_spread_radius3: chance(c, "chance_of_spread_radius3", 0.5)?,
        })
    }

    /// `getTipDirection`: the direction the tip grows to, from which of the blocks above and below is a base.
    fn tip_direction(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<Option<Direction>> {
        let above = self.common.is_base(info_at(ctx, pos.above())?.block);
        let below = self.common.is_base(info_at(ctx, pos.below())?.block);
        Ok(if above && below {
            Some(if rng.next_boolean() {
                if mutant("speleothem-tip-direction-swapped") {
                    Direction::Up
                } else {
                    Direction::Down
                }
            } else if mutant("speleothem-tip-direction-swapped") {
                Direction::Down
            } else {
                Direction::Up
            })
        } else if above {
            Some(Direction::Down)
        } else if below {
            Some(Direction::Up)
        } else {
            None
        })
    }

    /// `createPatchOfBaseBlocks`: the base block under the tip and up to three random neighbours per side.
    fn patch_of_base_blocks(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<()> {
        self.common.place_base_if_possible(ctx, &*rng, origin)?;
        for dir in HORIZONTAL {
            if rng.next_float() > self.chance_of_directional_spread {
                continue;
            }
            let p1 = origin.relative(dir);
            self.common.place_base_if_possible(ctx, &*rng, p1)?;
            if rng.next_float() > self.chance_of_spread_radius2 {
                continue;
            }
            let p2 = p1.relative(Direction::get_random(rng));
            self.common.place_base_if_possible(ctx, &*rng, p2)?;
            if rng.next_float() > self.chance_of_spread_radius3 {
                continue;
            }
            let p3 = p2.relative(Direction::get_random(rng));
            self.common.place_base_if_possible(ctx, &*rng, p3)?;
        }
        Ok(())
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        let Some(tip) = self.tip_direction(ctx, rng, pos)? else {
            return Ok(false);
        };
        let base_pos = pos.relative(tip.opposite());
        self.patch_of_base_blocks(ctx, rng, base_pos)?;
        let taller = rng.next_float()
            < (if crate::features::random::mutant("audit6-spel-taller-uses-spread") {
                self.chance_of_directional_spread
            } else {
                self.chance_of_taller_generation
            });
        let height = if taller
            && (mutant("speleothem-taller-ignores-space") || self.common.empty_or_water(ctx, pos.relative(tip))?)
        {
            2
        } else {
            1
        };
        self.common.grow(ctx, &*rng, pos, tip, height, false)?;
        Ok(true)
    }
}

/// `SpeleothemClusterFeature`.
#[derive(Clone, Debug)]
pub struct Cluster {
    common: Common,
    floor_to_ceiling_search_range: i32,
    height: IntProv,
    radius: IntProv,
    max_stalagmite_stalactite_height_diff: i32,
    height_deviation: i32,
    thickness: IntProv,
    density: FloatProv,
    wetness: FloatProv,
    chance_at_max_distance_from_center: f32,
    max_distance_from_edge_affecting_chance: i32,
    max_distance_from_center_affecting_height_bias: i32,
}

fn int_in(c: &Cfg<'_>, key: &str, lo: i32, hi: i32) -> Res<i32> {
    let v = c.i32(key)?;
    if !(lo..=hi).contains(&v) {
        return Err(ExecError::Config(format!("{}.{key} must be in {lo}..={hi}", c.what())));
    }
    Ok(v)
}

fn float_prov(c: &Cfg<'_>, key: &str, lo: f32, hi: f32) -> Res<FloatProv> {
    let p = FloatProv::compile(c.req(key)?)?;
    // `FloatProviders.codec(min, max)`: the provider's range must lie inside `[lo, hi]`
    if p.min_value() < lo || p.max_value() > hi || p.min_value().is_nan() || p.max_value().is_nan() {
        return Err(ExecError::Config(format!("{}.{key} outside {lo}..={hi}", c.what())));
    }
    Ok(p)
}

/// A column of the scan: `(floor, ceiling)` as `OptionalInt`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ColumnScan {
    floor: Option<i32>,
    ceiling: Option<i32>,
}

impl ColumnScan {
    /// `Column.getHeight()`: present only for a column with both ends (`Range.height()`).
    fn height(&self) -> Option<i32> {
        match (self.floor, self.ceiling) {
            (Some(f), Some(c)) => Some(c.wrapping_sub(f).wrapping_sub(1)),
            _ => None,
        }
    }
}

impl Cluster {
    fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        Ok(Self {
            common: Common::compile(env, c)?,
            floor_to_ceiling_search_range: int_in(c, "floor_to_ceiling_search_range", 1, 512)?,
            height: IntProv::compile_in_range(c.req("height")?, 1, 128)?,
            radius: IntProv::compile_in_range(c.req("radius")?, 1, 128)?,
            max_stalagmite_stalactite_height_diff: int_in(c, "max_stalagmite_stalactite_height_diff", 0, 64)?,
            height_deviation: int_in(c, "height_deviation", 1, 64)?,
            thickness: IntProv::compile_in_range(c.req("speleothem_block_layer_thickness")?, 0, 128)?,
            density: float_prov(c, "density", 0.0, 2.0)?,
            wetness: float_prov(c, "wetness", 0.0, 2.0)?,
            chance_at_max_distance_from_center: {
                let v = c.f32("chance_of_speleothem_at_max_distance_from_center")?;
                if !(0.0..=1.0).contains(&v) {
                    return Err(ExecError::Config(
                        "chance_of_speleothem_at_max_distance_from_center must be in 0..=1".into(),
                    ));
                }
                v
            },
            max_distance_from_edge_affecting_chance: int_in(
                c,
                "max_distance_from_edge_affecting_chance_of_speleothem",
                1,
                64,
            )?,
            max_distance_from_center_affecting_height_bias: int_in(
                c,
                "max_distance_from_center_affecting_height_bias",
                1,
                64,
            )?,
        })
    }

    /// `Column.scan(level, pos, range, isEmptyOrWater, isNeitherEmptyNorWater)`.
    fn scan(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<Option<ColumnScan>> {
        if !self.common.empty_or_water(ctx, pos)? {
            return Ok(None);
        }
        let direction = |dir: Direction| -> Res<Option<i32>> {
            let step = dir.step().y;
            let mut y = pos.y;
            let mut i = 1;
            while i < self.floor_to_ceiling_search_range
                && self.common.empty_or_water(ctx, BlockPos::new(pos.x, y, pos.z))?
            {
                y = y.checked_add(step).ok_or_else(super::super::ore::coordinate_overflow)?;
                i += 1;
            }
            // `isNeitherEmptyNorWater` is the exact complement of the inside test
            Ok((!self.common.empty_or_water(ctx, BlockPos::new(pos.x, y, pos.z))?).then_some(y))
        };
        let ceiling = direction(Direction::Up)?;
        let floor = direction(Direction::Down)?;
        Ok(Some(ColumnScan { floor, ceiling }))
    }

    /// `getChanceOfStalagmiteOrStalactite(radiusX, radiusZ, dx, dz)`.
    fn column_chance(&self, rx: i32, rz: i32, dx: i32, dz: i32) -> f64 {
        let a = rx.wrapping_sub(dx.wrapping_abs());
        let b = rz.wrapping_sub(dz.wrapping_abs());
        let m = a.min(b);
        f64::from(mth::clamped_map_f32(
            m as f32,
            0.0,
            self.max_distance_from_edge_affecting_chance as f32,
            self.chance_at_max_distance_from_center,
            1.0,
        ))
    }

    /// `getSpeleothemHeight(random, dx, dz, density, maxHeight)`.
    fn speleothem_height(&self, rng: &mut impl BitRandom, dx: i32, dz: i32, density: f32, max_height: i32) -> i32 {
        if rng.next_float() > density {
            return 0;
        }
        let dist = dx.wrapping_abs().wrapping_add(dz.wrapping_abs());
        let bias = mth::clamped_map(
            f64::from(dist),
            0.0,
            f64::from(self.max_distance_from_center_affecting_height_bias),
            f64::from(max_height) / 2.0,
            0.0,
        ) as f32;
        // randomBetweenBiased(random, 0, maxHeight, bias, deviation) = ClampedNormalFloat.sample(random, mean=bias, ...)
        let v = mth::clamp_f32(
            mth::normal(rng, bias, self.height_deviation as f32),
            0.0,
            max_height as f32,
        );
        v as i32
    }

    /// `replaceBlocksWithBaseBlocks(level, pos, thickness, dir)`.
    fn replace_with_base(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &impl BitRandom,
        pos: BlockPos,
        thickness: i32,
        dir: Direction,
    ) -> Res<()> {
        let mut cursor = pos;
        for _ in 0..thickness {
            if !self.common.place_base_if_possible(ctx, rng, cursor)? {
                return Ok(());
            }
            cursor = cursor.relative(dir);
        }
        Ok(())
    }

    fn is_lava(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        Ok(info_at(ctx, pos)?.block == self.common.lava)
    }

    /// `canBeAdjacentToWater(level, pos)`.
    fn adjacent_to_water_ok(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        let i = info_at(ctx, pos)?;
        Ok(self.common.base_stone.contains(i.block) || is_water_fluid(ctx.env, i))
    }

    /// `canPlacePool(level, pos)`.
    fn can_place_pool(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        let i = info_at(ctx, pos)?;
        if i.block == self.common.water || i.block == self.common.base_block || i.block == self.common.pointed_block {
            return Ok(false);
        }
        if is_water_fluid(ctx.env, info_at(ctx, pos.above())?) {
            return Ok(false);
        }
        for dir in HORIZONTAL {
            if !self.adjacent_to_water_ok(ctx, pos.relative(dir))? {
                return Ok(false);
            }
        }
        self.adjacent_to_water_ok(ctx, pos.below())
    }

    #[allow(clippy::too_many_arguments)]
    fn place_column(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        pos: BlockPos,
        dx: i32,
        dz: i32,
        wetness: f32,
        chance: f64,
        height: i32,
        density: f32,
    ) -> Res<()> {
        let Some(column) = self.scan(ctx, pos)? else {
            return Ok(());
        };
        let (ceiling, floor) = (column.ceiling, column.floor);
        if ceiling.is_none() && floor.is_none() {
            return Ok(());
        }
        let pool = rng.next_float() < wetness;
        let column2 = if pool && floor.is_some() && self.can_place_pool(ctx, at_y(pos, floor.unwrap_or(0)))? {
            let f = floor.unwrap_or(0);
            let c2 = ColumnScan {
                floor: Some(f.wrapping_sub(1)),
                ceiling,
            };
            let water = self.water_state(ctx)?;
            ctx.set_block(&*rng, at_y(pos, f), water, 2)?;
            c2
        } else {
            column
        };
        let floor2 = column2.floor;
        let stalactite_roll = rng.next_double() < chance;
        let tall_down: i32;
        if let (Some(c), true) = (ceiling, stalactite_roll) {
            if mutant("cluster-lava-check-skipped") || !self.is_lava(ctx, at_y(pos, c))? {
                let t = self.thickness.sample(rng)?;
                self.replace_with_base(ctx, &*rng, at_y(pos, c), t, Direction::Up)?;
                let limit = match floor2 {
                    Some(f) => height.min(c.wrapping_sub(f)),
                    None => height,
                };
                tall_down = self.speleothem_height(rng, dx, dz, density, limit);
            } else {
                tall_down = 0;
            }
        } else {
            tall_down = 0;
        }
        let stalagmite_roll = rng.next_double() < chance;
        let tall_up: i32;
        if let (Some(f), true) = (floor2, stalagmite_roll) {
            if mutant("cluster-lava-check-skipped") || !self.is_lava(ctx, at_y(pos, f))? {
                let t = self.thickness.sample(rng)?;
                self.replace_with_base(ctx, &*rng, at_y(pos, f), t, Direction::Down)?;
                tall_up = if ceiling.is_some() {
                    let diff = self.max_stalagmite_stalactite_height_diff;
                    0.max(tall_down.wrapping_add(between_inclusive(rng, diff.wrapping_neg(), diff)?))
                } else {
                    self.speleothem_height(rng, dx, dz, density, height)
                };
            } else {
                tall_up = 0;
            }
        } else {
            tall_up = 0;
        }
        let (h_down, h_up);
        match (ceiling, floor2) {
            (Some(c), Some(f)) if c.wrapping_sub(tall_down) <= f.wrapping_add(tall_up) => {
                let lo = c.wrapping_sub(tall_down).max(f.wrapping_add(1));
                let hi = f.wrapping_add(tall_up).min(c.wrapping_sub(1));
                let upper = if mutant("cluster-meet-high-exclusive") {
                    hi
                } else {
                    hi.wrapping_add(1)
                };
                let meet = between_inclusive(rng, lo, upper)?;
                h_down = c.wrapping_sub(meet);
                h_up = meet.wrapping_sub(1).wrapping_sub(f);
            }
            _ => {
                h_down = tall_down;
                h_up = tall_up;
            }
        }
        let merge = rng.next_boolean()
            && h_down > 0
            && h_up > 0
            && column2.height().is_some_and(|h| {
                h_down
                    .wrapping_add(h_up)
                    .wrapping_add(i32::from(mutant("cluster-merge-sum-off-by-one")))
                    == h
            });
        if let Some(c) = ceiling {
            self.common
                .grow(ctx, &*rng, at_y(pos, c.wrapping_sub(1)), Direction::Down, h_down, merge)?;
        }
        if let Some(f) = floor2 {
            self.common
                .grow(ctx, &*rng, at_y(pos, f.wrapping_add(1)), Direction::Up, h_up, merge)?;
        }
        Ok(())
    }

    fn water_state(&self, ctx: &FeatureCtx<'_>) -> Res<StateId> {
        ctx.env.default_state(self.common.water)
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        if !self.common.empty_or_water(ctx, origin)? {
            return Ok(false);
        }
        let height = self.height.sample(rng)?;
        let wetness = self.wetness.sample(rng);
        let density = self.density.sample(rng);
        let rx = self.radius.sample(rng)?;
        let rz = self.radius.sample(rng)?;
        for dx in rx.wrapping_neg()..=rx {
            for dz in rz.wrapping_neg()..=rz {
                let chance = self.column_chance(rx, rz, dx, dz);
                let pos = origin.offset(dx, 0, dz);
                self.place_column(ctx, rng, pos, dx, dz, wetness, chance, height, density)?;
            }
        }
        Ok(true)
    }
}

/// A compiled `speleothem` or `speleothem_cluster`.
#[derive(Clone, Debug)]
pub enum Speleothem {
    Single(Box<Single>),
    Cluster(Box<Cluster>),
}

pub fn compile(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Res<Compiled<Speleothem>> {
    Ok(Ok(match ty {
        "speleothem" => Speleothem::Single(Box::new(Single::compile(env, c)?)),
        "speleothem_cluster" => Speleothem::Cluster(Box::new(Cluster::compile(env, c)?)),
        other => return Err(ExecError::Unsupported(format!("speleothem type {other}"))),
    }))
}

impl Speleothem {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Single(_) => "speleothem",
            Self::Cluster(_) => "speleothem_cluster",
        }
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        match self {
            Self::Single(f) => f.place(ctx, rng, pos),
            Self::Cluster(f) => f.place(ctx, rng, pos),
        }
    }
}

/// `BlockPos.atY(y)`.
fn at_y(pos: BlockPos, y: i32) -> BlockPos {
    BlockPos::new(pos.x, y, pos.z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::cfg::cfg;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::test_support::*;
    use crate::features::exec::world::SnapshotWorld;

    const LOW: i32 = 0;
    /// A raw 24-bit float above 0.7 (and above 0.5 / 0.2): the chance fails.
    const HIGH: i32 = 15_000_000;

    fn single_cfg(extra: &[(&str, Value)]) -> Value {
        let mut f = vec![
            ("type", s("minecraft:speleothem")),
            ("base_block", s("minecraft:dripstone_block")),
            ("pointed_block", s("minecraft:pointed_dripstone")),
            ("replaceable_blocks", s("#minecraft:dripstone_replaceable_blocks")),
        ];
        f.extend(extra.iter().cloned());
        map(&f)
    }

    fn single(e: &ExecEnv, extra: &[(&str, Value)]) -> Speleothem {
        let v = single_cfg(extra);
        match compile(e, "speleothem", &cfg(&v, "s").unwrap()).unwrap() {
            Ok(f) => f,
            Err(m) => panic!("{m}"),
        }
    }

    fn pointed(e: &ExecEnv, dir: &str, thickness: &str, wl: &str) -> StateId {
        state_with(
            e,
            "minecraft:pointed_dripstone",
            &[
                ("vertical_direction", dir),
                ("thickness", thickness),
                ("waterlogged", wl),
            ],
        )
    }

    /// Air between y = 63 and y = 69, stone below and above.
    fn cave(e: &ExecEnv) -> SnapshotWorld {
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:dripstone_caves");
        fill(
            &mut w,
            BlockPos::new(-16, 70, -16),
            BlockPos::new(31, 90, 31),
            state_of(e, "minecraft:stone"),
        );
        w
    }

    fn run(
        f: &Speleothem,
        w: &SnapshotWorld,
        rng: &mut ScriptedRandom,
        pos: BlockPos,
    ) -> (bool, Vec<(BlockPos, StateId, i32)>) {
        let e = env();
        let ctx = FeatureCtx::new(e, w, None);
        w.begin_write_trace(true);
        let r = f.place(&ctx, rng, pos).unwrap();
        (r, region_writes(w))
    }

    #[test]
    fn a_stalagmite_grows_up_from_a_floor_with_the_documented_draw_order() {
        let e = env();
        let w = cave(e);
        let f = single(e, &[]);
        // north: spread (0), radius 2 (0), random direction UP (index 1) -> the block above p1 is air: nothing, radius 3 fails;
        // east, south, west: the directional spread fails; then the taller roll succeeds
        let mut rng = ScriptedRandom::new(&[
            raw_float(LOW),
            raw_float(LOW),
            raw_index(6, 1),
            raw_float(HIGH),
            raw_float(HIGH),
            raw_float(HIGH),
            raw_float(HIGH),
            raw_float(LOW),
        ]);
        let (placed, writes) = run(&f, &w, &mut rng, BlockPos::new(4, 63, 4));
        assert!(placed);
        assert_eq!(rng.draws, 8);
        let base = state_of(e, "minecraft:dripstone_block");
        assert_eq!(
            writes,
            vec![
                (BlockPos::new(4, 62, 4), base, 2),
                (BlockPos::new(4, 62, 3), base, 2),
                (BlockPos::new(4, 63, 4), pointed(e, "up", "frustum", "false"), 2),
                (BlockPos::new(4, 64, 4), pointed(e, "up", "tip", "false"), 2),
            ],
            "taller: frustum then tip, both with flags 2; the replaced neighbour is a base block too"
        );
    }

    #[test]
    fn taller_generation_uses_its_own_chance_not_directional_spread() {
        let e = env();
        let w = cave(e);
        let f = single(
            e,
            &[
                ("chance_of_directional_spread", Value::F32(0.0)),
                ("chance_of_taller_generation", Value::F32(1.0)),
            ],
        );
        // The feature still consumes the directional checks before the taller roll, even when
        // directional spreading is configured off; leave enough scripted draws for that path.
        let mut rng = ScriptedRandom::new(&[raw_float(HIGH); 8]);
        let (placed, writes) = run(&f, &w, &mut rng, BlockPos::new(4, 63, 4));
        assert!(placed);
        assert!(
            writes.iter().any(|(p, _, _)| p.y == 64),
            "taller chance places the second block"
        );
    }

    #[test]
    fn the_taller_roll_needs_room_for_the_second_block() {
        let e = env();
        let mut w = cave(e);
        w.set_state(BlockPos::new(4, 64, 4), state_of(e, "minecraft:glass"))
            .unwrap();
        let f = single(e, &[]);
        let mut script = vec![raw_float(HIGH); 4];
        script.push(raw_float(LOW));
        let mut rng = ScriptedRandom::new(&script);
        let (placed, writes) = run(&f, &w, &mut rng, BlockPos::new(4, 63, 4));
        assert!(placed);
        let tips: Vec<_> = writes.iter().filter(|(p, _, _)| p.y >= 63).collect();
        assert_eq!(tips.len(), 1, "glass above the first block: height 1");
        assert_eq!(tips[0].1, pointed(e, "up", "tip", "false"));
    }

    #[test]
    fn both_neighbours_being_bases_draws_a_boolean_for_the_direction() {
        let e = env();
        let mut w = cave(e);
        let stone = state_of(e, "minecraft:stone");
        w.set_state(BlockPos::new(4, 64, 4), stone).unwrap();
        w.set_state(BlockPos::new(4, 66, 4), stone).unwrap();
        let f = single(e, &[]);
        // pos (4, 65, 4): stone above and below
        for (raw, dir) in [(1, "down"), (0, "up")] {
            let mut script = vec![raw];
            script.extend([raw_float(HIGH); 5]);
            let mut rng = ScriptedRandom::new(&script);
            let w2 = {
                let mut x = cave(e);
                x.set_state(BlockPos::new(4, 64, 4), stone).unwrap();
                x.set_state(BlockPos::new(4, 66, 4), stone).unwrap();
                x
            };
            let (placed, writes) = run(&f, &w2, &mut rng, BlockPos::new(4, 65, 4));
            assert!(placed);
            let tip = writes.last().unwrap();
            assert_eq!(tip.1, pointed(e, dir, "tip", "false"), "boolean {raw}");
            assert_eq!(rng.draws, 6, "boolean, 4 directional spreads, taller");
        }
        let _ = w;
    }

    #[test]
    fn without_a_base_block_next_to_the_origin_nothing_happens() {
        let e = env();
        let w = cave(e);
        let f = single(e, &[]);
        let mut rng = ScriptedRandom::new(&[]);
        let (placed, writes) = run(&f, &w, &mut rng, BlockPos::new(4, 66, 4));
        assert!(!placed);
        assert!(writes.is_empty());
        assert_eq!(rng.draws, 0);
    }

    #[test]
    fn a_pointed_block_in_water_is_waterlogged() {
        let e = env();
        let mut w = cave(e);
        w.set_state(BlockPos::new(4, 63, 4), state_of(e, "minecraft:water"))
            .unwrap();
        let f = single(e, &[]);
        let mut script = vec![raw_float(HIGH); 4];
        script.push(raw_float(HIGH));
        let mut rng = ScriptedRandom::new(&script);
        let (placed, writes) = run(&f, &w, &mut rng, BlockPos::new(4, 63, 4));
        assert!(placed);
        assert_eq!(writes.last().unwrap().1, pointed(e, "up", "tip", "true"));
    }

    #[test]
    fn the_spread_chains_three_blocks_and_stops_at_the_first_failed_chance() {
        let e = env();
        let w = cave(e);
        // chances: directional 1.0, radius2 1.0, radius3 0.0 (never above a draw of 0 ... strict `>`)
        let f = single(
            e,
            &[
                ("chance_of_directional_spread", Value::F32(1.0)),
                ("chance_of_spread_radius2", Value::F32(1.0)),
                ("chance_of_spread_radius3", Value::F32(0.0)),
                ("chance_of_taller_generation", Value::F32(0.0)),
            ],
        );
        let mut script = Vec::new();
        for _ in 0..4 {
            // spread, radius 2, random direction (index 0 = DOWN), radius 3 draw above 0.0
            script.extend([raw_float(1), raw_float(1), raw_index(6, 0), raw_float(1)]);
        }
        script.push(raw_float(LOW)); // taller: 0 < 0.0 fails
        let mut rng = ScriptedRandom::new(&script);
        let (placed, writes) = run(&f, &w, &mut rng, BlockPos::new(4, 63, 4));
        assert!(placed);
        assert_eq!(rng.draws, 17);
        let base = state_of(e, "minecraft:dripstone_block");
        let at_base: Vec<_> = writes.iter().filter(|w| w.1 == base).map(|w| w.0).collect();
        // centre, then per direction p1 and p2 (= p1 moved DOWN, still the stone surface layer at y = 62 -> y = 61)
        assert_eq!(at_base[0], BlockPos::new(4, 62, 4));
        assert_eq!(at_base[1], BlockPos::new(4, 62, 3));
        assert_eq!(at_base[2], BlockPos::new(4, 61, 3));
    }

    #[test]
    fn heights_build_base_middle_frustum_and_tip_in_order() {
        let e = env();
        let f = single(e, &[]);
        let Speleothem::Single(s) = &f else { panic!() };
        for (height, merge, want) in [
            (1, false, vec!["tip"]),
            (1, true, vec!["tip_merge"]),
            (2, false, vec!["frustum", "tip"]),
            (3, false, vec!["base", "frustum", "tip"]),
            (
                6,
                true,
                vec!["base", "middle", "middle", "middle", "frustum", "tip_merge"],
            ),
            (0, false, vec![]),
        ] {
            let w = cave(e);
            let ctx = FeatureCtx::new(e, &w, None);
            w.begin_write_trace(true);
            let rng = ScriptedRandom::new(&[]);
            s.common
                .grow(&ctx, &rng, BlockPos::new(4, 63, 4), Direction::Up, height, merge)
                .unwrap();
            let writes = region_writes(&w);
            let want_states: Vec<StateId> = want.iter().map(|t| pointed(e, "up", t, "false")).collect();
            assert_eq!(
                writes.iter().map(|x| x.1).collect::<Vec<_>>(),
                want_states,
                "height {height} merge {merge}"
            );
            for (i, x) in writes.iter().enumerate() {
                assert_eq!(x.0, BlockPos::new(4, 63 + i as i32, 4));
            }
        }
        // no base block behind the first position: nothing is written
        let mut w = cave(e);
        w.set_state(BlockPos::new(4, 62, 4), e.air).unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        s.common
            .grow(
                &ctx,
                &ScriptedRandom::new(&[]),
                BlockPos::new(4, 63, 4),
                Direction::Up,
                3,
                false,
            )
            .unwrap();
        assert!(region_writes(&w).is_empty());
    }

    #[test]
    fn single_configs_are_range_checked_and_default_their_chances() {
        let e = env();
        for bad in [
            ("chance_of_taller_generation", Value::F32(1.5)),
            ("chance_of_directional_spread", Value::F32(-0.1)),
            ("chance_of_spread_radius2", Value::F32(f32::NAN)),
            ("chance_of_spread_radius3", Value::I32(1)),
        ] {
            let v = single_cfg(std::slice::from_ref(&bad));
            assert!(compile(e, "speleothem", &cfg(&v, "s").unwrap()).is_err(), "{bad:?}");
        }
        let Speleothem::Single(s) = single(e, &[]) else {
            panic!()
        };
        assert_eq!(
            (
                s.chance_of_taller_generation,
                s.chance_of_directional_spread,
                s.chance_of_spread_radius2,
                s.chance_of_spread_radius3
            ),
            (0.2, 0.7, 0.5, 0.5)
        );
        // a pointed block without the pointed properties is not a speleothem
        let v = map(&[
            ("base_block", s_("minecraft:dripstone_block")),
            ("pointed_block", s_("minecraft:stone")),
            ("replaceable_blocks", s_("#minecraft:dripstone_replaceable_blocks")),
        ]);
        assert!(compile(e, "speleothem", &cfg(&v, "s").unwrap()).is_err());
    }

    fn s_(v: &str) -> Value {
        s(v)
    }

    // ---- cluster ------------------------------------------------------------------------------------------------

    fn cluster_cfg(extra: &[(&str, Value)]) -> Value {
        let mut f: Vec<(&str, Value)> = vec![
            ("type", s("minecraft:speleothem_cluster")),
            ("base_block", s("minecraft:dripstone_block")),
            ("pointed_block", s("minecraft:pointed_dripstone")),
            ("replaceable_blocks", s("#minecraft:dripstone_replaceable_blocks")),
            ("floor_to_ceiling_search_range", Value::I32(12)),
            ("height", Value::I32(4)),
            ("radius", Value::I32(1)),
            ("max_stalagmite_stalactite_height_diff", Value::I32(1)),
            ("height_deviation", Value::I32(3)),
            ("speleothem_block_layer_thickness", Value::I32(2)),
            ("density", Value::F32(2.0)),
            ("wetness", Value::F32(0.0)),
            ("chance_of_speleothem_at_max_distance_from_center", Value::F32(0.1)),
            ("max_distance_from_edge_affecting_chance_of_speleothem", Value::I32(3)),
            ("max_distance_from_center_affecting_height_bias", Value::I32(8)),
        ];
        for (k, v) in extra {
            f.retain(|(key, _)| key != k);
            f.push((k, v.clone()));
        }
        map(&f)
    }

    fn cluster(e: &ExecEnv, extra: &[(&str, Value)]) -> Speleothem {
        let v = cluster_cfg(extra);
        match compile(e, "speleothem_cluster", &cfg(&v, "c").unwrap()).unwrap() {
            Ok(f) => f,
            Err(m) => panic!("{m}"),
        }
    }

    /// Stone everywhere with one air pillar at (4, 63..=69, 4): floor y = 62, ceiling y = 70.
    fn pillar(e: &ExecEnv) -> SnapshotWorld {
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:dripstone_caves");
        fill(
            &mut w,
            BlockPos::new(-16, 63, -16),
            BlockPos::new(31, 90, 31),
            state_of(e, "minecraft:stone"),
        );
        fill(&mut w, BlockPos::new(4, 63, 4), BlockPos::new(4, 69, 4), e.air);
        w
    }

    /// `nextDouble()` raw pair: 0.75 -> the polar method accepts the first pair and gives the gaussian 0.8326...
    fn double_075() -> [i32; 2] {
        [50_331_648, 0]
    }

    fn double_0() -> [i32; 2] {
        [0, 0]
    }

    /// The raw draws of one centre column with a meeting stalactite and stalagmite: 13 draws.
    fn column_script(pool: i32) -> Vec<i32> {
        let mut v = vec![raw_float(pool)];
        v.extend(double_0()); // stalactite roll
        v.push(raw_float(LOW)); // density: not above 2.0
        v.extend(double_075());
        v.extend(double_075()); // gaussian pair (two doubles = four raw draws)
        v.extend(double_0()); // stalagmite roll
        v.push(raw_index(3, 1)); // height difference 0
        v.push(raw_index(2, 0)); // meeting point: the lowest
        v.push(1); // merge boolean
        v
    }

    #[test]
    fn a_cluster_column_draws_pool_roll_height_roll_difference_meeting_and_merge_in_order() {
        let e = env();
        let w = pillar(e);
        let f = cluster(e, &[]);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&column_script(HIGH));
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 66, 4)).unwrap());
        assert_eq!(rng.remaining(), 0);
        assert_eq!(
            rng.draws, 13,
            "pool, roll(2), density, gaussian pair(4), roll(2), diff, meet, merge"
        );
        let writes = region_writes(&w);
        let base = state_of(e, "minecraft:dripstone_block");
        let p = |d: &str, t: &str| pointed(e, d, t, "false");
        assert_eq!(
            writes,
            vec![
                (BlockPos::new(4, 70, 4), base, 2),
                (BlockPos::new(4, 71, 4), base, 2),
                (BlockPos::new(4, 62, 4), base, 2),
                (BlockPos::new(4, 61, 4), base, 2),
                (BlockPos::new(4, 69, 4), p("down", "base"), 2),
                (BlockPos::new(4, 68, 4), p("down", "middle"), 2),
                (BlockPos::new(4, 67, 4), p("down", "frustum"), 2),
                (BlockPos::new(4, 66, 4), p("down", "tip_merge"), 2),
                (BlockPos::new(4, 63, 4), p("up", "base"), 2),
                (BlockPos::new(4, 64, 4), p("up", "frustum"), 2),
                (BlockPos::new(4, 65, 4), p("up", "tip_merge"), 2),
            ],
            "ceiling layer, floor layer, stalactite (4 blocks) then stalagmite (3 blocks) merging at 65/66"
        );
    }

    #[test]
    fn the_gaussian_left_pending_by_one_column_is_the_first_gaussian_of_the_next_feature() {
        let e = env();
        let f = cluster(e, &[]);
        let w = pillar(e);
        let ctx = FeatureCtx::new(e, &w, None);
        let mut rng = ScriptedRandom::new(&column_script(HIGH));
        f.place(&ctx, &mut rng, BlockPos::new(4, 66, 4)).unwrap();
        assert!(
            rng.gaussian_state().has_pending(),
            "one polar pair gives two values: one is left pending"
        );
        assert_eq!(rng.draws, 13);
        // the next gaussian user (a second cluster, or any clamped normal) consumes the pending value without a draw
        let before = rng.draws;
        let g = mth::normal(&mut rng, 0.0, 1.0);
        assert_eq!(rng.draws, before, "the pending value needs no draw");
        assert!(g.is_finite());
        assert!(!rng.gaussian_state().has_pending());
    }

    #[test]
    fn a_second_cluster_in_the_same_pass_reuses_the_pending_gaussian() {
        let e = env();
        let f = cluster(e, &[]);
        // two worlds, one random source: the second placement needs only the draws that are not the gaussian pair
        let mut script = column_script(HIGH);
        let second: Vec<i32> = {
            let mut v = column_script(HIGH);
            v.drain(4..8); // pending gaussian instead of a fresh pair
            v
        };
        script.extend(second);
        let mut rng = ScriptedRandom::new(&script);
        for _ in 0..2 {
            let w = pillar(e);
            let ctx = FeatureCtx::new(e, &w, None);
            w.begin_write_trace(true);
            assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 66, 4)).unwrap());
            assert_eq!(region_writes(&w).len(), 11, "both placements build the same columns");
        }
        assert_eq!(rng.remaining(), 0);
        assert_eq!(rng.draws, 13 + 9);
    }

    #[test]
    fn the_stalactite_height_is_limited_by_the_column_and_a_pool_needs_stone_around_it() {
        let e = env();
        // a short column: floor 62, ceiling 66 -> the limit is min(height 4, 66 - 62 = 4) ... use ceiling 65 -> limit 3
        let mut w = pillar(e);
        let stone = state_of(e, "minecraft:stone");
        fill(&mut w, BlockPos::new(4, 65, 4), BlockPos::new(4, 69, 4), stone);
        let f = cluster(e, &[]);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // pool roll fails; stalactite roll hits; gaussian pair gives mean + 0.83*3 = 4.5 -> clamped to the limit 3
        let mut script = vec![raw_float(HIGH)];
        script.extend(double_0());
        script.push(raw_float(LOW));
        script.extend(double_075());
        script.extend(double_075());
        script.extend(double_0()); // stalagmite roll hits
        script.push(raw_index(3, 1)); // difference 0
        script.push(raw_index(3, 2)); // meeting point: `randomBetweenInclusive(63, 64 + 1)` -> the highest, 65
        script.push(0); // no merge
        let mut rng = ScriptedRandom::new(&script);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 64, 4)).unwrap());
        let p = |d: &str, t: &str| pointed(e, d, t, "false");
        let writes: Vec<_> = region_writes(&w)
            .into_iter()
            .filter(|(pos, _, _)| pos.y >= 63 && pos.y <= 64)
            .collect();
        // limit min(4, 65 - 62) = 3 for both (the gaussian sample 4.5 is clamped to it); lo = max(65 - 3, 63) = 63 and
        // hi = min(62 + 3, 65 - 1) = 64: the meeting point is drawn from 63..=65 and is 65: no stalactite, a two block stalagmite
        assert_eq!(
            writes,
            vec![
                (BlockPos::new(4, 63, 4), p("up", "frustum"), 2),
                (BlockPos::new(4, 64, 4), p("up", "tip"), 2)
            ]
        );
    }

    #[test]
    fn a_lava_ceiling_is_not_built_on_and_costs_no_height_draws() {
        let e = env();
        let mut w = pillar(e);
        w.set_state(BlockPos::new(4, 70, 4), state_of(e, "minecraft:lava"))
            .unwrap();
        let f = cluster(e, &[]);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut script = vec![raw_float(HIGH)];
        script.extend(double_0()); // stalactite roll hits, but the ceiling is lava
        script.extend(double_0()); // stalagmite roll hits
        script.push(raw_index(3, 1)); // difference 0 (the stalactite height is 0)
        script.push(0); // merge boolean
        let mut rng = ScriptedRandom::new(&script);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 66, 4)).unwrap());
        assert_eq!(rng.draws, 7);
        let writes = region_writes(&w);
        assert!(writes.iter().all(|(p, _, _)| p.y <= 62), "{writes:?}");
        assert_eq!(writes.len(), 2, "the floor layer only");
    }

    #[test]
    fn a_pool_replaces_the_floor_with_water_only_in_a_sealed_basin() {
        let e = env();
        let f = cluster(
            e,
            &[
                ("wetness", Value::F32(2.0)),
                ("chance_of_speleothem_at_max_distance_from_center", Value::F32(0.0)),
            ],
        );
        // basin: the floor block (4, 62, 4) is stone with stone around it at y = 62 and below
        let w = pillar(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // pool roll (0 < 2.0) hits; both speleothem rolls miss (raw double ~1.0)
        let miss = [67_108_863, 134_217_727];
        let mut script = vec![raw_float(LOW)];
        script.extend(miss);
        script.extend(miss);
        script.push(1); // merge boolean
        let mut rng = ScriptedRandom::new(&script);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 66, 4)).unwrap());
        let writes = region_writes(&w);
        assert_eq!(
            writes,
            vec![(BlockPos::new(4, 62, 4), state_of(e, "minecraft:water"), 2)]
        );
        // not sealed (air beside the floor block): no pool
        let mut w2 = pillar(e);
        w2.set_state(BlockPos::new(5, 62, 4), e.air).unwrap();
        let ctx2 = FeatureCtx::new(e, &w2, None);
        w2.begin_write_trace(true);
        let mut script = vec![raw_float(LOW)];
        script.extend(miss);
        script.extend(miss);
        script.push(1);
        let mut rng = ScriptedRandom::new(&script);
        f.place(&ctx2, &mut rng, BlockPos::new(4, 66, 4)).unwrap();
        assert!(region_writes(&w2).is_empty());
    }

    #[test]
    fn the_origin_must_be_empty_or_water_and_a_column_needs_an_end() {
        let e = env();
        let f = cluster(e, &[]);
        let w = pillar(e);
        let ctx = FeatureCtx::new(e, &w, None);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(!f.place(&ctx, &mut rng, BlockPos::new(4, 62, 4)).unwrap());
        assert_eq!(rng.draws, 0);
        // an open column (no floor and no ceiling within the range) draws nothing
        let w = flat(e, "minecraft:stone", 20, "minecraft:dripstone_caves");
        let ctx = FeatureCtx::new(e, &w, None);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 66, 4)).unwrap());
        assert_eq!(rng.draws, 0);
    }

    #[test]
    fn cluster_configs_are_range_checked() {
        let e = env();
        for (k, v) in [
            ("floor_to_ceiling_search_range", Value::I32(0)),
            ("floor_to_ceiling_search_range", Value::I32(513)),
            ("height_deviation", Value::I32(0)),
            ("max_stalagmite_stalactite_height_diff", Value::I32(65)),
            ("max_distance_from_edge_affecting_chance_of_speleothem", Value::I32(0)),
            ("max_distance_from_center_affecting_height_bias", Value::I32(65)),
            ("chance_of_speleothem_at_max_distance_from_center", Value::F32(1.1)),
            ("density", Value::F32(2.5)),
            ("wetness", Value::F32(-0.5)),
            ("height", Value::I32(0)),
            ("radius", Value::I32(129)),
            ("speleothem_block_layer_thickness", Value::I32(-1)),
        ] {
            let c = cluster_cfg(&[(k, v.clone())]);
            assert!(
                compile(e, "speleothem_cluster", &cfg(&c, "c").unwrap()).is_err(),
                "{k} {v:?}"
            );
        }
    }

    #[test]
    fn the_height_formula_clamps_a_biased_normal_sample() {
        let e = env();
        let Speleothem::Cluster(c) = cluster(e, &[]) else {
            panic!()
        };
        // density 2.0 never fails; dist 0 -> bias = maxHeight / 2 (maxHeight 4 -> 2.0); sample = 2.0 + 0.83 * 3 -> clamp 4
        let mut script = vec![raw_float(LOW)];
        script.extend(double_075());
        script.extend(double_075());
        let mut rng = ScriptedRandom::new(&script);
        assert_eq!(c.speleothem_height(&mut rng, 0, 0, 2.0, 4), 4);
        // density 0.0: `nextFloat() > 0` fails the roll for any non-zero draw: height 0, one draw
        let mut rng = ScriptedRandom::new(&[raw_float(5)]);
        assert_eq!(c.speleothem_height(&mut rng, 0, 0, 0.0, 4), 0);
        assert_eq!(rng.draws, 1);
        // far from the centre the bias is 0: 0 + 0.83 * 3 = 2.5 -> 2
        let mut script = vec![raw_float(LOW)];
        script.extend(double_075());
        script.extend(double_075());
        let mut rng = ScriptedRandom::new(&script);
        assert_eq!(c.speleothem_height(&mut rng, 8, 0, 2.0, 4), 2);
        // the column chance falls off with the distance from the edge
        assert!((c.column_chance(8, 8, 0, 0) - 1.0).abs() < 1e-9);
        assert!((c.column_chance(8, 8, 8, 0) - 0.1).abs() < 1e-6);
    }
}
