//! `VegetationPatchFeature` (clay / moss patches on cave floors and ceilings) and `WaterloggedVegetationPatchFeature`
//! (the same with pools of water). The patch positions live in a `java.util.HashSet<BlockPos>` that is iterated to
//! distribute the vegetation, so the draw order is the JDK bucket order: the set is modelled by `JdkHashSet`.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.VegetationPatchFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.WaterloggedVegetationPatchFeature
// mirror-of: net.minecraft.world.level.levelgen.placement.CaveSurface

use super::bsp::Bsp;
use super::common::{bool_name, face_sturdy, info_at, is_empty_block, prop, state_at, with_prop, SUPPORT_FULL};
use super::nested::{compile_placed_ref, PlacedRef};
use super::Compiled;
use crate::features::dir::Direction;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::providers::IntProv;
use crate::features::exec::{ExecError, Res};
use crate::features::jdkhash::JdkHashSet;
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

/// Work bound of one patch (the columns of the square): vanilla has none, a larger one declines.
const MAX_COLUMNS: i64 = 1 << 20;

#[derive(Clone, Debug)]
pub struct VegPatch {
    waterlogged: bool,
    replaceable: BlockSet,
    ground: Bsp,
    vegetation: PlacedRef,
    /// `CaveSurface.getDirection()`: UP for the ceiling, DOWN for the floor.
    surface: Direction,
    depth: IntProv,
    extra_bottom_block_chance: f32,
    vertical_range: i32,
    vegetation_chance: f32,
    xz_radius: IntProv,
    extra_edge_column_chance: f32,
    water: StateId,
}

fn unit(c: &Cfg<'_>, key: &str) -> Res<f32> {
    let v = c.f32(key)?;
    if !(0.0..=1.0).contains(&v) {
        return Err(ExecError::Config(format!("{}.{key} must be in 0..=1", c.what())));
    }
    Ok(v)
}

