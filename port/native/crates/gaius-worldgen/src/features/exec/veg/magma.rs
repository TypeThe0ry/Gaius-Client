//! `UnderwaterMagmaFeature` and `levelgen.Column.scan`: find the floor of the water column at the origin, then replace
//! the enclosed solid blocks within a cube around the floor by magma with a per-position probability.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.UnderwaterMagmaFeature
// mirror-of: net.minecraft.world.level.levelgen.Column
// mirror-of: net.minecraft.core.BlockPos

use super::common::{face_occludes_full, info_at, is_block};
use super::Compiled;
use crate::features::dir::Direction;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::ore::coordinate_overflow;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

#[derive(Clone, Debug)]
pub struct Magma {
    floor_search_range: i32,
    radius: i32,
    probability: f32,
    water: u32,
    magma: StateId,
}

/// `UnderwaterMagmaFeature.CODEC`: `floor_search_range` 0..=512, `placement_radius_around_floor` 0..=64 and
/// `placement_probability_per_valid_position` 0.0..=1.0, all required.
pub fn compile(env: &ExecEnv, _ty: &str, c: &Cfg<'_>) -> Res<Compiled<Magma>> {
    let floor_search_range = c.i32("floor_search_range")?;
    if !(0..=512).contains(&floor_search_range) {
        return Err(ExecError::Config("floor_search_range must be in 0..=512".into()));
    }
    let radius = c.i32("placement_radius_around_floor")?;
    if !(0..=64).contains(&radius) {
        return Err(ExecError::Config(
            "placement_radius_around_floor must be in 0..=64".into(),
        ));
    }
    let probability = c.f32("placement_probability_per_valid_position")?;
    if !(0.0..=1.0).contains(&probability) {
        return Err(ExecError::Config(
            "placement_probability_per_valid_position must be in 0..=1".into(),
        ));
    }
    let water = env.block_index("minecraft:water")?;
    let magma = env.default_state(env.block_index("minecraft:magma_block")?)?;
    Ok(Ok(Magma {
        floor_search_range,
        radius,
        probability,
        water,
        magma,
    }))
}

/// `Column.scanDirection`: from `y` step along `dir` while `inside` holds (at most `range - 1` steps); the edge counts
/// when `valid_edge` holds at the final position.
pub fn scan_direction(
    ctx: &FeatureCtx<'_>,
    range: i32,
    inside: &dyn Fn(u32) -> bool,
    valid_edge: &dyn Fn(u32) -> bool,
    start: BlockPos,
    dir: Direction,
) -> Res<Option<i32>> {
    let (x, z) = (start.x, start.z);
    let mut y = start.y;
    let step = dir.step().y;
    let mut i = 1;
    while i < range && inside(info_at(ctx, BlockPos::new(x, y, z))?.block) {
        y = y.checked_add(step).ok_or_else(coordinate_overflow)?;
        i += 1;
    }
    Ok(valid_edge(info_at(ctx, BlockPos::new(x, y, z))?.block).then_some(y))
}

/// `Column.scan(level, pos, range, inside, validEdge)` reduced to what its callers read: `(floor, ceiling)` of the
/// column, `None` when `pos` itself is not inside. (`Column.create` keeps the floor in every variant that has one.)
pub fn column_scan(
    ctx: &FeatureCtx<'_>,
    pos: BlockPos,
    range: i32,
    inside: &dyn Fn(u32) -> bool,
    valid_edge: &dyn Fn(u32) -> bool,
) -> Res<Option<(Option<i32>, Option<i32>)>> {
    if !inside(info_at(ctx, pos)?.block) {
        return Ok(None);
    }
    let up = scan_direction(ctx, range, inside, valid_edge, pos, Direction::Up)?;
    let down = scan_direction(ctx, range, inside, valid_edge, pos, Direction::Down)?;
    Ok(Some((down, up)))
}

