//! `RootSystemFeature` (azalea root systems): find a spot above the origin where a tree fits, plant the tree through
//! the nested placed feature, fill the column below with rooted dirt and scatter hanging roots around the origin.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.RootSystemFeature

use super::bsp::Bsp;
use super::common::{face_sturdy, info_at, is_empty_block, is_lava_fluid, is_water_fluid, SUPPORT_FULL};
use super::nested::{compile_placed_ref, PlacedRef};
use super::survive::{can_survive, Rule};
use super::Compiled;
use crate::features::dir::Direction;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::predicate::Pred;
use crate::features::exec::providers::next_bounded;
use crate::features::exec::world::WorldView;
use crate::features::exec::{ExecError, Res, HM_WORLD_SURFACE};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

#[derive(Clone, Debug)]
pub struct RootSystem {
    tree: PlacedRef,
    required_vertical_space_for_tree: i32,
    level_test_distance: i32,
    max_level_deviation: i32,
    root_radius: i32,
    root_replaceable: BlockSet,
    root_state: Bsp,
    root_placement_attempts: i32,
    root_column_max_height: i32,
    hanging_root_radius: i32,
    hanging_roots_vertical_span: i32,
    hanging_root_state: Bsp,
    hanging_root_placement_attempts: i32,
    allowed_vertical_water_for_tree: i32,
    allowed_tree_position: Pred,
}

fn int_in(c: &Cfg<'_>, key: &str, lo: i32, hi: i32) -> Res<i32> {
    let v = c.i32(key)?;
    if !(lo..=hi).contains(&v) {
        return Err(ExecError::Config(format!("{}.{key} must be in {lo}..={hi}", c.what())));
    }
    Ok(v)
}

/// The first state the provider can yield whose `canSurvive` the kernel does not model (the class name).
pub fn unsupported_survive(env: &ExecEnv, provider: &Bsp) -> Option<String> {
    let mut states: Vec<StateId> = Vec::new();
    provider.possible_states(&mut states);
    for s in states {
        let info = env.state(s).ok()?;
        if let Some(Rule::Unsupported(class)) = env.veg.rules.get(info.block as usize) {
            return Some(format!("canSurvive of {class}"));
        }
    }
    None
}

pub fn compile(env: &ExecEnv, _ty: &str, c: &Cfg<'_>) -> Res<Compiled<RootSystem>> {
    let required = int_in(c, "required_vertical_space_for_tree", 1, 64)?;
    let level_test_distance = int_in(c, "level_test_distance", 0, 16)?;
    let max_level_deviation = int_in(c, "max_level_deviation", 0, 64)?;
    let root_radius = int_in(c, "root_radius", 1, 64)?;
    // The vanilla codec permits the full configured range here; malformed typed cases are
    // rejected by their nested codecs (for example matching_block_tag), not by this field.
    let root_attempts = int_in(c, "root_placement_attempts", 1, 256)?;
    let root_height = int_in(c, "root_column_max_height", 1, 4096)?;
    let hanging_radius = int_in(c, "hanging_root_radius", 1, 64)?;
    let hanging_span = int_in(c, "hanging_roots_vertical_span", 1, 16)?;
    let hanging_attempts = int_in(c, "hanging_root_placement_attempts", 1, 256)?;
    let water = int_in(c, "allowed_vertical_water_for_tree", 1, 64)?;
    let replaceable = env.block_set(c.req("root_replaceable")?)?;
    let position = Pred::compile(env, c.req("allowed_tree_position")?)?;
    let root_state = match Bsp::compile(env, c.req("root_state_provider")?)? {
        Ok(p) => p,
        Err(m) => return Ok(Err(m)),
    };
    let hanging_state = match Bsp::compile(env, c.req("hanging_root_state_provider")?)? {
        Ok(p) => p,
        Err(m) => return Ok(Err(m)),
    };
    if let Some(m) = unsupported_survive(env, &hanging_state) {
        return Ok(Err(m));
    }
    let tree = match compile_placed_ref(env, c.req("feature")?)? {
        Ok(t) => t,
        Err(m) => return Ok(Err(m)),
    };
    Ok(Ok(RootSystem {
        tree,
        required_vertical_space_for_tree: required,
        level_test_distance,
        max_level_deviation,
        root_radius,
        root_replaceable: replaceable,
        root_state,
        root_placement_attempts: root_attempts,
        root_column_max_height: root_height,
        hanging_root_radius: hanging_radius,
        hanging_roots_vertical_span: hanging_span,
        hanging_root_state: hanging_state,
        hanging_root_placement_attempts: hanging_attempts,
        allowed_vertical_water_for_tree: water,
        allowed_tree_position: position,
    }))
}