pub fn compile(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Res<Compiled<VegPatch>> {
    let waterlogged = ty == "waterlogged_vegetation_patch";
    let surface = match c.str("surface")? {
        "floor" => Direction::Down,
        "ceiling" => Direction::Up,
        other => return Err(ExecError::Config(format!("cave surface {other}"))),
    };
    let vertical_range = c.i32("vertical_range")?;
    if !(1..=256).contains(&vertical_range) {
        return Err(ExecError::Config("vertical_range must be in 1..=256".into()));
    }
    let ground = match Bsp::compile(env, c.req("ground_state")?)? {
        Ok(p) => p,
        Err(m) => return Ok(Err(m)),
    };
    let vegetation = match compile_placed_ref(env, c.req("vegetation_feature")?)? {
        Ok(p) => p,
        Err(m) => return Ok(Err(m)),
    };
    Ok(Ok(VegPatch {
        waterlogged,
        replaceable: env.block_set(c.req("replaceable")?)?,
        ground,
        vegetation,
        surface,
        depth: IntProv::compile_in_range(c.req("depth")?, 1, 128)?,
        extra_bottom_block_chance: unit(c, "extra_bottom_block_chance")?,
        vertical_range,
        vegetation_chance: unit(c, "vegetation_chance")?,
        xz_radius: IntProv::compile(c.req("xz_radius")?)?,
        extra_edge_column_chance: unit(c, "extra_edge_column_chance")?,
        water: env.default_state(env.block_index("minecraft:water")?)?,
    }))
}

fn hash_tie(set: &JdkHashSet<BlockPos>) -> Res<()> {
    if set.counters().tie_break_hit {
        // equal hashes in a tree bin are ordered by identity hash in vanilla: not reproducible
        return Err(ExecError::Unsupported("HashSet<BlockPos> tree bin tie".into()));
    }
    Ok(())
}

impl VegPatch {
    pub fn type_name(&self) -> &'static str {
        if self.waterlogged {
            "waterlogged_vegetation_patch"
        } else {
            "vegetation_patch"
        }
    }

    /// `placeGround(level, replaceable, random, mutable, depth)`: `mutable` is advanced along the surface direction
    /// for every block written.
    fn place_ground(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        cursor: &mut BlockPos,
        depth: i32,
    ) -> Res<bool> {
        for i in 0..depth {
            let state = self.ground.state(ctx, rng, *cursor)?;
            let existing = info_at(ctx, *cursor)?;
            if ctx.env.state(state)?.block == existing.block {
                if mutant("patch-ground-continue-moves") {
                    *cursor = cursor.relative(self.surface);
                }
                continue;
            }
            if !self.replaceable.contains(existing.block) {
                return Ok(i != 0);
            }
            ctx.set_block(&*rng, *cursor, state, 2)?;
            *cursor = cursor.relative(self.surface);
        }
        Ok(true)
    }

    /// `VegetationPatchFeature.placeGroundPatch`.
    fn ground_patch(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        origin: BlockPos,
        xr: i32,
        zr: i32,
    ) -> Res<JdkHashSet<BlockPos>> {
        let dir = self.surface;
        let opposite = dir.opposite();
        let columns = (2 * i64::from(xr) + 1)
            .max(0)
            .saturating_mul((2 * i64::from(zr) + 1).max(0));
        if columns > MAX_COLUMNS {
            return Err(ExecError::Budget("vegetation patch columns"));
        }
        let mut set: JdkHashSet<BlockPos> = JdkHashSet::new();
        let mut dx = xr.wrapping_neg();
        while dx <= xr {
            let edge_x = dx == xr.wrapping_neg() || dx == xr;
            let mut dz = zr.wrapping_neg();
            while dz <= zr {
                let edge_z = dz == zr.wrapping_neg() || dz == zr;
                let on_edge = edge_x || edge_z;
                let corner = edge_x && edge_z;
                let edge_only = on_edge && !corner;
                let skip = corner
                    || (edge_only
                        && !mutant("patch-edge-chance-ignored")
                        && (self.extra_edge_column_chance == 0.0 || rng.next_float() > self.extra_edge_column_chance));
                if !skip || mutant("patch-corners-included") && corner {
                    let mut cursor = BlockPos::new(origin.x.wrapping_add(dx), origin.y, origin.z.wrapping_add(dz));
                    let mut i = 0;
                    while info_at(ctx, cursor)?.is_air()
                        && (i < self.vertical_range
                            || (crate::features::random::mutant("audit6-patch-vertical-range-le")
                                && i == self.vertical_range))
                    {
                        cursor = cursor.relative(dir);
                        i += 1;
                    }
                    i = 0;
                    while !info_at(ctx, cursor)?.is_air() && i < self.vertical_range {
                        cursor = cursor.relative(opposite);
                        i += 1;
                    }
                    let mut ground_pos = cursor.relative(dir);
                    let ground = info_at(ctx, ground_pos)?;
                    if is_empty_block(ctx, cursor)? && face_sturdy(ground, opposite, SUPPORT_FULL) {
                        let mut depth = self.depth.sample(rng)?;
                        if self.extra_bottom_block_chance > 0.0
                            && (rng.next_float() < self.extra_bottom_block_chance
                                || mutant("patch-extra-bottom-always"))
                        {
                            depth = depth.wrapping_add(1);
                        }
                        let immutable = ground_pos;
                        if self.place_ground(ctx, rng, &mut ground_pos, depth)? {
                            set.insert(immutable);
                        }
                    }
                }
                dz = dz.wrapping_add(1);
            }
            dx = dx.wrapping_add(1);
        }
        hash_tie(&set)?;
        Ok(set)
    }

    /// `WaterloggedVegetationPatchFeature.isExposed`: some side or the floor of the position is not a full face.
    fn exposed(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        for dir in [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
            Direction::Down,
        ] {
            let n = pos.relative(dir);
            if !face_sturdy(info_at(ctx, n)?, dir.opposite(), SUPPORT_FULL) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The patch of the concrete class: the ground patch and, for the waterlogged one, the water inside it.
    fn patch(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        origin: BlockPos,
        xr: i32,
        zr: i32,
    ) -> Res<JdkHashSet<BlockPos>> {
        let set = self.ground_patch(ctx, rng, origin, xr, zr)?;
        if !self.waterlogged {
            return Ok(set);
        }
        let mut inner: JdkHashSet<BlockPos> = JdkHashSet::new();
        for pos in set.iter() {
            if mutant("patch-waterlogged-exposed-ignored") || !self.exposed(ctx, *pos)? {
                inner.insert(*pos);
            }
        }
        hash_tie(&inner)?;
        for pos in inner.iter() {
            ctx.set_block(&*rng, *pos, self.water, 2)?;
        }
        Ok(inner)
    }

    /// `placeVegetation(level, generator, random, pos)`.
    fn place_vegetation(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        if !self.waterlogged {
            return self.vegetation.place(ctx, rng, pos.relative(self.surface.opposite()));
        }
        // WaterloggedVegetationPatchFeature: the base class at `pos.below()`, then waterlog the block at `pos`
        if self
            .vegetation
            .place(ctx, rng, pos.below().relative(self.surface.opposite()))?
        {
            let state = state_at(ctx, pos)?;
            if prop(ctx.env, state, "waterlogged") == Some("false") {
                if let Some(wet) = with_prop(ctx.env, state, "waterlogged", bool_name(true)) {
                    ctx.set_block(&*rng, pos, wet, 2)?;
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        let xr = self.xz_radius.sample(rng)?.wrapping_add(1);
        let zr = self.xz_radius.sample(rng)?.wrapping_add(1);
        let set = self.patch(ctx, rng, origin, xr, zr)?;
        let mut positions: Vec<BlockPos> = set.iter().copied().collect();
        if mutant("patch-set-order-sorted") {
            positions.sort();
        }
        for pos in positions {
            if self.vegetation_chance > 0.0 && rng.next_float() < self.vegetation_chance {
                self.place_vegetation(ctx, rng, pos)?;
            }
        }
        Ok(!set.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::cfg::cfg;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::test_support::*;
    use crate::features::exec::world::SnapshotWorld;
    use crate::features::jdkhash::JdkHashSet;
    use crate::features::value::Value;

    const LOW: i32 = 0;
    const HIGH: i32 = 15_000_000;

    fn placed(feature: Value) -> Value {
        map(&[("feature", feature), ("placement", Value::List(Vec::new()))])
    }

    fn simple_block(state: Value) -> Value {
        map(&[("type", s("minecraft:simple_block")), ("to_place", state)])
    }

    fn id(name: &str) -> Value {
        map(&[("id", s(name))])
    }

    fn patch_cfg(ty: &str, extra: &[(&str, Value)]) -> Value {
        let mut f: Vec<(&str, Value)> = vec![
            ("type", s(ty)),
            ("replaceable", s("#minecraft:lush_ground_replaceable")),
            ("ground_state", id("minecraft:moss_block")),
            ("vegetation_feature", placed(simple_block(id("minecraft:moss_carpet")))),
            ("surface", s("floor")),
            ("depth", Value::I32(1)),
            ("extra_bottom_block_chance", Value::F32(0.0)),
            ("vertical_range", Value::I32(5)),
            ("vegetation_chance", Value::F32(0.0)),
            ("xz_radius", Value::I32(1)),
            ("extra_edge_column_chance", Value::F32(1.0)),
        ];
        for (k, v) in extra {
            f.retain(|(key, _)| key != k);
            f.push((k, v.clone()));
        }
        map(&f)
    }

    fn patch(e: &ExecEnv, ty: &str, extra: &[(&str, Value)]) -> VegPatch {
        let v = patch_cfg(ty, extra);
        match compile(e, ty, &cfg(&v, "p").unwrap()).unwrap() {
            Ok(p) => p,
            Err(m) => panic!("{m}"),
        }
    }

    fn world(e: &ExecEnv) -> SnapshotWorld {
        flat(e, "minecraft:stone", 62, "minecraft:lush_caves")
    }

    fn run(p: &VegPatch, w: &SnapshotWorld, rng: &mut ScriptedRandom) -> (bool, Vec<(BlockPos, StateId, i32)>) {
        let e = env();
        let ctx = FeatureCtx::new(e, w, None);
        w.begin_write_trace(true);
        let r = p.place(&ctx, rng, BlockPos::new(4, 63, 4)).unwrap();
        (r, region_writes(w))
    }

    /// The columns of a radius-1 patch (loop radius 2) in `placeGroundPatch` order without the four corners.
    fn columns() -> Vec<(i32, i32)> {
        let mut v = Vec::new();
        for dx in -2..=2i32 {
            for dz in -2..=2i32 {
                if dx.abs() == 2 && dz.abs() == 2 {
                    continue;
                }
                v.push((4 + dx, 4 + dz));
            }
        }
        v
    }

    #[test]
    fn the_ground_patch_skips_corners_draws_for_edge_columns_only_and_writes_in_loop_order() {
        let e = env();
        let w = world(e);
        let p = patch(e, "vegetation_patch", &[]);
        // the 12 edge columns draw `nextFloat() > 1.0` (never true); interior columns draw nothing
        let mut rng = ScriptedRandom::new(&[raw_float(LOW); 12]);
        let (placed_something, writes) = run(&p, &w, &mut rng);
        assert!(placed_something);
        assert_eq!(rng.draws, 12);
        let moss = state_of(e, "minecraft:moss_block");
        let want: Vec<_> = columns()
            .into_iter()
            .map(|(x, z)| (BlockPos::new(x, 62, z), moss, 2))
            .collect();
        assert_eq!(want.len(), 21);
        assert_eq!(
            writes, want,
            "x outer, z inner, the stone surface becomes moss, flags 2"
        );
    }

    #[test]
    fn a_zero_edge_chance_skips_edge_columns_without_a_draw() {
        let e = env();
        let w = world(e);
        let p = patch(e, "vegetation_patch", &[("extra_edge_column_chance", Value::F32(0.0))]);
        let mut rng = ScriptedRandom::new(&[]);
        let (ok, writes) = run(&p, &w, &mut rng);
        assert!(ok);
        assert_eq!(rng.draws, 0);
        assert_eq!(writes.len(), 9, "only the 3x3 interior");
    }

    #[test]
    fn ground_search_stops_after_exactly_vertical_range_air_blocks() {
        let e = env();
        // From y=63, one downward step ends at y=62; its neighbour y=61 is air.
        // A second step would incorrectly discover the stone floor at y=60.
        let w = flat(e, "minecraft:stone", 60, "minecraft:lush_caves");
        let p = patch(
            e,
            "vegetation_patch",
            &[
                ("vertical_range", Value::I32(1)),
                ("extra_edge_column_chance", Value::F32(0.0)),
            ],
        );
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        let ground = p.ground_patch(&ctx, &mut rng, BlockPos::new(4, 63, 4), 1, 1).unwrap();
        assert!(ground.is_empty(), "the floor lies one step beyond the search range");
        assert!(region_writes(&w).is_empty());
        assert_eq!(rng.draws, 0);
    }

    #[test]
    fn an_edge_draw_above_the_chance_skips_that_column() {
        let e = env();
        let w = world(e);
        let p = patch(e, "vegetation_patch", &[("extra_edge_column_chance", Value::F32(0.5))]);
        // the first edge column (-2, -1) draws above 0.5 and is skipped, the other 11 edges are kept
        let mut script = vec![raw_float(HIGH)];
        script.extend([raw_float(LOW); 11]);
        let mut rng = ScriptedRandom::new(&script);
        let (_, writes) = run(&p, &w, &mut rng);
        assert_eq!(writes.len(), 20);
        assert!(!writes.iter().any(|(pos, _, _)| *pos == BlockPos::new(2, 62, 3)));
    }

    #[test]
    fn vegetation_is_distributed_in_java_hash_set_order_one_float_per_position() {
        let e = env();
        let w = world(e);
        let p = patch(e, "vegetation_patch", &[("vegetation_chance", Value::F32(1.0))]);
        let mut script = vec![raw_float(LOW); 12];
        script.extend([raw_float(LOW); 21]);
        let mut rng = ScriptedRandom::new(&script);
        let (_, writes) = run(&p, &w, &mut rng);
        assert_eq!(rng.draws, 12 + 21);
        let carpets: Vec<BlockPos> = writes
            .iter()
            .filter(|(pos, _, _)| pos.y == 63)
            .map(|(pos, _, _)| *pos)
            .collect();
        assert_eq!(carpets.len(), 21);
        let mut set: JdkHashSet<BlockPos> = JdkHashSet::new();
        for (x, z) in columns() {
            set.insert(BlockPos::new(x, 62, z));
        }
        let want: Vec<BlockPos> = set.iter().map(|q| q.above()).collect();
        assert_eq!(
            carpets, want,
            "vegetation goes to `pos.relative(opposite surface)` in JDK iteration order"
        );
        let loop_order: Vec<BlockPos> = columns().into_iter().map(|(x, z)| BlockPos::new(x, 63, z)).collect();
        assert_ne!(
            carpets, loop_order,
            "the HashSet order differs from the insertion order"
        );
        let mut sorted = carpets.clone();
        sorted.sort();
        assert_ne!(carpets, sorted);
    }

    #[test]
    fn a_column_without_a_sturdy_floor_or_with_air_below_contributes_nothing() {
        let e = env();
        let w = flat(e, "minecraft:air", 62, "minecraft:lush_caves");
        let p = patch(e, "vegetation_patch", &[]);
        let mut rng = ScriptedRandom::new(&[raw_float(LOW); 12]);
        let (ok, writes) = run(&p, &w, &mut rng);
        assert!(!ok, "an empty set is `false`");
        assert!(writes.is_empty());
    }

    #[test]
    fn ground_blocks_that_are_already_the_ground_state_are_skipped_without_moving_down() {
        let e = env();
        let mut w = world(e);
        let moss = state_of(e, "minecraft:moss_block");
        // the column (4, 4): moss on the surface, stone below; depth 2 -> the moss is skipped twice (the cursor stays)
        w.set_state(BlockPos::new(4, 62, 4), moss).unwrap();
        let p = patch(
            e,
            "vegetation_patch",
            &[("depth", Value::I32(2)), ("extra_edge_column_chance", Value::F32(0.0))],
        );
        let mut rng = ScriptedRandom::new(&[]);
        let (_, writes) = run(&p, &w, &mut rng);
        assert!(!writes.iter().any(|(pos, _, _)| pos.x == 4 && pos.z == 4), "{writes:?}");
        assert_eq!(at(&w, 4, 61, 4), state_of(e, "minecraft:stone"));
        // and the other columns of the 3x3 got two blocks each
        assert_eq!(writes.len(), 8 * 2);
    }

    #[test]
    fn a_non_replaceable_block_ends_the_column_and_reports_whether_anything_was_placed() {
        let e = env();
        let mut w = world(e);
        // (4, 4): obsidian below the surface block; (5, 4): obsidian on the surface itself
        w.set_state(BlockPos::new(4, 61, 4), state_of(e, "minecraft:obsidian"))
            .unwrap();
        w.set_state(BlockPos::new(5, 62, 4), state_of(e, "minecraft:obsidian"))
            .unwrap();
        let p = patch(
            e,
            "vegetation_patch",
            &[("depth", Value::I32(3)), ("extra_edge_column_chance", Value::F32(0.0))],
        );
        let mut rng = ScriptedRandom::new(&[]);
        let (ok, writes) = run(&p, &w, &mut rng);
        assert!(ok);
        let moss = state_of(e, "minecraft:moss_block");
        assert_eq!(at(&w, 4, 62, 4), moss);
        assert_eq!(
            at(&w, 4, 61, 4),
            state_of(e, "minecraft:obsidian"),
            "the second block is not replaceable"
        );
        assert_eq!(
            at(&w, 5, 62, 4),
            state_of(e, "minecraft:obsidian"),
            "nothing placed in that column: not part of the set"
        );
        assert!(!writes.iter().any(|(pos, _, _)| *pos == BlockPos::new(5, 62, 4)));
    }

    #[test]
    fn the_extra_bottom_block_needs_a_draw_below_the_chance() {
        let e = env();
        let p = patch(
            e,
            "vegetation_patch",
            &[
                ("extra_bottom_block_chance", Value::F32(0.5)),
                ("extra_edge_column_chance", Value::F32(0.0)),
            ],
        );
        let w = world(e);
        // 9 interior columns: the first draws below 0.5 (depth 2), the rest above (depth 1)
        let mut script = vec![raw_float(LOW)];
        script.extend([raw_float(HIGH); 8]);
        let mut rng = ScriptedRandom::new(&script);
        let (_, writes) = run(&p, &w, &mut rng);
        assert_eq!(rng.draws, 9);
        assert_eq!(writes.len(), 10);
        assert_eq!(at(&w, 3, 61, 3), state_of(e, "minecraft:moss_block"));
        assert_eq!(at(&w, 3, 62, 4), state_of(e, "minecraft:moss_block"));
        assert_eq!(at(&w, 3, 61, 4), state_of(e, "minecraft:stone"));
    }

    #[test]
    fn the_ceiling_surface_grows_downwards_from_the_ceiling_block() {
        let e = env();
        let mut w = flat(e, "minecraft:air", 0, "minecraft:lush_caves");
        fill(
            &mut w,
            BlockPos::new(-16, 70, -16),
            BlockPos::new(31, 90, 31),
            state_of(e, "minecraft:stone"),
        );
        let p = patch(
            e,
            "vegetation_patch",
            &[("surface", s("ceiling")), ("extra_edge_column_chance", Value::F32(0.0))],
        );
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(p.place(&ctx, &mut rng, BlockPos::new(4, 66, 4)).unwrap());
        let writes = region_writes(&w);
        assert_eq!(writes.len(), 9);
        assert!(writes
            .iter()
            .all(|(pos, st, _)| pos.y == 70 && *st == state_of(e, "minecraft:moss_block")));
    }

    #[test]
    fn a_waterlogged_patch_floods_the_unexposed_positions_in_hash_order_and_waterlogs_the_vegetation() {
        let e = env();
        let mut w = world(e);
        // (7, 62, 4) is open to the east of the edge column (6, 4): that position is exposed
        w.set_state(BlockPos::new(7, 62, 4), e.air).unwrap();
        let sea_pickle = map(&[
            ("type", s("minecraft:simple_block")),
            (
                "to_place",
                map(&[
                    ("id", s("minecraft:sea_pickle")),
                    ("properties", map(&[("pickles", s("1")), ("waterlogged", s("false"))])),
                ]),
            ),
        ]);
        let p = patch(
            e,
            "waterlogged_vegetation_patch",
            &[
                ("vegetation_chance", Value::F32(1.0)),
                ("vegetation_feature", placed(sea_pickle)),
            ],
        );
        let mut script = vec![raw_float(LOW); 12];
        script.extend([raw_float(LOW); 20]);
        let mut rng = ScriptedRandom::new(&script);
        let (ok, writes) = run(&p, &w, &mut rng);
        assert!(ok);
        assert_eq!(rng.draws, 12 + 20);
        let moss = state_of(e, "minecraft:moss_block");
        let water = state_of(e, "minecraft:water");
        let moss_writes: Vec<_> = writes.iter().filter(|(_, st, _)| *st == moss).collect();
        assert_eq!(moss_writes.len(), 21);
        assert_eq!(
            writes.iter().filter(|(_, st, _)| *st == water).count(),
            20,
            "21 positions minus the exposed one"
        );
        // the exposed position keeps its moss, the 20 others carry a waterlogged sea pickle (placed at the ground position)
        assert_eq!(at(&w, 6, 62, 4), moss);
        let pickle = state_with(e, "minecraft:sea_pickle", &[("pickles", "1"), ("waterlogged", "true")]);
        assert_eq!(at(&w, 4, 62, 4), pickle);
        assert_eq!(at(&w, 3, 62, 3), pickle);
        // the order of the water writes is the iteration order of the first set minus the exposed element
        let mut set: JdkHashSet<BlockPos> = JdkHashSet::new();
        for (x, z) in columns() {
            set.insert(BlockPos::new(x, 62, z));
        }
        let mut inner = JdkHashSet::new();
        for q in set.iter() {
            if *q != BlockPos::new(6, 62, 4) {
                inner.insert(*q);
            }
        }
        let water_order: Vec<BlockPos> = writes
            .iter()
            .filter(|(_, st, _)| *st == water)
            .map(|(pos, _, _)| *pos)
            .collect();
        assert_eq!(water_order, inner.iter().copied().collect::<Vec<_>>());
    }

    #[test]
    fn nested_features_without_a_body_make_the_patch_missing_and_bad_configs_are_errors() {
        let e = env();
        let tree = map(&[("type", s("minecraft:lake"))]);
        let v = patch_cfg("vegetation_patch", &[("vegetation_feature", placed(tree))]);
        match compile(e, "vegetation_patch", &cfg(&v, "p").unwrap()).unwrap() {
            Err(m) => assert_eq!(m, "lake"),
            Ok(_) => panic!("a lake is not implemented"),
        }
        for (k, bad) in [
            ("vertical_range", Value::I32(0)),
            ("vertical_range", Value::I32(257)),
            ("depth", Value::I32(0)),
            ("depth", Value::I32(129)),
            ("vegetation_chance", Value::F32(1.5)),
            ("extra_bottom_block_chance", Value::F32(-0.5)),
            ("extra_edge_column_chance", Value::F32(f32::NAN)),
            ("surface", s("wall")),
            ("xz_radius", Value::Null),
        ] {
            let v = patch_cfg("vegetation_patch", &[(k, bad.clone())]);
            assert!(
                compile(e, "vegetation_patch", &cfg(&v, "p").unwrap()).is_err(),
                "{k} {bad:?}"
            );
        }
    }
}