impl Magma {
    pub fn type_name(&self) -> &'static str {
        "underwater_magma"
    }

    /// `isVisibleFromOutside(level, pos, face)`: the occlusion shape of that face of the state at `pos` is not a full block.
    fn visible_from_outside(&self, ctx: &FeatureCtx<'_>, pos: BlockPos, face: Direction) -> Res<bool> {
        Ok(!face_occludes_full(info_at(ctx, pos)?, face))
    }

    /// `isWaterOrAir(state)`.
    fn water_or_air(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        let info = info_at(ctx, pos)?;
        Ok(is_block(info, self.water) || (info.is_air() && !mutant("magma-air-exclusion-dropped")))
    }

    /// `isValidPlacement(level, pos)`.
    fn valid_placement(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        if self.water_or_air(ctx, pos)? || self.visible_from_outside(ctx, pos.below(), Direction::Up)? {
            return Ok(false);
        }
        if mutant("magma-skips-horizontal-neighbours") {
            return Ok(true);
        }
        for dir in [Direction::North, Direction::East, Direction::South, Direction::West] {
            if self.visible_from_outside(ctx, pos.relative(dir), dir.opposite())? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        let water = self.water;
        let is_water = move |b: u32| b == water;
        let not_water = move |b: u32| b != water;
        let floor = match column_scan(ctx, origin, self.floor_search_range, &is_water, &not_water)? {
            Some((down, up)) => {
                if mutant("magma-floor-is-ceiling") {
                    up
                } else {
                    down
                }
            }
            None => None,
        };
        let Some(floor_y) = floor else {
            return Ok(false);
        };
        let centre = BlockPos::new(origin.x, floor_y, origin.z);
        let r = self.radius;
        let lo = |v: i32| v.checked_sub(r).ok_or_else(coordinate_overflow);
        let hi = |v: i32| v.checked_add(r).ok_or_else(coordinate_overflow);
        let (x0, y0, z0) = (lo(centre.x)?, lo(centre.y)?, lo(centre.z)?);
        let (x1, y1, z1) = (hi(centre.x)?, hi(centre.y)?, hi(centre.z)?);
        let (w, h, d) = (
            i64::from(x1) - i64::from(x0) + 1,
            i64::from(y1) - i64::from(y0) + 1,
            i64::from(z1) - i64::from(z0) + 1,
        );
        let total = w * h * d;
        let mut count = 0i32;
        // `BlockPos.betweenClosedStream(box)`: x runs fastest, then y, then z; per position the probability draw comes
        // first, then the placement test, then the write (the stream is lazy and sequential)
        for index in 0..total {
            let (ix, iy, iz) = if mutant("magma-iterates-z-fastest") {
                (index / (h * d), (index / d) % h, index % d)
            } else {
                (index % w, (index / w) % h, index / (w * h))
            };
            let pos = BlockPos::new(
                x0.wrapping_add(ix as i32),
                y0.wrapping_add(iy as i32),
                z0.wrapping_add(iz as i32),
            );
            let draw = rng.next_float();
            let hit = if mutant("magma-probability-inclusive") {
                draw <= self.probability
            } else {
                draw < self.probability
            };
            if !hit {
                continue;
            }
            if !self.valid_placement(ctx, pos)? {
                continue;
            }
            ctx.set_block(&*rng, pos, self.magma, 2)?;
            count = count.wrapping_add(1);
        }
        Ok(count > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::cfg::cfg;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::test_support::*;
    use crate::features::exec::world::SnapshotWorld;
    use crate::features::value::Value;

    fn magma(e: &ExecEnv, range: i32, radius: i32, p: f32) -> Magma {
        let v = map(&[
            ("floor_search_range", Value::I32(range)),
            ("placement_radius_around_floor", Value::I32(radius)),
            ("placement_probability_per_valid_position", Value::F32(p)),
            ("type", s("minecraft:underwater_magma")),
        ]);
        match compile(e, "underwater_magma", &cfg(&v, "magma").unwrap()).unwrap() {
            Ok(m) => m,
            Err(m) => panic!("{m}"),
        }
    }

    #[test]
    fn enclosed_air_is_not_a_valid_magma_position() {
        let e = env();
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:ocean");
        let pos = BlockPos::new(4, 60, 4);
        w.set_state(pos, e.air).unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(!magma(e, 10, 0, 1.0).valid_placement(&ctx, pos).unwrap());
    }

    /// Stone up to y = 62 with a water pillar at (4, 58..=62, 4): its floor is the stone at y = 57.
    fn world(e: &ExecEnv) -> SnapshotWorld {
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:ocean");
        fill(
            &mut w,
            BlockPos::new(4, 58, 4),
            BlockPos::new(4, 62, 4),
            state_of(e, "minecraft:water"),
        );
        w
    }

    /// 27 draws of a radius-1 cube: raw 0 is a hit for probability 0.5, `1 << 23` (exactly 0.5) a miss.
    fn script(hits: &[usize]) -> ScriptedRandom {
        ScriptedRandom::new(
            &(0..27)
                .map(|i| if hits.contains(&i) { 0 } else { 1 << 23 })
                .collect::<Vec<_>>(),
        )
    }

    fn written(w: &SnapshotWorld) -> Vec<(i32, i32, i32)> {
        region_writes(w).iter().map(|(p, _, _)| (p.x, p.y, p.z)).collect()
    }

    #[test]
    fn magma_visits_the_cube_around_the_floor_x_fastest_then_y_then_z_with_one_draw_each() {
        let e = env();
        let w = world(e);
        let f = magma(e, 6, 1, 0.5);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = script(&[1, 5, 11]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 62, 4)).unwrap());
        assert_eq!(rng.draws, 27, "one probability draw per position of the 3x3x3 cube");
        assert_eq!(written(&w), vec![(4, 56, 3), (5, 57, 3), (5, 56, 4)]);
        let magma_state = state_of(e, "minecraft:magma_block");
        assert!(region_writes(&w).is_empty(), "the trace is consumed once");
        assert_eq!(at(&w, 4, 56, 3), magma_state);
        assert_eq!(at(&w, 3, 56, 3), state_of(e, "minecraft:stone"));
    }

    #[test]
    fn magma_writes_use_flags_2_and_the_draw_comes_before_the_validity_test() {
        let e = env();
        let w = world(e);
        let f = magma(e, 6, 1, 0.5);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // index 16 = (4, 58, 4): a water position, drawn (hit) but not valid; index 13 = (4, 57, 4): valid
        let mut rng = script(&[16, 13]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 62, 4)).unwrap());
        assert_eq!(rng.draws, 27);
        let writes = region_writes(&w);
        assert_eq!(writes.len(), 1);
        assert_eq!((writes[0].0, writes[0].2), (BlockPos::new(4, 57, 4), 2));
        assert_eq!(at(&w, 4, 58, 4), state_of(e, "minecraft:water"));
        // only invalid positions hit: nothing is placed and the feature reports false
        let w2 = world(e);
        let ctx2 = FeatureCtx::new(e, &w2, None);
        assert!(!f.place(&ctx2, &mut script(&[16]), BlockPos::new(4, 62, 4)).unwrap());
    }

    #[test]
    fn a_position_beside_water_is_visible_from_outside_and_not_valid() {
        let e = env();
        let w = world(e);
        let f = magma(e, 6, 1, 0.5);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // index 15 = (3, 58, 4): its east neighbour is the water pillar, whose west face does not occlude
        assert!(!f.place(&ctx, &mut script(&[15]), BlockPos::new(4, 62, 4)).unwrap());
        assert!(region_writes(&w).is_empty());
        // an open top: remove the stone below (4, 57, 4) -> the block below it is air, visible from above
        let mut w2 = world(e);
        w2.set_state(BlockPos::new(4, 56, 4), e.air).unwrap();
        let ctx2 = FeatureCtx::new(e, &w2, None);
        assert!(!f.place(&ctx2, &mut script(&[13]), BlockPos::new(4, 62, 4)).unwrap());
    }

    #[test]
    fn the_origin_must_be_water_and_the_floor_search_range_bounds_the_scan() {
        let e = env();
        let w = world(e);
        let ctx = FeatureCtx::new(e, &w, None);
        // not water at the origin: no scan result, no draw
        let f = magma(e, 6, 1, 0.5);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(!f.place(&ctx, &mut rng, BlockPos::new(5, 62, 4)).unwrap());
        assert_eq!(rng.draws, 0);
        // five blocks of water below the origin need five moves, i.e. a range of at least 6
        let f5 = magma(e, 5, 1, 0.5);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(!f5.place(&ctx, &mut rng, BlockPos::new(4, 62, 4)).unwrap());
        assert_eq!(rng.draws, 0);
        assert!(f.place(&ctx, &mut script(&[13]), BlockPos::new(4, 62, 4)).unwrap());
    }

    #[test]
    fn the_cube_is_centred_on_the_floor_not_the_ceiling_and_a_hit_needs_a_strict_draw() {
        let e = env();
        let w = world(e);
        let f = magma(e, 6, 1, 0.5);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // the water column's ceiling (open air at y = 63) must not be used: with the floor at 57 index 13 is (4, 57, 4)
        assert!(f.place(&ctx, &mut script(&[13]), BlockPos::new(4, 60, 4)).unwrap());
        assert_eq!(written(&w), vec![(4, 57, 4)]);
        // `nextFloat() < p`: raw 2^23 is exactly 0.5 and does not hit
        let w2 = world(e);
        let ctx2 = FeatureCtx::new(e, &w2, None);
        assert!(!f.place(&ctx2, &mut script(&[]), BlockPos::new(4, 62, 4)).unwrap());
    }

    #[test]
    fn magma_configs_are_range_checked() {
        let e = env();
        for (range, radius, p) in [
            (-1, 1, 0.5f32),
            (513, 1, 0.5),
            (5, -1, 0.5),
            (5, 65, 0.5),
            (5, 1, 1.5),
            (5, 1, -0.1),
        ] {
            let v = map(&[
                ("floor_search_range", Value::I32(range)),
                ("placement_radius_around_floor", Value::I32(radius)),
                ("placement_probability_per_valid_position", Value::F32(p)),
            ]);
            assert!(
                compile(e, "underwater_magma", &cfg(&v, "m").unwrap()).is_err(),
                "{range} {radius} {p}"
            );
        }
    }
}
