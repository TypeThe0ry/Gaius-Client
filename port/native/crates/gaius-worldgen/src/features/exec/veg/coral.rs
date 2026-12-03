//! `CoralTreeFeature` and `CoralClawFeature`: a trunk (tree) or a bent claw of nested placed coral blocks. Both only
//! orchestrate positions and draws; the blocks come from the nested placed feature of the configuration.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.CoralTreeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.CoralClawFeature
// mirror-of: net.minecraft.util.Util

use super::nested::{compile_placed_ref, PlacedRef};
use super::Compiled;
use crate::features::dir::{Axis, Direction, Plane};
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::ExecEnv;
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::providers::next_bounded;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::util::shuffle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tree,
    Claw,
}

#[derive(Clone, Debug)]
pub struct Coral {
    kind: Kind,
    feature: PlacedRef,
}

pub fn compile(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Res<Compiled<Coral>> {
    let kind = match ty {
        "coral_tree" => Kind::Tree,
        "coral_claw" => Kind::Claw,
        other => return Err(ExecError::Unsupported(format!("coral feature {other}"))),
    };
    Ok(compile_placed_ref(env, c.req("feature")?)?.map(|feature| Coral { kind, feature }))
}

impl Coral {
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            Kind::Tree => "coral_tree",
            Kind::Claw => "coral_claw",
        }
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        match self.kind {
            Kind::Tree => self.place_tree(ctx, rng, pos),
            Kind::Claw => self.place_claw(ctx, rng, pos),
        }
    }

    /// `CoralTreeFeature.place`.
    fn place_tree(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        let mut at = origin;
        let trunk = next_bounded(rng, 3)?.wrapping_add(1);
        for _ in 0..trunk {
            if !self.feature.place(ctx, rng, at)? {
                // the trunk stops early: the feature still reports success (vanilla returns true here)
                return Ok(!mutant("coral-tree-early-stop-false"));
            }
            at = at.relative(Direction::Up);
        }
        let top = at;
        let branches = next_bounded(rng, 3)?.wrapping_add(2);
        let dirs = Plane::Horizontal.shuffled_copy(rng);
        let take = usize::try_from(branches).unwrap_or(0).min(dirs.len());
        for &dir in &dirs[..take] {
            at = top.relative(dir);
            let length = next_bounded(rng, 5)?.wrapping_add(2);
            let mut since_turn = 0i32;
            for j in 0..length {
                if !self.feature.place(ctx, rng, at)? {
                    break;
                }
                since_turn += 1;
                at = at.relative(Direction::Up);
                let turn = if j == 0 {
                    true
                } else if since_turn >= if mutant("coral-tree-turn-threshold") { 3 } else { 2 } {
                    rng.next_float() < 0.25f32
                } else {
                    false
                };
                if turn {
                    at = at.relative(dir);
                    since_turn = 0;
                }
            }
        }
        Ok(true)
    }

    /// `CoralClawFeature.place`.
    fn place_claw(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        if !self.feature.place(ctx, rng, origin)? {
            return Ok(false);
        }
        let main = Plane::Horizontal.get_random_direction(rng);
        let claws = next_bounded(rng, 2)?.wrapping_add(2);
        let mut dirs = [main, main.clockwise(Axis::Y), main.counter_clockwise(Axis::Y)];
        if !mutant("coral-claw-unshuffled") {
            shuffle(&mut dirs, rng);
        }
        let take = usize::try_from(claws).unwrap_or(0).min(dirs.len());
        for &dir in &dirs[..take] {
            let mut at = origin;
            let stem = next_bounded(rng, 2)?.wrapping_add(1);
            at = at.relative(dir);
            let (grow, arm);
            if dir == main {
                grow = main;
                arm = next_bounded(rng, 3)?.wrapping_add(2);
            } else {
                at = at.relative(Direction::Up);
                let choices = [dir, Direction::Up];
                grow = choices[next_bounded(rng, 2)? as usize];
                arm = next_bounded(rng, 3)?.wrapping_add(3);
            }
            for _ in 0..stem {
                if !self.feature.place(ctx, rng, at)? {
                    break;
                }
                at = at.relative(grow);
            }
            if !mutant("coral-claw-no-step-back") {
                at = at.relative(grow.opposite());
            }
            if !mutant("coral-claw-no-raise") {
                at = at.relative(Direction::Up);
            }
            for _ in 0..arm {
                at = at.relative(main);
                if !self.feature.place(ctx, rng, at)? {
                    break;
                }
                if rng.next_float() < 0.25f32 {
                    at = at.relative(Direction::Up);
                }
            }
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

    /// A coral feature whose nested placed feature puts a coral block where there is air (the filter fails otherwise).
    fn coral(e: &ExecEnv, ty: &str) -> Coral {
        let placed = map(&[
            (
                "feature",
                map(&[
                    ("type", s("minecraft:simple_block")),
                    ("to_place", map(&[("id", s("minecraft:tube_coral_block"))])),
                ]),
            ),
            (
                "placement",
                Value::List(vec![map(&[
                    ("type", s("minecraft:block_predicate_filter")),
                    (
                        "predicate",
                        map(&[("type", s("minecraft:matching_blocks")), ("blocks", s("minecraft:air"))]),
                    ),
                ])]),
            ),
        ]);
        let v = map(&[("type", s(&format!("minecraft:{ty}"))), ("feature", placed)]);
        match compile(e, ty, &cfg(&v, "coral").unwrap()).unwrap() {
            Ok(c) => c,
            Err(m) => panic!("{m}"),
        }
    }

    fn run(e: &ExecEnv, w: &SnapshotWorld, f: &Coral, script: &[i32]) -> (bool, Vec<(i32, i32, i32)>, u64) {
        let ctx = FeatureCtx::new(e, w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(script);
        let r = f.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap();
        assert_eq!(rng.remaining(), 0, "every scripted draw is consumed");
        (
            r,
            region_writes(w).iter().map(|(p, _, _)| (p.x, p.y, p.z)).collect(),
            rng.draws,
        )
    }

    fn world(e: &ExecEnv) -> SnapshotWorld {
        flat(e, "minecraft:stone", 62, "minecraft:warm_ocean")
    }

    /// Trunk of two, two branches (north then east of the shuffled [N, E, S, W]), the north one 4 long.
    fn tree_script() -> Vec<i32> {
        vec![
            raw_index(3, 1), // trunk height 2
            raw_index(3, 0), // two branches
            raw_index(4, 3), // shuffle of the four horizontal directions: keep the order
            raw_index(3, 2),
            raw_index(2, 1),
            raw_index(5, 2), // north branch: 4 blocks
            1 << 23,         // j = 2: nextFloat 0.5, no turn
            0,               // j = 3: nextFloat 0.0 < 0.25: turn (after the last block)
            raw_index(5, 0), // east branch: 2 blocks
        ]
    }

    #[test]
    fn the_coral_tree_grows_a_trunk_then_branches_that_turn_after_the_first_block_and_by_chance() {
        let e = env();
        let w = world(e);
        let (r, writes, draws) = run(e, &w, &coral(e, "coral_tree"), &tree_script());
        assert!(r);
        assert_eq!(draws, 9);
        assert_eq!(
            writes,
            vec![
                (4, 63, 4),
                (4, 64, 4), // trunk
                (4, 65, 3), // north branch: first block beside the top, then up and one step on
                (4, 66, 2),
                (4, 67, 2),
                (4, 68, 2),
                (5, 65, 4), // east branch
                (6, 66, 4),
            ]
        );
    }

    #[test]
    fn the_coral_tree_reports_success_when_the_trunk_is_cut_short_and_draws_nothing_more() {
        let e = env();
        let mut w = world(e);
        w.set_state(BlockPos::new(4, 64, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let (r, writes, draws) = run(e, &w, &coral(e, "coral_tree"), &[raw_index(3, 2)]);
        assert!(r, "vanilla returns true when a trunk block cannot be placed");
        assert_eq!(draws, 1);
        assert_eq!(writes, vec![(4, 63, 4)]);
    }

    #[test]
    fn a_failing_branch_block_ends_that_branch_only() {
        let e = env();
        let mut w = world(e);
        // the second block of the north branch (4, 66, 2) is blocked
        w.set_state(BlockPos::new(4, 66, 2), state_of(e, "minecraft:stone"))
            .unwrap();
        let mut script = tree_script()[..6].to_vec();
        script.push(raw_index(5, 0));
        let (_, writes, draws) = run(e, &w, &coral(e, "coral_tree"), &script);
        assert_eq!(draws, 7, "no chance draws in the cut branch");
        assert_eq!(
            writes,
            vec![(4, 63, 4), (4, 64, 4), (4, 65, 3), (5, 65, 4), (6, 66, 4)],
            "the north branch ends at its failing block, the east branch still grows"
        );
    }

    /// Main direction EAST, two claws (east and south), the east one with a stem of 2 and an arm of 3, the south one
    /// going up with a stem of 1 and an arm of 3.
    fn claw_script() -> Vec<i32> {
        vec![
            raw_index(4, 1), // main direction: horizontal plane index 1 = east
            raw_index(2, 0), // two claws
            raw_index(3, 2), // shuffle of [east, south, north]: keep
            raw_index(2, 1),
            // east claw (the main direction)
            raw_index(2, 1), // stem 2
            raw_index(3, 1), // arm 3
            0,               // arm block 0: nextFloat 0.0 < 0.25: up
            1 << 23,
            1 << 23,
            // south claw
            raw_index(2, 0), // stem 1
            raw_index(2, 1), // grows UP (getRandom([south, up]))
            raw_index(3, 0), // arm 3 + 3 = ... nextInt(3) + 3 = 3
            1 << 23,
            1 << 23,
            1 << 23,
        ]
    }

    #[test]
    fn the_coral_claw_places_the_origin_then_stems_and_arms_in_the_main_direction() {
        let e = env();
        let w = world(e);
        let (r, writes, draws) = run(e, &w, &coral(e, "coral_claw"), &claw_script());
        assert!(r);
        assert_eq!(draws, 15);
        assert_eq!(
            writes,
            vec![
                (4, 63, 4), // the origin
                (5, 63, 4), // east stem
                (6, 63, 4),
                (7, 64, 4), // east arm: up one, then one step east per block; the first block raised the arm
                (8, 65, 4),
                (9, 65, 4),
                (4, 64, 5), // south claw: one up, a stem of one growing up
                (5, 65, 5),
                (6, 65, 5),
                (7, 65, 5),
            ]
        );
    }

    #[test]
    fn a_failing_stem_block_breaks_the_stem_and_the_arm_starts_beside_the_last_placed_block() {
        let e = env();
        let mut w = world(e);
        w.set_state(BlockPos::new(6, 63, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let (_, writes, _) = run(e, &w, &coral(e, "coral_claw"), &claw_script());
        assert_eq!(
            writes[..5],
            vec![(4, 63, 4), (5, 63, 4), (6, 64, 4), (7, 65, 4), (8, 65, 4)],
            "stem broke at (6,63,4); the cursor steps back one and up, then the arm runs east"
        );
        assert_eq!(writes.len(), 9);
    }

    #[test]
    fn the_origin_failing_means_no_draw_and_false() {
        let e = env();
        let mut w = world(e);
        w.set_state(BlockPos::new(4, 63, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let (r, writes, draws) = run(e, &w, &coral(e, "coral_claw"), &[]);
        assert!(!r);
        assert!(writes.is_empty());
        assert_eq!(draws, 0);
    }

    #[test]
    fn an_unimplemented_nested_feature_makes_the_coral_missing() {
        let e = env();
        let placed = map(&[
            ("feature", map(&[("type", s("minecraft:end_spike"))])),
            ("placement", Value::List(vec![])),
        ]);
        let v = map(&[("type", s("minecraft:coral_tree")), ("feature", placed)]);
        assert!(compile(e, "coral_tree", &cfg(&v, "coral").unwrap()).unwrap().is_err());
    }
}
