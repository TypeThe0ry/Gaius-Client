//! Placement modifiers: compiled from the `placement` list of a placed program and applied with the exact draw order
//! of the vanilla classes.
//!
//! mirror-of: net.minecraft.world.level.levelgen.placement.PlacementContext
//! mirror-of: net.minecraft.world.level.levelgen.placement.PlacementModifier
//! mirror-of: net.minecraft.world.level.levelgen.placement.PlacementFilter
//! mirror-of: net.minecraft.world.level.levelgen.placement.RepeatingPlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.BiomeFilter
//! mirror-of: net.minecraft.world.level.levelgen.placement.BlockPredicateFilter
//! mirror-of: net.minecraft.world.level.levelgen.placement.CountPlacement
//! mirror-of: net.minecraft.world.level.levelgen.feature.CuboidPlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.EnvironmentScanPlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.HeightRangePlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.HeightmapPlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.InSquarePlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.NoiseBasedCountPlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.NoiseThresholdCountPlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.OffsetPlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.RandomChancePlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.RandomlySelectedPlacement
//! mirror-of: net.minecraft.world.level.levelgen.placement.RarityFilter
//! mirror-of: net.minecraft.world.level.levelgen.placement.SurfaceRelativeThresholdFilter
//! mirror-of: net.minecraft.world.level.levelgen.placement.SurfaceWaterDepthFilter

use super::cfg::{cfg, type_name};
use super::env::{ExecEnv, StateInfo};
use super::predicate::{direction_from_name, Pred};
use super::providers::{next_bounded, GenFrame, HeightProv, IntProv};
use super::stats::ExecStats;
use super::survive::{SurviveRules, VanillaSurvive};
use super::world::{heightmap_kind, WorldView};
use super::{budget, ExecError, Res, HM_OCEAN_FLOOR, HM_WORLD_SURFACE};
use crate::features::biome_noise;
use crate::features::dir::Direction;
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// `PlacementContext`: the level (a frozen view), the generation frame anchors resolve against, and the placed
/// feature a `biome` filter asks the biome about (`placeWithBiomeCheck`).
pub struct PlacementContext<'a> {
    pub env: &'a ExecEnv,
    pub world: &'a dyn WorldView,
    pub frame: GenFrame,
    /// Program index of the top-level placed feature; `None` for placements nested inside a feature.
    pub top_feature: Option<usize>,
    pub survive: &'a dyn SurviveRules,
    /// Optional evaluation counters.
    pub stats: Option<&'a ExecStats>,
}

static VANILLA_SURVIVE: VanillaSurvive = VanillaSurvive;

impl<'a> PlacementContext<'a> {
    pub fn new(env: &'a ExecEnv, world: &'a dyn WorldView, top_feature: Option<usize>) -> Self {
        Self {
            env,
            world,
            frame: GenFrame {
                min_y: world.min_y(),
                height: world.height(),
                sea_level: world.sea_level(),
            },
            top_feature,
            survive: &VANILLA_SURVIVE,
            stats: None,
        }
    }

    pub fn with_stats(mut self, stats: Option<&'a ExecStats>) -> Self {
        self.stats = stats;
        self
    }

    /// `getBlockState(pos)` with the image's per-state data.
    pub fn state(&self, pos: BlockPos) -> Res<&'a StateInfo> {
        self.env.state(self.world.state_id(pos)?)
    }

    /// `getHeight(type, x, z)`.
    pub fn height(&self, kind: u8, x: i32, z: i32) -> Res<i32> {
        self.world.heightmap(kind, x, z)
    }

    /// `LevelHeightAccessor.isOutsideBuildHeight(y)`.
    pub fn is_outside_build_height(&self, y: i32) -> bool {
        i64::from(y) < i64::from(self.frame.min_y)
            || i64::from(y) >= i64::from(self.frame.min_y) + i64::from(self.frame.height)
    }
}

