//! `HugeRedMushroomFeature` and `HugeBrownMushroomFeature` (`AbstractHugeMushroomFeature`): a stem of 4..=6 (twice that
//! one time in twelve) blocks under a cap of the configured providers, placed only where the volume holds air or leaves.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.AbstractHugeMushroomFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.HugeRedMushroomFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.HugeBrownMushroomFeature
// mirror-of: net.minecraft.world.level.block.HugeMushroomBlock

use super::bsp::Bsp;
use super::common::{bool_name, has_prop, info_at, with_prop};
use super::Compiled;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::ore::coordinate_overflow;
use crate::features::exec::predicate::Pred;
use crate::features::exec::providers::next_bounded;
use crate::features::exec::world::WorldView;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Red,
    Brown,
}

#[derive(Clone, Debug)]
pub struct Mushroom {
    kind: Kind,
    cap: Bsp,
    stem: Bsp,
    radius: i32,
    can_place_on: Pred,
    replaceable: BlockSet,
    leaves: BlockSet,
}

/// Largest `foliage_radius` the kernel runs (vanilla accepts any int; a larger one declines the chunk).
const MAX_RADIUS: i32 = 64;

pub fn compile(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Res<Compiled<Mushroom>> {
    let kind = match ty {
        "huge_red_mushroom" => Kind::Red,
        "huge_brown_mushroom" => Kind::Brown,
        other => return Err(ExecError::Unsupported(format!("mushroom feature {other}"))),
    };
    let radius = c.i32_or("foliage_radius", 2)?;
    if radius.unsigned_abs() > MAX_RADIUS as u32 {
        return Err(ExecError::Budget("mushroom foliage radius"));
    }
    let cap = match Bsp::compile(env, c.req("cap_provider")?)? {
        Ok(p) => p,
        Err(m) => return Ok(Err(m)),
    };
    let stem = match Bsp::compile(env, c.req("stem_provider")?)? {
        Ok(p) => p,
        Err(m) => return Ok(Err(m)),
    };
    Ok(Ok(Mushroom {
        kind,
        cap,
        stem,
        radius,
        can_place_on: Pred::compile(env, c.req("can_place_on")?)?,
        replaceable: env.tag("minecraft:replaceable_by_mushrooms")?.clone(),
        leaves: env.tag("minecraft:leaves")?.clone(),
    }))
}

impl Mushroom {
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            Kind::Red => "huge_red_mushroom",
            Kind::Brown => "huge_brown_mushroom",
        }
    }

    /// `getTreeRadiusForHeight(-1, -1, foliageRadius, y)` as `isValidPosition` calls it.
    fn radius_for_height(&self, y: i32) -> i32 {
        match self.kind {
            Kind::Red => {
                // y < p2 && y >= p2 - 3 -> radius; y == p2 -> radius; else 0 (p2 = -1)
                if (-4..-1).contains(&y) || y == -1 {
                    self.radius
                } else {
                    0
                }
            }
            Kind::Brown => {
                if y <= 3 && !mutant("mushroom-brown-radius-always") {
                    0
                } else {
                    self.radius
                }
            }
        }
    }

    /// `AbstractHugeMushroomFeature.placeMushroomBlock`: only into air or `replaceable_by_mushrooms`, flags 3.
    fn place_block(&self, ctx: &FeatureCtx<'_>, rng: &impl BitRandom, at: BlockPos, state: StateId) -> Res<()> {
        let existing = info_at(ctx, at)?;
        if existing.is_air() || self.replaceable.contains(existing.block) || mutant("mushroom-replaces-anything") {
            ctx.set_block(rng, at, state, 3)?;
        }
        Ok(())
    }

    fn valid_position(&self, ctx: &FeatureCtx<'_>, pos: BlockPos, height: i32) -> Res<bool> {
        let y = pos.y;
        let min_y = ctx.world.min_y();
        let max_y = min_y.wrapping_add(ctx.world.height()).wrapping_sub(1);
        if y < min_y.wrapping_add(1) || y.wrapping_add(height).wrapping_add(1) > max_y {
            return Ok(false);
        }
        if !self.can_place_on.test(&ctx.pctx, pos.below())? {
            return Ok(false);
        }
        for dy in 0..=height {
            let r = self.radius_for_height(dy);
            let mut i = r.wrapping_neg();
            while i <= r {
                let mut j = r.wrapping_neg();
                while j <= r {
                    let s = info_at(ctx, pos.offset(i, dy, j))?;
                    if !s.is_air() && !self.leaves.contains(s.block) {
                        return Ok(false);
                    }
                    j = j.checked_add(1).ok_or_else(coordinate_overflow)?;
                }
                i = i.checked_add(1).ok_or_else(coordinate_overflow)?;
            }
        }
        Ok(true)
    }

    /// `getTreeHeight`: `nextInt(3) + 4`, doubled when `nextInt(12) == 0` (both draws always happen).
    fn tree_height(rng: &mut impl BitRandom) -> Res<i32> {
        let mut h = next_bounded(rng, 3)?.wrapping_add(4);
        if next_bounded(
            rng,
            if crate::features::random::mutant("audit6-mushroom-double-11") {
                11
            } else {
                12
            },
        )? == 0
            && !mutant("mushroom-height-never-doubled")
        {
            h = h.wrapping_mul(2);
        }
        Ok(h)
    }

    /// The cap state with the four side properties set (and `up` for the red cap); `None` when the provider's state
    /// lacks one of the properties, in which case the unchanged state is placed (vanilla `hasProperty` chain).
    fn sided(
        ctx: &FeatureCtx<'_>,
        state: StateId,
        with_up: Option<bool>,
        west: bool,
        east: bool,
        north: bool,
        south: bool,
    ) -> Res<StateId> {
        let env = ctx.env;
        let needs_up = with_up.is_some();
        if !(has_prop(env, state, "west")
            && has_prop(env, state, "east")
            && has_prop(env, state, "north")
            && has_prop(env, state, "south")
            && (!needs_up || has_prop(env, state, "up")))
        {
            return Ok(state);
        }
        let mut s = state;
        let set = |s: StateId, name: &str, v: bool| {
            with_prop(env, s, name, bool_name(v)).ok_or_else(|| ExecError::Config(format!("mushroom block {name}")))
        };
        if let Some(up) = with_up {
            s = set(s, "up", up)?;
        }
        s = set(s, "west", west)?;
        s = set(s, "east", east)?;
        s = set(s, "north", north)?;
        s = set(s, "south", south)?;
        Ok(s)
    }

    fn make_cap(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos, height: i32) -> Res<()> {
        let r0 = self.radius;
        match self.kind {
            Kind::Red => {
                let mut y = height.wrapping_sub(3);
                while y <= height {
                    let r = if y < height { r0 } else { r0.wrapping_sub(1) };
                    let inner = r0.wrapping_sub(if mutant("mushroom-red-inner-off-by-one") { 1 } else { 2 });
                    let mut i = r.wrapping_neg();
                    while i <= r {
                        let mut j = r.wrapping_neg();
                        while j <= r {
                            let x_edge = i == r.wrapping_neg() || i == r;
                            let z_edge = j == r.wrapping_neg() || j == r;
                            let skip = y < height && x_edge == z_edge;
                            if !skip || mutant("mushroom-red-keeps-corners") {
                                let at = pos.offset(i, y, j);
                                let state = self.cap.state(ctx, rng, pos)?;
                                let state = Self::sided(
                                    ctx,
                                    state,
                                    Some(
                                        y >= height.wrapping_sub(if mutant("mushroom-red-up-top-only") {
                                            0
                                        } else {
                                            1
                                        }),
                                    ),
                                    i < inner.wrapping_neg(),
                                    i > inner,
                                    j < inner.wrapping_neg(),
                                    j > inner,
                                )?;
                                self.place_block(ctx, rng, at, state)?;
                            }
                            j = j.checked_add(1).ok_or_else(coordinate_overflow)?;
                        }
                        i = i.checked_add(1).ok_or_else(coordinate_overflow)?;
                    }
                    y = y.checked_add(1).ok_or_else(coordinate_overflow)?;
                }
            }
            Kind::Brown => {
                let mut i = r0.wrapping_neg();
                while i <= r0 {
                    let mut j = r0.wrapping_neg();
                    while j <= r0 {
                        let min_i = i == r0.wrapping_neg();
                        let max_i = i == r0;
                        let min_j = j == r0.wrapping_neg();
                        let max_j = j == r0;
                        let x_edge = min_i || max_i;
                        let z_edge = min_j || max_j;
                        if !(x_edge && z_edge) || mutant("mushroom-brown-keeps-corners") {
                            let at = pos.offset(i, height, j);
                            let one = 1i32.wrapping_sub(r0);
                            let west = min_i || (z_edge && i == one);
                            let east = max_i || (z_edge && i == r0.wrapping_sub(1));
                            let north = min_j || (x_edge && j == one);
                            let south = max_j || (x_edge && j == r0.wrapping_sub(1));
                            let state = self.cap.state(ctx, rng, pos)?;
                            let state = Self::sided(ctx, state, None, west, east, north, south)?;
                            self.place_block(ctx, rng, at, state)?;
                        }
                        j = j.checked_add(1).ok_or_else(coordinate_overflow)?;
                    }
                    i = i.checked_add(1).ok_or_else(coordinate_overflow)?;
                }
            }
        }
        Ok(())
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        let height = Self::tree_height(rng)?;
        if !self.valid_position(ctx, pos, height)? {
            return Ok(false);
        }
        if mutant("mushroom-stem-before-cap") {
            self.place_trunk(ctx, rng, pos, height)?;
            self.make_cap(ctx, rng, pos, height)?;
        } else {
            self.make_cap(ctx, rng, pos, height)?;
            self.place_trunk(ctx, rng, pos, height)?;
        }
        Ok(true)
    }

    fn place_trunk(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos, height: i32) -> Res<()> {
        for dy in 0..height.max(0) {
            let at = pos.offset(0, dy, 0);
            let state = self.stem.state(ctx, rng, pos)?;
            self.place_block(ctx, rng, at, state)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::cfg::cfg;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::prop;
    use crate::features::exec::veg::common::test_support::*;
    use crate::features::exec::world::SnapshotWorld;
    use crate::features::value::Value;

    fn block_state(id: &str, props: &[(&str, &str)]) -> Value {
        map(&[
            ("id", s(id)),
            (
                "properties",
                map(&props.iter().map(|(k, v)| (*k, s(v))).collect::<Vec<_>>()),
            ),
        ])
    }

    fn mushroom(e: &ExecEnv, red: bool, radius: Option<i32>) -> Mushroom {
        let (ty, cap, tag) = if red {
            (
                "huge_red_mushroom",
                block_state(
                    "minecraft:red_mushroom_block",
                    &[
                        ("down", "false"),
                        ("east", "true"),
                        ("north", "true"),
                        ("south", "true"),
                        ("up", "true"),
                        ("west", "true"),
                    ],
                ),
                "minecraft:huge_red_mushroom_can_place_on",
            )
        } else {
            (
                "huge_brown_mushroom",
                block_state(
                    "minecraft:brown_mushroom_block",
                    &[
                        ("down", "false"),
                        ("east", "true"),
                        ("north", "true"),
                        ("south", "true"),
                        ("up", "true"),
                        ("west", "true"),
                    ],
                ),
                "minecraft:huge_brown_mushroom_can_place_on",
            )
        };
        let stem = block_state(
            "minecraft:mushroom_stem",
            &[
                ("down", "false"),
                ("east", "true"),
                ("north", "true"),
                ("south", "true"),
                ("up", "false"),
                ("west", "true"),
            ],
        );
        let mut fields = vec![
            ("type", s(&format!("minecraft:{ty}"))),
            ("cap_provider", cap),
            ("stem_provider", stem),
            (
                "can_place_on",
                map(&[("type", s("minecraft:matching_block_tag")), ("tag", s(tag))]),
            ),
        ];
        if let Some(r) = radius {
            fields.push(("foliage_radius", Value::I32(r)));
        }
        let v = map(&fields);
        match compile(e, ty, &cfg(&v, "mushroom").unwrap()).unwrap() {
            Ok(m) => m,
            Err(m) => panic!("{m}"),
        }
    }

    fn ground(e: &ExecEnv, red: bool) -> &'static str {
        let tag = if red {
            "minecraft:huge_red_mushroom_can_place_on"
        } else {
            "minecraft:huge_brown_mushroom_can_place_on"
        };
        assert!(
            e.tag(tag).unwrap().contains(e.block_index("minecraft:dirt").unwrap()),
            "dirt is in {tag}"
        );
        "minecraft:dirt"
    }

    fn world(e: &ExecEnv, red: bool) -> SnapshotWorld {
        flat(e, ground(e, red), 62, "minecraft:dark_forest")
    }

    fn run(e: &ExecEnv, w: &SnapshotWorld, f: &Mushroom, script: &[i32]) -> (bool, Vec<(BlockPos, StateId, i32)>, u64) {
        let ctx = FeatureCtx::new(e, w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(script);
        let r = f.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap();
        (r, region_writes(w), rng.draws)
    }

    fn flags(e: &ExecEnv, st: StateId) -> String {
        ["up", "west", "east", "north", "south"]
            .iter()
            .map(|n| match prop(e, st, n) {
                Some("true") => '1',
                Some(_) => '0',
                None => '-',
            })
            .collect()
    }

    #[test]
    fn a_red_mushroom_caps_the_rim_rows_and_the_top_disc_then_places_the_stem() {
        let e = env();
        let w = world(e, true);
        let f = mushroom(e, true, None);
        // height = nextInt(3) + 4 = 5, nextInt(12) != 0
        let (r, writes, draws) = run(e, &w, &f, &[raw_index(3, 1), raw_index(12, 5)]);
        assert!(r);
        assert_eq!(draws, 2);
        assert!(writes.iter().all(|(_, _, f)| *f == 3), "setBlockAndUpdate: flags 3");
        // cap rows y = 2, 3, 4 (radius 2: the 12 non-corner rim cells), y = 5 (radius 1: 9 cells), stem 0..=4
        assert_eq!(writes.len(), 3 * 12 + 9 + 5);
        // first write: y = 2, i = -2, j = -1 (the corner j = -2 is skipped)
        assert_eq!(writes[0].0, BlockPos::new(2, 65, 3));
        let cell = |x: i32, y: i32, z: i32| flags(e, at(&w, x, y, z));
        // up west east north south
        assert_eq!(cell(2, 65, 4), "01000", "i = -2: west only (inner = 0)");
        assert_eq!(cell(6, 66, 4), "00100", "i = 2, y = 3: east only, up false below h - 1");
        assert_eq!(cell(4, 67, 2), "10010", "j = -2, y = 4: up and north");
        assert_eq!(cell(4, 68, 4), "10000", "top centre: up only");
        assert_eq!(cell(3, 68, 3), "11010", "top row corner: up, west, north");
        let stem: Vec<_> = writes
            .iter()
            .filter(|(_, s, _)| prop(e, *s, "down").is_some() && at(&w, 4, 63, 4) == *s)
            .collect();
        assert_eq!(stem.len(), 5, "five stem blocks (y 63..=67 relative 0..4)");
        assert_eq!(prop(e, at(&w, 4, 67, 4), "up"), Some("false"));
        assert_eq!(prop(e, at(&w, 4, 67, 4), "west"), Some("true"));
        // the cap goes first, the stem last
        assert_eq!(writes[writes.len() - 1].0, BlockPos::new(4, 67, 4));
    }

    #[test]
    fn mushroom_double_height_draw_uses_twelve_not_eleven_outcomes() {
        // Raw 11 is the final non-doubling outcome of nextInt(12), but zero for nextInt(11).
        let mut rng = ScriptedRandom::new(&[raw_index(3, 0), 11]);
        assert_eq!(Mushroom::tree_height(&mut rng).unwrap(), 4);
        assert_eq!(rng.draws, 2);
        assert_eq!(rng.remaining(), 0);
    }

    #[test]
    fn one_in_twelve_the_height_doubles() {
        let e = env();
        let w = world(e, true);
        let f = mushroom(e, true, None);
        let (r, writes, _) = run(e, &w, &f, &[raw_index(3, 0), raw_index(12, 0)]);
        assert!(r);
        let stems = writes
            .iter()
            .filter(|(p, _, _)| p.x == 4 && p.z == 4 && p.y < 63 + 8)
            .count();
        assert_eq!(stems, 8, "(0 + 4) * 2 stem blocks");
    }

    #[test]
    fn the_red_volume_check_reads_only_the_stem_column_and_allows_leaves() {
        let e = env();
        let f = mushroom(e, true, None);
        let script = [raw_index(3, 1), raw_index(12, 5)];
        let mut w = world(e, true);
        w.set_state(BlockPos::new(4, 66, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let (r, writes, draws) = run(e, &w, &f, &script);
        assert!(!r && writes.is_empty() && draws == 2, "a solid block in the column");
        let mut w = world(e, true);
        // leaves in the column are fine; a stone beside the column (inside the cap volume) is not read
        w.set_state(BlockPos::new(4, 66, 4), state_of(e, "minecraft:oak_leaves"))
            .unwrap();
        w.set_state(BlockPos::new(6, 65, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let (r, writes, _) = run(e, &w, &f, &script);
        assert!(r);
        assert_eq!(
            at(&w, 6, 65, 4),
            state_of(e, "minecraft:stone"),
            "caps never replace a solid block"
        );
        assert_eq!(writes.len(), 3 * 12 + 9 + 5 - 1);
    }

    #[test]
    fn the_floor_and_the_world_height_are_checked_before_anything_is_read() {
        let e = env();
        let f = mushroom(e, true, None);
        let w = flat(e, "minecraft:stone", 62, "minecraft:dark_forest");
        let (r, writes, draws) = run(e, &w, &f, &[raw_index(3, 1), raw_index(12, 5)]);
        assert!(
            !r && writes.is_empty() && draws == 2,
            "stone is not in the can_place_on tag"
        );
        let w = world(e, true);
        let ctx = FeatureCtx::new(e, &w, None);
        let mut rng = ScriptedRandom::new(&[raw_index(3, 1), raw_index(12, 5)]);
        assert!(
            !f.place(&ctx, &mut rng, BlockPos::new(4, 316, 4)).unwrap(),
            "316 + 5 + 1 > 319"
        );
        let mut rng = ScriptedRandom::new(&[raw_index(3, 1), raw_index(12, 5)]);
        assert!(
            !f.place(&ctx, &mut rng, BlockPos::new(4, -64, 4)).unwrap(),
            "y < minY + 1"
        );
    }

    #[test]
    fn a_brown_mushroom_is_one_flat_cap_at_the_stem_height_without_corners() {
        let e = env();
        let w = world(e, false);
        let f = mushroom(e, false, Some(3));
        let (r, writes, draws) = run(e, &w, &f, &[raw_index(3, 1), raw_index(12, 5)]);
        assert!(r);
        assert_eq!(draws, 2);
        // 7x7 minus the 4 corners at y = 63 + 5, then 5 stem blocks
        assert_eq!(writes.len(), 45 + 5);
        assert!(writes[..45].iter().all(|(p, _, _)| p.y == 68));
        assert_eq!(
            writes[0].0,
            BlockPos::new(1, 68, 2),
            "i = -3 first, j = -2 (j = -3 is a corner)"
        );
        let cell = |x: i32, z: i32| flags(e, at(&w, x, 68, z));
        // up (from the provider: true) west east north south
        assert_eq!(cell(1, 4), "11000", "i = -3, j = 0: west");
        assert_eq!(cell(2, 1), "11010", "i = -2, j = -3: west (rim, i = 1 - r) and north");
        assert_eq!(cell(4, 4), "10000", "the centre has no side faces");
        assert_eq!(cell(3, 7), "10001", "i = -1, j = 3: south only");
        assert_eq!(
            cell(1, 6),
            "11001",
            "i = -3, j = 2: west (rim) and south (x rim, j = r - 1)"
        );
        assert_eq!(cell(2, 6), "10000", "i = -2, j = 2 is interior");
    }

    #[test]
    fn the_brown_volume_check_uses_the_foliage_radius_only_above_the_fourth_row() {
        let e = env();
        let f = mushroom(e, false, Some(3));
        let script = [raw_index(3, 1), raw_index(12, 5)];
        let mut w = world(e, false);
        w.set_state(BlockPos::new(7, 66, 4), state_of(e, "minecraft:stone"))
            .unwrap(); // dy = 3: radius 0
        assert!(run(e, &w, &f, &script).0);
        let mut w = world(e, false);
        w.set_state(BlockPos::new(7, 67, 4), state_of(e, "minecraft:stone"))
            .unwrap(); // dy = 4: radius 3
        let (r, writes, _) = run(e, &w, &f, &script);
        assert!(!r && writes.is_empty());
    }

    #[test]
    fn the_foliage_radius_defaults_to_two_and_is_bounded() {
        let e = env();
        assert_eq!(mushroom(e, true, None).radius, 2);
        assert_eq!(mushroom(e, false, None).radius, 2);
        let v = map(&[
            ("type", s("minecraft:huge_red_mushroom")),
            ("foliage_radius", Value::I32(i32::MAX)),
        ]);
        assert!(compile(e, "huge_red_mushroom", &cfg(&v, "m").unwrap()).is_err());
    }
}