impl RootSystem {
    pub fn type_name(&self) -> &'static str {
        "root_system"
    }

    /// `isAllowedTreeSpace(state, i, allowedWater)`: air, or water while `i + 1 <= allowedWater`.
    fn allowed_tree_space(&self, ctx: &FeatureCtx<'_>, pos: BlockPos, i: i32) -> Res<bool> {
        let info = info_at(ctx, pos)?;
        if info.is_air() {
            return Ok(true);
        }
        let limit = if mutant("root-water-limit-exclusive") {
            i
        } else {
            i.wrapping_add(1)
        };
        Ok(limit <= self.allowed_vertical_water_for_tree && is_water_fluid(ctx.env, info))
    }

    /// `spaceForTree(level, pos)`.
    fn space_for_tree(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        let mut cursor = pos;
        for i in 1..=self.required_vertical_space_for_tree {
            cursor = cursor.above();
            if !self.allowed_tree_space(ctx, cursor, i)? {
                return Ok(false);
            }
        }
        if self.level_test_distance > 0 {
            for i in 0..4 {
                let step = Direction::from_2d_data_value(i).step();
                let d = self.level_test_distance;
                let moved = BlockPos::new(
                    pos.x.wrapping_add(step.x.wrapping_mul(d)),
                    pos.y,
                    pos.z.wrapping_add(step.z.wrapping_mul(d)),
                );
                let below = info_at(ctx, moved.offset(0, self.max_level_deviation.wrapping_neg(), 0))?;
                let above = info_at(ctx, moved.offset(0, self.max_level_deviation, 0))?;
                if below.is_air() || !above.is_air() {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// `placeRootedDirt(level, random, x, z, mutable)`.
    fn place_rooted_dirt(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, x: i32, y: i32, z: i32) -> Res<()> {
        let r = self.root_radius;
        for _ in 0..self.root_placement_attempts {
            let dx = next_bounded(rng, r)?.wrapping_sub(next_bounded(rng, r)?);
            let dz = next_bounded(rng, r)?.wrapping_sub(next_bounded(rng, r)?);
            // `mutable.setWithOffset(mutable, dx, 0, dz)`, and `setX(x).setZ(z)` afterwards: every attempt starts at (x, y, z)
            let pos = BlockPos::new(x.wrapping_add(dx), y, z.wrapping_add(dz));
            if self.root_replaceable.contains(info_at(ctx, pos)?.block) {
                let state = self.root_state.state(ctx, rng, pos)?;
                ctx.set_block(&*rng, pos, state, 2)?;
            }
        }
        Ok(())
    }

    /// `placeDirt(origin, maxY, level, random)`.
    fn place_dirt(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos, max_y: i32) -> Res<()> {
        let mut y = origin.y;
        while y < max_y || (mutant("root-dirt-y-inclusive") && y == max_y) {
            self.place_rooted_dirt(ctx, rng, origin.x, y, origin.z)?;
            y = y.wrapping_add(1);
        }
        Ok(())
    }

    /// `placeDirtAndTree(level, generator, random, mutable, origin)`.
    fn place_dirt_and_tree(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        origin: BlockPos,
        cursor: &mut BlockPos,
    ) -> Res<bool> {
        for i in 0..self.root_column_max_height {
            *cursor = cursor.above();
            if ctx.world.heightmap(HM_WORLD_SURFACE, cursor.x, cursor.z)? < cursor.y
                && !mutant("root-height-check-skipped")
            {
                return Ok(false);
            }
            if (mutant("root-tree-position-ignored") || self.allowed_tree_position.test(&ctx.pctx, *cursor)?)
                && self.space_for_tree(ctx, *cursor)?
            {
                let below = info_at(ctx, cursor.below())?;
                if is_lava_fluid(ctx.env, below) || !below.solid() {
                    return Ok(false);
                }
                if self.tree.place(ctx, rng, *cursor)? {
                    self.place_dirt(ctx, rng, origin, origin.y.wrapping_add(i))?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// `placeRoots(level, random, origin, mutable)`.
    fn place_roots(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<()> {
        for _ in 0..self.hanging_root_placement_attempts {
            let (hr, vs) = (self.hanging_root_radius, self.hanging_roots_vertical_span);
            let dx = next_bounded(rng, hr)?.wrapping_sub(next_bounded(rng, hr)?);
            let dy = next_bounded(rng, vs)?.wrapping_sub(next_bounded(rng, vs)?);
            let dz = next_bounded(rng, hr)?.wrapping_sub(next_bounded(rng, hr)?);
            let pos = origin.offset(dx, dy, dz);
            if is_empty_block(ctx, pos)? {
                let state = self.hanging_root_state.state(ctx, rng, pos)?;
                if (mutant("root-hanging-ignores-survive") || can_survive(ctx, state, pos)?)
                    && face_sturdy(info_at(ctx, pos.above())?, Direction::Down, SUPPORT_FULL)
                {
                    ctx.set_block(&*rng, pos, state, 2)?;
                }
            }
        }
        Ok(())
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        if !info_at(ctx, origin)?.is_air() {
            return Ok(false);
        }
        let mut cursor = origin;
        if self.place_dirt_and_tree(ctx, rng, origin, &mut cursor)? {
            self.place_roots(ctx, rng, origin)?;
        }
        Ok(true)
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

    fn placed(feature: Value) -> Value {
        map(&[("feature", feature), ("placement", Value::List(Vec::new()))])
    }

    fn block(name: &str) -> Value {
        map(&[
            ("type", s("minecraft:simple_block")),
            ("to_place", map(&[("id", s(name))])),
        ])
    }

    fn air_tag() -> Value {
        map(&[("type", s("minecraft:matching_block_tag")), ("tag", s("minecraft:air"))])
    }

    fn root_cfg(extra: &[(&str, Value)]) -> Value {
        let mut f: Vec<(&str, Value)> = vec![
            ("type", s("minecraft:root_system")),
            ("feature", placed(block("minecraft:moss_block"))),
            ("required_vertical_space_for_tree", Value::I32(3)),
            ("level_test_distance", Value::I32(0)),
            ("max_level_deviation", Value::I32(0)),
            ("root_radius", Value::I32(2)),
            ("root_replaceable", s("#minecraft:azalea_root_replaceable")),
            ("root_state_provider", map(&[("id", s("minecraft:rooted_dirt"))])),
            ("root_placement_attempts", Value::I32(2)),
            ("root_column_max_height", Value::I32(100)),
            ("hanging_root_radius", Value::I32(2)),
            ("hanging_roots_vertical_span", Value::I32(2)),
            (
                "hanging_root_state_provider",
                map(&[
                    ("id", s("minecraft:hanging_roots")),
                    ("properties", map(&[("waterlogged", s("false"))])),
                ]),
            ),
            ("hanging_root_placement_attempts", Value::I32(2)),
            ("allowed_vertical_water_for_tree", Value::I32(2)),
            ("allowed_tree_position", air_tag()),
        ];
        for (k, v) in extra {
            f.retain(|(key, _)| key != k);
            f.push((k, v.clone()));
        }
        map(&f)
    }

    fn root(e: &ExecEnv, extra: &[(&str, Value)]) -> RootSystem {
        let v = root_cfg(extra);
        match compile(e, "root_system", &cfg(&v, "r").unwrap()).unwrap() {
            Ok(r) => r,
            Err(m) => panic!("{m}"),
        }
    }

    /// Cave air from y = 63 to 69 over stone (floor y <= 62, ceiling y >= 70); a ring of stone around the column
    /// (4, 63..=65, 4) with the column itself air at y = 63 and stone at y = 64 and 65; a pocket of air at (4, 63, 5) under
    /// stone. All six heightmaps at y = 100 so that the root column may go up.
    fn world(e: &ExecEnv) -> SnapshotWorld {
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:lush_caves");
        let stone = state_of(e, "minecraft:stone");
        fill(&mut w, BlockPos::new(-16, 70, -16), BlockPos::new(31, 90, 31), stone);
        fill(&mut w, BlockPos::new(3, 63, 3), BlockPos::new(5, 65, 5), stone);
        w.set_state(BlockPos::new(4, 63, 4), e.air).unwrap();
        w.set_state(BlockPos::new(4, 63, 5), e.air).unwrap();
        for chunk in 0..9 {
            for kind in 0..6u8 {
                w.set_heightmap(chunk, kind, vec![100; 256]).unwrap();
            }
        }
        w
    }

    fn two(k: i32) -> i32 {
        raw_index(2, k)
    }

    #[test]
    fn the_tree_goes_where_the_position_and_the_space_allow_then_dirt_and_hanging_roots_follow() {
        let e = env();
        let w = world(e);
        let r = root(e, &[]);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // dirt: y = 63 and 64, two attempts each, draws (a, b, c, d) with dx = a - b, dz = c - d
        let mut script = Vec::new();
        for _ in 0..2 {
            script.extend([two(1), two(0), two(0), two(0)]); // dx = +1
            script.extend([two(0), two(1), two(0), two(0)]); // dx = -1
        }
        // hanging roots: attempt 1 at (4, 63, 5): dx 0, dy 0, dz +1; attempt 2 on a solid block
        script.extend([two(0), two(0), two(0), two(0), two(1), two(0)]);
        script.extend([two(1), two(0), two(0), two(0), two(0), two(0)]);
        let mut rng = ScriptedRandom::new(&script);
        assert!(r.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        assert_eq!(rng.remaining(), 0);
        assert_eq!(rng.draws, 28);
        let dirt = state_of(e, "minecraft:rooted_dirt");
        let roots = state_with(e, "minecraft:hanging_roots", &[("waterlogged", "false")]);
        let moss = state_of(e, "minecraft:moss_block");
        assert_eq!(
            region_writes(&w),
            vec![
                (BlockPos::new(4, 66, 4), moss, 2),
                (BlockPos::new(5, 63, 4), dirt, 2),
                (BlockPos::new(3, 63, 4), dirt, 2),
                (BlockPos::new(5, 64, 4), dirt, 2),
                (BlockPos::new(3, 64, 4), dirt, 2),
                (BlockPos::new(4, 63, 5), roots, 2),
            ],
            "stone at y 64 and 65 rejects the first positions, the tree stands at y = 66 (i = 2); dirt for y < 65"
        );
    }

    #[test]
    fn a_hanging_root_state_that_cannot_survive_is_not_placed() {
        let e = env();
        // a moss carpet needs a block below: the pocket (4, 63, 5) has stone above (sturdy) but air below it
        let mut w = world(e);
        w.set_state(BlockPos::new(4, 62, 5), e.air).unwrap();
        let r = root(
            e,
            &[
                (
                    "hanging_root_state_provider",
                    map(&[("id", s("minecraft:moss_carpet"))]),
                ),
                ("root_placement_attempts", Value::I32(1)),
            ],
        );
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut script = Vec::new();
        script.extend([two(0), two(0), two(0), two(0)]); // dirt, y = 63: dx = 0, dz = 0 (the air column: nothing replaced)
        script.extend([two(0), two(0), two(0), two(0)]); // dirt, y = 64: the stone at (4, 64, 4)
        script.extend([two(0), two(0), two(0), two(0), two(1), two(0)]); // hanging root attempt 1 at (4, 63, 5)
        script.extend([two(0), two(0), two(0), two(0), two(0), two(0)]); // attempt 2 at the origin: nothing above it
        let mut rng = ScriptedRandom::new(&script);
        assert!(r.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        let writes = region_writes(&w);
        assert!(
            !writes.iter().any(|(p, _, _)| *p == BlockPos::new(4, 63, 5)),
            "the carpet cannot survive over air: {writes:?}"
        );
    }

    #[test]
    fn the_surface_height_limits_the_upward_search() {
        let e = env();
        let mut w = world(e);
        for chunk in 0..9 {
            w.set_heightmap(chunk, 1, vec![63; 256]).unwrap();
        }
        let r = root(e, &[]);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(
            r.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap(),
            "the feature itself always reports true"
        );
        assert!(region_writes(&w).is_empty());
        assert_eq!(rng.draws, 0);
    }

    #[test]
    fn a_solid_origin_is_not_a_root_system() {
        let e = env();
        let w = world(e);
        let r = root(e, &[]);
        let ctx = FeatureCtx::new(e, &w, None);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(!r.place(&ctx, &mut rng, BlockPos::new(3, 63, 3)).unwrap());
    }

    #[test]
    fn a_tree_that_does_not_fit_leaves_the_world_alone_and_the_loop_ends_at_a_non_solid_floor() {
        let e = env();
        // nothing solid above the origin: the block below the first candidate is air -> false at once
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:lush_caves");
        for chunk in 0..9 {
            for kind in 0..6u8 {
                w.set_heightmap(chunk, kind, vec![100; 256]).unwrap();
            }
        }
        let r = root(e, &[]);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(r.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        assert!(region_writes(&w).is_empty());
        assert_eq!(rng.draws, 0);
        // a nested feature that fails (a lily pad on dry ground) does not place dirt either
        let r = root(e, &[("feature", placed(block("minecraft:lily_pad")))]);
        let w = world(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(r.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        assert!(region_writes(&w).is_empty());
    }

    #[test]
    fn water_in_the_tree_space_is_limited_by_the_allowed_vertical_water() {
        let e = env();
        let r = root(e, &[]);
        let water = state_of(e, "minecraft:water");
        let probe = |wet: &[i32]| {
            let mut w = world(e);
            for y in wet {
                w.set_state(BlockPos::new(10, *y, 10), water).unwrap();
            }
            let ctx = FeatureCtx::new(e, &w, None);
            r.space_for_tree(&ctx, BlockPos::new(10, 64, 10)).unwrap()
        };
        assert!(probe(&[]));
        assert!(probe(&[65]), "water one block above: i = 1, 1 + 1 <= 2");
        assert!(!probe(&[66]), "water two blocks above: i = 2, 3 > 2");
        assert!(!probe(&[67]));
    }

    #[test]
    fn the_level_test_checks_four_sides_below_and_above() {
        let e = env();
        let r = root(
            e,
            &[
                ("level_test_distance", Value::I32(2)),
                ("max_level_deviation", Value::I32(1)),
            ],
        );
        let stone = state_of(e, "minecraft:stone");
        let probe = |edit: &dyn Fn(&mut SnapshotWorld)| {
            let mut w = world(e);
            // around (10, 64, 10) at distance 2: below (y - 1) must be solid-ish (not air) and above (y + 1) air
            for (dx, dz) in [(0, 2), (-2, 0), (0, -2), (2, 0)] {
                w.set_state(BlockPos::new(10 + dx, 63, 10 + dz), stone).unwrap();
            }
            edit(&mut w);
            let ctx = FeatureCtx::new(e, &w, None);
            r.space_for_tree(&ctx, BlockPos::new(10, 64, 10)).unwrap()
        };
        assert!(probe(&|_| {}));
        assert!(
            !probe(&|w| w.set_state(BlockPos::new(10, 63, 12), e.air).unwrap()),
            "air below on the south side"
        );
        assert!(
            !probe(&|w| w.set_state(BlockPos::new(8, 65, 10), stone).unwrap()),
            "stone above on the west side"
        );
    }

    #[test]
    fn vanilla_root_system_codec_rejects_root_nested_hash_tags() {
        let e = env();
        let v = root_cfg(&[(
            "allowed_tree_position",
            map(&[
                ("type", s("minecraft:matching_block_tag")),
                ("tag", s("#minecraft:logs")),
            ]),
        )]);
        assert!(compile(e, "root_system", &cfg(&v, "r").unwrap()).is_err());
    }

    #[test]
    fn a_nested_feature_without_a_body_makes_the_root_system_missing_and_configs_are_range_checked() {
        let e = env();
        let v = root_cfg(&[("feature", placed(map(&[("type", s("minecraft:lake"))])))]);
        match compile(e, "root_system", &cfg(&v, "r").unwrap()).unwrap() {
            Err(m) => assert_eq!(m, "lake"),
            Ok(_) => panic!("lake is missing"),
        }
        for (k, bad) in [
            ("required_vertical_space_for_tree", Value::I32(0)),
            ("level_test_distance", Value::I32(17)),
            ("max_level_deviation", Value::I32(65)),
            ("root_radius", Value::I32(0)),
            ("root_placement_attempts", Value::I32(257)),
            ("root_column_max_height", Value::I32(4097)),
            ("hanging_root_radius", Value::I32(0)),
            ("hanging_roots_vertical_span", Value::I32(17)),
            ("hanging_root_placement_attempts", Value::I32(0)),
            ("allowed_vertical_water_for_tree", Value::I32(65)),
        ] {
            let v = root_cfg(&[(k, bad.clone())]);
            assert!(
                compile(e, "root_system", &cfg(&v, "r").unwrap()).is_err(),
                "{k} {bad:?}"
            );
        }
    }
}