#[derive(Clone, Debug)]
pub enum Modifier {
    Biome,
    Count(IntProv),
    BlockPredicateFilter(Pred),
    Cuboid {
        xz: IntProv,
        y: IntProv,
        edges: bool,
        interior: bool,
    },
    EnvironmentScan {
        dir: Direction,
        target: Pred,
        allowed: Pred,
        max_steps: i32,
    },
    HeightRange(HeightProv),
    Heightmap(u8),
    InSquare,
    NoiseBasedCount {
        ratio: i32,
        factor: f64,
        offset: f64,
    },
    NoiseThresholdCount {
        level: f64,
        below: i32,
        above: i32,
    },
    Offset {
        x: IntProv,
        y: IntProv,
        z: IntProv,
    },
    RandomChance(f32),
    RandomlySelected(Vec<Modifier>),
    RarityFilter(i32),
    SurfaceRelativeThreshold {
        heightmap: u8,
        min: i32,
        max: i32,
    },
    SurfaceWaterDepth(i32),
}

/// A placed program: the modifier list of one `PlacedFeature` (its feature is the caller's callback).
#[derive(Clone, Debug)]
pub struct PlacedProgram {
    pub modifiers: Vec<Modifier>,
}

pub fn compile_placed(env: &ExecEnv, value: &Value) -> Res<PlacedProgram> {
    let c = cfg(value, "placed feature")?;
    let list = match c.req("placement")? {
        Value::List(items) => items,
        _ => return Err(ExecError::Config("placement must be a list".into())),
    };
    let modifiers = list
        .iter()
        .map(|v| Modifier::compile(env, v, 0))
        .collect::<Res<Vec<_>>>()?;
    Ok(PlacedProgram { modifiers })
}

impl Modifier {
    /// Index into [`super::stats::MODIFIER_NAMES`].
    pub fn kind(&self) -> usize {
        match self {
            Self::Biome => 0,
            Self::BlockPredicateFilter(_) => 1,
            Self::Count(_) => 2,
            Self::Cuboid { .. } => 3,
            Self::EnvironmentScan { .. } => 4,
            Self::HeightRange(_) => 5,
            Self::Heightmap(_) => 6,
            Self::InSquare => 7,
            Self::NoiseBasedCount { .. } => 8,
            Self::NoiseThresholdCount { .. } => 9,
            Self::Offset { .. } => 10,
            Self::RandomChance(_) => 11,
            Self::RandomlySelected(_) => 12,
            Self::RarityFilter(_) => 13,
            Self::SurfaceRelativeThreshold { .. } => 14,
            Self::SurfaceWaterDepth(_) => 15,
        }
    }

    pub fn compile(env: &ExecEnv, value: &Value, depth: usize) -> Res<Self> {
        if depth > budget::NESTING {
            return Err(ExecError::Budget("placement nesting"));
        }
        let c = cfg(value, "placement modifier")?;
        Ok(match type_name(&c)? {
            "biome" => Self::Biome,
            "count" => Self::Count(IntProv::compile_in_range(c.req("count")?, 0, 4096)?),
            "block_predicate_filter" => Self::BlockPredicateFilter(Pred::compile(env, c.req("predicate")?)?),
            "cuboid" => Self::Cuboid {
                xz: IntProv::compile_in_range(c.req("xz_size")?, 1, 16)?,
                y: IntProv::compile_in_range(c.req("y_size")?, 1, 16)?,
                edges: c.bool_or("include_edges", true)?,
                interior: c.bool_or("include_interior", true)?,
            },
            "environment_scan" => {
                let max_steps = c.i32("max_steps")?;
                if !(1..=32).contains(&max_steps) {
                    return Err(ExecError::Config("max_steps must be in 1..=32".into()));
                }
                let dir = direction_from_name(c.str("direction_of_search")?)?;
                if !matches!(dir, Direction::Up | Direction::Down) {
                    return Err(ExecError::Config("direction_of_search must be vertical".into()));
                }
                Self::EnvironmentScan {
                    dir,
                    target: Pred::compile(env, c.req("target_condition")?)?,
                    allowed: match c.get("allowed_search_condition") {
                        Some(v) => Pred::compile(env, v)?,
                        None => Pred::True,
                    },
                    max_steps,
                }
            }
            "height_range" => Self::HeightRange(HeightProv::compile(c.req("height")?)?),
            "heightmap" => Self::Heightmap(heightmap_kind(c.str("heightmap")?)?),
            "in_square" => Self::InSquare,
            "noise_based_count" => {
                let factor = c.f64("noise_factor")?;
                if !factor.is_finite() || factor == 0.0 {
                    return Err(ExecError::Config("noise_factor must be finite and non-zero".into()));
                }
                Self::NoiseBasedCount {
                    ratio: c.i32("noise_to_count_ratio")?,
                    factor,
                    offset: c.f64_or("noise_offset", 0.0)?,
                }
            }
            "noise_threshold_count" => Self::NoiseThresholdCount {
                level: c.f64("noise_level")?,
                below: c.i32("below_noise")?,
                above: c.i32("above_noise")?,
            },
            "offset" => Self::Offset {
                x: IntProv::compile_in_range(c.req("x")?, -16, 16)?,
                y: IntProv::compile_in_range(c.req("y")?, -16, 16)?,
                z: IntProv::compile_in_range(c.req("z")?, -16, 16)?,
            },
            "random_chance" => {
                let chance = c.f32("chance")?;
                if !(0.0..=1.0).contains(&chance) {
                    return Err(ExecError::Config("chance must be in 0..=1".into()));
                }
                Self::RandomChance(chance)
            }
            "randomly_selected" => match c.req("placements")? {
                Value::List(items) if !items.is_empty() => Self::RandomlySelected(
                    items
                        .iter()
                        .map(|v| Self::compile(env, v, depth + 1))
                        .collect::<Res<Vec<_>>>()?,
                ),
                _ => return Err(ExecError::Config("placements must be a non-empty list".into())),
            },
            "rarity_filter" => {
                let chance = c.i32("chance")?;
                if chance < 1 {
                    return Err(ExecError::Config("chance must be positive".into()));
                }
                Self::RarityFilter(chance)
            }
            "surface_relative_threshold_filter" => Self::SurfaceRelativeThreshold {
                heightmap: heightmap_kind(c.str("heightmap")?)?,
                min: c.i32_or("min_inclusive", i32::MIN)?,
                max: c.i32_or("max_inclusive", i32::MAX)?,
            },
            "surface_water_depth_filter" => Self::SurfaceWaterDepth(c.i32("max_water_depth")?),
            other @ ("count_on_every_layer" | "fixed_placement") => {
                return Err(ExecError::Unsupported(format!(
                    "placement {other} is outside the overworld closure"
                )))
            }
            other => return Err(ExecError::Unsupported(format!("placement {other}"))),
        })
    }

    /// `PlacementModifier.modify(context, random, pos, consumer)`: appends the produced positions to `out`.
    pub fn apply<R: BitRandom>(
        &self,
        ctx: &PlacementContext<'_>,
        r: &mut R,
        pos: BlockPos,
        out: &mut Vec<BlockPos>,
    ) -> Res<()> {
        match self {
            Self::Count(p) => {
                let n = if mutant("count-draw-after-positions") {
                    let n = p.sample(r)?;
                    let _ = p.sample(r)?;
                    n
                } else {
                    p.sample(r)?
                };
                repeat(out, pos, n)
            }
            Self::NoiseBasedCount { ratio, factor, offset } => {
                let scale = if mutant("noise-count-scale") {
                    1.0 / *factor
                } else {
                    *factor
                };
                let noise = f64::from(biome_noise::information(
                    f64::from(pos.x) / scale,
                    f64::from(pos.z) / scale,
                ));
                repeat(out, pos, ((noise + *offset) * f64::from(*ratio)).ceil() as i32)
            }
            Self::NoiseThresholdCount { level, below, above } => {
                let divisor = if mutant("audit-noise-threshold-divisor") {
                    100.0
                } else {
                    200.0
                };
                let noise = f64::from(biome_noise::information(
                    f64::from(pos.x) / divisor,
                    f64::from(pos.z) / divisor,
                ));
                let (b, a) = if mutant("noise-threshold-above-below") {
                    (*above, *below)
                } else {
                    (*below, *above)
                };
                repeat(out, pos, if noise < *level { b } else { a })
            }
            Self::InSquare => {
                let (dx, dz) = if mutant("in-square-xz-swapped") {
                    let z = next_bounded(r, 16)?;
                    let x = next_bounded(r, 16)?;
                    (x, z)
                } else {
                    let x = next_bounded(r, 16)?;
                    let z = next_bounded(r, 16)?;
                    (x, z)
                };
                out.push(BlockPos::new(dx.wrapping_add(pos.x), pos.y, dz.wrapping_add(pos.z)));
                Ok(())
            }
            Self::Offset { x, y, z } => {
                let dx = x.sample(r)?;
                let dy = y.sample(r)?;
                let dz = z.sample(r)?;
                let sign = if mutant("offset-sign") { -1 } else { 1 };
                out.push(pos.offset(sign * dx, sign * dy, sign * dz));
                Ok(())
            }
            Self::HeightRange(h) => {
                let y = h.sample(r, &ctx.frame)?;
                let y = if mutant("height-range-inclusive-off-by-one") {
                    y.wrapping_add(1)
                } else {
                    y
                };
                out.push(BlockPos::new(pos.x, y, pos.z));
                Ok(())
            }
            Self::Heightmap(kind) => {
                let kind = if mutant("heightmap-type-wrong") {
                    (*kind + 1) % 6
                } else {
                    *kind
                };
                let y = ctx.height(kind, pos.x, pos.z)?;
                if y > ctx.frame.min_y || mutant("heightmap-min-y-guard-dropped") {
                    out.push(BlockPos::new(pos.x, y, pos.z));
                }
                Ok(())
            }
            Self::RarityFilter(chance) => {
                let hit = if mutant("rarity-chance-int-draw") {
                    next_bounded(r, *chance)? == 0
                } else {
                    r.next_float() < 1.0f32 / (*chance as f32)
                };
                if hit {
                    out.push(pos);
                }
                Ok(())
            }
            Self::RandomChance(chance) => {
                let hit = if mutant("rarity-f32-as-f64") {
                    f64::from(r.next_float()) < f64::from(*chance) + 1e-9
                } else {
                    r.next_float() < *chance
                };
                if hit {
                    out.push(pos);
                }
                Ok(())
            }
            Self::SurfaceWaterDepth(max) => {
                let ocean_floor = ctx.height(HM_OCEAN_FLOOR, pos.x, pos.z)?;
                let world_surface = ctx.height(HM_WORLD_SURFACE, pos.x, pos.z)?;
                let depth = world_surface.wrapping_sub(ocean_floor);
                let ok = if mutant("surface-depth-compare") {
                    depth < *max
                } else {
                    depth <= *max
                };
                if ok {
                    out.push(pos);
                }
                Ok(())
            }
            Self::SurfaceRelativeThreshold { heightmap, min, max } => {
                let h = i64::from(ctx.height(*heightmap, pos.x, pos.z)?);
                let (lo, hi) = (h + i64::from(*min), h + i64::from(*max));
                let inside = if mutant("surface-relative-exclusive-bounds") {
                    lo < i64::from(pos.y) && i64::from(pos.y) < hi
                } else {
                    lo <= i64::from(pos.y) && i64::from(pos.y) <= hi
                };
                if inside {
                    out.push(pos);
                }
                Ok(())
            }
            Self::BlockPredicateFilter(p) => {
                if p.test(ctx, pos)? {
                    out.push(pos);
                }
                Ok(())
            }
            Self::Biome => {
                let top = ctx.top_feature.ok_or_else(|| {
                    ExecError::Config(
                        "tried to biome check an unregistered feature or one that should not restrict the biome".into(),
                    )
                })?;
                let biome = ctx.world.biome(pos)?;
                let has = if mutant("biome-filter-ignores-hasfeature") {
                    true
                } else {
                    ctx.env.biome_has_feature(biome, top)?
                };
                if has {
                    out.push(pos);
                }
                Ok(())
            }
            Self::Cuboid { xz, y, edges, interior } => {
                let ys = y.sample(r)?;
                let xs = xz.sample(r)?;
                let zs = xz.sample(r)?;
                if mutant("cuboid-edge-interior-swapped") {
                    cuboid(pos, (xs, ys, zs), *interior, *edges, out)
                } else {
                    cuboid(pos, (xs, ys, zs), *edges, *interior, out)
                }
            }
            Self::EnvironmentScan {
                dir,
                target,
                allowed,
                max_steps,
            } => {
                let step = dir.step();
                let step = if mutant("environment-scan-direction") {
                    BlockPos::new(-step.x, -step.y, -step.z)
                } else {
                    step
                };
                let mut p = pos;
                if !allowed.test(ctx, p)? {
                    return Ok(());
                }
                for _ in 0..(*max_steps - i32::from(mutant("audit-envscan-maxsteps-minus1"))) {
                    if target.test(ctx, p)? {
                        out.push(p);
                        return Ok(());
                    }
                    p = p.offset(step.x, step.y, step.z);
                    if ctx.is_outside_build_height(p.y) && !mutant("environment-scan-skips-build-height") {
                        return Ok(());
                    }
                    if !allowed.test(ctx, p)? {
                        break;
                    }
                }
                if target.test(ctx, p)? {
                    out.push(p);
                }
                Ok(())
            }
            Self::RandomlySelected(list) => {
                let index = if mutant("randomly-selected-weights") {
                    0
                } else {
                    next_bounded(r, list.len() as i32)? as usize
                };
                list[index].apply(ctx, r, pos, out)
            }
        }
    }
}

fn repeat(out: &mut Vec<BlockPos>, pos: BlockPos, n: i32) -> Res<()> {
    if n > 0 {
        let n = n as usize;
        if n > budget::MODIFIER_OUTPUTS || out.len() + n > budget::MODIFIER_OUTPUTS {
            return Err(ExecError::Budget("modifier outputs"));
        }
        out.extend(std::iter::repeat_n(pos, n));
    }
    Ok(())
}

/// `CuboidPlacement.modify` after the three size draws: the box `0..=size` per axis, x outermost, z innermost.
fn cuboid(
    origin: BlockPos,
    (xs, ys, zs): (i32, i32, i32),
    edges: bool,
    interior: bool,
    out: &mut Vec<BlockPos>,
) -> Res<()> {
    // sizes are 1..=16 for compiled configs; the guard keeps hand-built ones from spinning
    let cells = (i64::from(xs.max(-1)) + 1) * (i64::from(ys.max(-1)) + 1) * (i64::from(zs.max(-1)) + 1);
    if cells > budget::MODIFIER_OUTPUTS as i64 {
        return Err(ExecError::Budget("cuboid cells"));
    }
    for x in 0..=xs {
        for y in 0..=ys {
            for z in 0..=zs {
                let on_x = x == 0 || x == xs;
                let on_y = y == 0 || y == ys;
                let on_z = z == 0 || z == zs;
                if !edges && ((on_x && on_y) || (on_z && on_y) || (on_x && on_z)) {
                    continue;
                }
                if !interior && x != 0 && x != xs && y != 0 && y != ys && z != 0 && z != zs {
                    continue;
                }
                if out.len() >= budget::MODIFIER_OUTPUTS {
                    return Err(ExecError::Budget("modifier outputs"));
                }
                out.push(origin.offset(x, y, z));
            }
        }
    }
    Ok(())
}
