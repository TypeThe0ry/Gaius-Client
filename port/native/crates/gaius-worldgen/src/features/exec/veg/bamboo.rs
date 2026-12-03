//! `BambooFeature`: a bamboo stalk of 5..=16 blocks at an empty position that can host bamboo, optionally with a
//! podzol patch around it, capped by the three leaf states.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.BambooFeature
// mirror-of: net.minecraft.world.level.block.BambooStalkBlock

use super::common::{info_at, is_empty_block, with_prop};
use super::Compiled;
use crate::features::dir::Direction;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::ore::coordinate_overflow;
use crate::features::exec::providers::next_bounded;
use crate::features::exec::world::WorldView;
use crate::features::exec::{ExecError, Res, HM_WORLD_SURFACE};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

#[derive(Clone, Debug)]
pub struct Bamboo {
    probability: f32,
    /// `BAMBOO_TRUNK`, `BAMBOO_FINAL_LARGE`, `BAMBOO_TOP_LARGE`, `BAMBOO_TOP_SMALL`.
    trunk: StateId,
    final_large: StateId,
    top_large: StateId,
    top_small: StateId,
    podzol: StateId,
    supports_bamboo: BlockSet,
    podzol_replaceable: BlockSet,
}

/// `BambooFeature.CODEC`: `probability` 0.0..=1.0 (required).
pub fn compile(env: &ExecEnv, _ty: &str, c: &Cfg<'_>) -> Res<Compiled<Bamboo>> {
    let probability = c.f32("probability")?;
    if !(0.0..=1.0).contains(&probability) {
        return Err(ExecError::Config("probability must be in 0..=1".into()));
    }
    let Ok(supports_bamboo) = env.tag("minecraft:supports_bamboo") else {
        return Ok(Err("bamboo (the image lacks the supports_bamboo tag)".into()));
    };
    let supports_bamboo = supports_bamboo.clone();
    let podzol_replaceable = env.tag("minecraft:beneath_bamboo_podzol_replaceable")?.clone();
    let bamboo = env.default_state(env.block_index("minecraft:bamboo")?)?;
    let set = |s: StateId, name: &str, value: &str| {
        with_prop(env, s, name, value).ok_or_else(|| ExecError::Config(format!("bamboo has no {name}={value}")))
    };
    // static initialiser: age 1, leaves none, stage 0; then leaves/stage variations of the trunk
    let trunk = set(set(set(bamboo, "age", "1")?, "leaves", "none")?, "stage", "0")?;
    let final_large = set(set(trunk, "leaves", "large")?, "stage", "1")?;
    let top_large = set(trunk, "leaves", "large")?;
    let top_small = set(trunk, "leaves", "small")?;
    Ok(Ok(Bamboo {
        probability,
        trunk,
        final_large,
        top_large,
        top_small,
        podzol: env.default_state(env.block_index("minecraft:podzol")?)?,
        supports_bamboo,
        podzol_replaceable,
    }))
}

impl Bamboo {
    pub fn type_name(&self) -> &'static str {
        "bamboo"
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        let mut placed = 0u32;
        let mut planted = false;
        let mut at = origin;
        if is_empty_block(ctx, at)? {
            // `Blocks.BAMBOO.defaultBlockState().canSurvive`: the block below is in `supports_bamboo`
            let below = info_at(ctx, at.below())?;
            if self.supports_bamboo.contains(below.block) {
                planted = true;
                let height = next_bounded(
                    rng,
                    if crate::features::random::mutant("audit6-bamboo-height-11") {
                        11
                    } else {
                        12
                    },
                )?
                .wrapping_add(5);
                if rng.next_float() < self.probability || mutant("bamboo-podzol-always") {
                    let r = next_bounded(rng, 4)?.wrapping_add(1);
                    let mut x = origin.x.checked_sub(r).ok_or_else(coordinate_overflow)?;
                    let x_end = origin.x.checked_add(r).ok_or_else(coordinate_overflow)?;
                    while x <= x_end {
                        let mut z = origin.z.checked_sub(r).ok_or_else(coordinate_overflow)?;
                        let z_end = origin.z.checked_add(r).ok_or_else(coordinate_overflow)?;
                        while z <= z_end {
                            let (dx, dz) = (x - origin.x, z - origin.z);
                            let outside = dx * dx + dz * dz > r * r;
                            if !outside || mutant("bamboo-podzol-square") {
                                let top = ctx.world.heightmap(HM_WORLD_SURFACE, x, z)?;
                                let p = BlockPos::new(x, top.checked_sub(1).ok_or_else(coordinate_overflow)?, z);
                                let s = info_at(ctx, p)?;
                                if self.podzol_replaceable.contains(s.block) {
                                    ctx.set_block(&*rng, p, self.podzol, 2)?;
                                }
                            }
                            z = z.checked_add(1).ok_or_else(coordinate_overflow)?;
                        }
                        x = x.checked_add(1).ok_or_else(coordinate_overflow)?;
                    }
                }
                let mut k = 0;
                while k < height && is_empty_block(ctx, at)? {
                    ctx.set_block(&*rng, at, self.trunk, 2)?;
                    at = at.relative(Direction::Up);
                    k += 1;
                }
                if at.y.wrapping_sub(origin.y) >= 3 || mutant("bamboo-cap-always") {
                    ctx.set_block(&*rng, at, self.final_large, 2)?;
                    at = at.relative(Direction::Down);
                    ctx.set_block(&*rng, at, self.top_large, 2)?;
                    at = at.relative(Direction::Down);
                    ctx.set_block(&*rng, at, self.top_small, 2)?;
                }
            }
            // the counter is bumped for every empty position, whether or not the bamboo could survive there
            if planted || !mutant("bamboo-counts-only-planted") {
                placed += 1;
            }
        }
        Ok(placed > 0)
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

    fn bamboo(e: &ExecEnv, p: f32) -> Bamboo {
        let v = map(&[("type", s("minecraft:bamboo")), ("probability", Value::F32(p))]);
        match compile(e, "bamboo", &cfg(&v, "bamboo").unwrap()).unwrap() {
            Ok(b) => b,
            Err(m) => panic!("{m}"),
        }
    }

    /// The `supports_bamboo` tag is an implicit tag added by WP6 fork C: an image baked before it skips these tests
    /// (the coordinator regenerates the image; the mutation loop runs against the private regenerated one).
    fn image_has_tag(e: &ExecEnv) -> bool {
        let ok = e.tag("minecraft:supports_bamboo").is_ok();
        if !ok {
            eprintln!("SKIPPED: the committed image lacks the supports_bamboo tag");
        }
        ok
    }

    fn world(e: &ExecEnv) -> SnapshotWorld {
        let w = flat(e, "minecraft:dirt", 62, "minecraft:jungle");
        let dirt = e.block_index("minecraft:dirt").unwrap();
        assert!(
            e.tag("minecraft:supports_bamboo").unwrap().contains(dirt),
            "dirt supports bamboo"
        );
        w
    }

    fn leaves(e: &ExecEnv, w: &SnapshotWorld, y: i32) -> (String, String, String) {
        let st = at(w, 4, y, 4);
        let g = |n| prop(e, st, n).unwrap().to_owned();
        (g("age"), g("leaves"), g("stage"))
    }

    #[test]
    fn a_stalk_without_podzol_draws_height_then_the_probability_and_caps_the_top_three_blocks() {
        let e = env();
        if !image_has_tag(e) {
            return;
        }
        let w = world(e);
        let f = bamboo(e, 0.0);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // height = nextInt(12) + 5 = 8, nextFloat() = 0.5 is not below 0.0
        let mut rng = ScriptedRandom::new(&[raw_index(12, 3), 1 << 23]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        assert_eq!(rng.draws, 2);
        assert_eq!(rng.remaining(), 0);
        let writes = region_writes(&w);
        // eight trunk blocks (63..=70) then the cap at 71 and the two blocks below it
        let ys: Vec<i32> = writes.iter().map(|(p, _, _)| p.y).collect();
        assert_eq!(ys, vec![63, 64, 65, 66, 67, 68, 69, 70, 71, 70, 69]);
        assert!(writes.iter().all(|(_, _, fl)| *fl == 2));
        assert_eq!(leaves(e, &w, 63), ("1".into(), "none".into(), "0".into()));
        assert_eq!(leaves(e, &w, 68), ("1".into(), "none".into(), "0".into()));
        assert_eq!(leaves(e, &w, 69), ("1".into(), "small".into(), "0".into()), "TOP_SMALL");
        assert_eq!(leaves(e, &w, 70), ("1".into(), "large".into(), "0".into()), "TOP_LARGE");
        assert_eq!(
            leaves(e, &w, 71),
            ("1".into(), "large".into(), "1".into()),
            "FINAL_LARGE"
        );
    }

    #[test]
    fn bamboo_height_draw_includes_the_sixteenth_stalk_block() {
        let e = env();
        assert!(image_has_tag(e), "the height regression requires the baked bamboo tag");
        let w = world(e);
        let f = bamboo(e, 0.0);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // Raw 11 yields nextInt(12) == 11, but nextInt(11) == 0.
        let mut rng = ScriptedRandom::new(&[11, 1 << 23]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        assert_eq!(rng.draws, 2);
        let writes = region_writes(&w);
        assert_eq!(
            writes.len(),
            16 + 3,
            "sixteen stalk writes followed by three cap writes"
        );
        assert_eq!(writes[15].0.y, 78);
        assert_eq!(writes[16].0.y, 79);
    }

    #[test]
    fn a_podzol_patch_covers_the_disc_of_the_drawn_radius_before_the_stalk() {
        let e = env();
        if !image_has_tag(e) {
            return;
        }
        let w = world(e);
        let f = bamboo(e, 1.0);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // height 5, probability draw 0.0 < 1.0, radius nextInt(4) + 1 = 2
        let mut rng = ScriptedRandom::new(&[raw_index(12, 0), 0, raw_index(4, 1)]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        assert_eq!(rng.draws, 3);
        let podzol = state_of(e, "minecraft:podzol");
        let writes = region_writes(&w);
        let patch: Vec<_> = writes.iter().filter(|(_, s, _)| *s == podzol).collect();
        let mut want = 0;
        for dx in -2i32..=2 {
            for dz in -2i32..=2 {
                if dx * dx + dz * dz <= 4 {
                    want += 1;
                    assert_eq!(at(&w, 4 + dx, 62, 4 + dz), podzol, "({dx},{dz})");
                }
            }
        }
        assert_eq!(want, 13);
        assert_eq!(patch.len(), 13, "the circle, not the square");
        assert!(patch.iter().all(|(p, _, f)| p.y == 62 && *f == 2));
        assert_eq!(
            at(&w, 6, 62, 6),
            state_of(e, "minecraft:dirt"),
            "corner of the square stays"
        );
        // the patch comes first: the first write is at x = 2 (outer loop), z = 4: (-2, -2) and (-2, -1) lie outside the circle
        assert_eq!((writes[0].0.x, writes[0].0.z), (2, 4));
        assert_eq!(writes.len(), 13 + 5 + 3);
    }

    #[test]
    fn an_unsupported_floor_places_nothing_but_still_counts_the_empty_position() {
        let e = env();
        if !image_has_tag(e) {
            return;
        }
        let w = flat(e, "minecraft:stone", 62, "minecraft:jungle");
        assert!(!e
            .tag("minecraft:supports_bamboo")
            .unwrap()
            .contains(e.block_index("minecraft:stone").unwrap()));
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(bamboo(e, 1.0).place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        assert_eq!(rng.draws, 0);
        assert!(region_writes(&w).is_empty());
    }

    #[test]
    fn a_blocked_position_is_false_and_a_short_stalk_gets_no_leaves() {
        let e = env();
        if !image_has_tag(e) {
            return;
        }
        let mut w = world(e);
        w.set_state(BlockPos::new(4, 63, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        {
            let ctx = FeatureCtx::new(e, &w, None);
            assert!(!bamboo(e, 1.0)
                .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 63, 4))
                .unwrap());
        }
        let mut w = world(e);
        w.set_state(BlockPos::new(4, 65, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(bamboo(e, 0.0)
            .place(
                &ctx,
                &mut ScriptedRandom::new(&[raw_index(12, 4), 1 << 23]),
                BlockPos::new(4, 63, 4)
            )
            .unwrap());
        let ys: Vec<i32> = region_writes(&w).iter().map(|(p, _, _)| p.y).collect();
        assert_eq!(
            ys,
            vec![63, 64],
            "the stalk stops under the stone and two blocks get no cap"
        );
    }

    #[test]
    fn invalid_configurations_are_errors() {
        let e = env();
        if !image_has_tag(e) {
            return;
        }
        for p in [Value::F32(1.5), Value::F32(-0.1), Value::F32(f32::NAN), Value::I32(1)] {
            let v = map(&[("type", s("minecraft:bamboo")), ("probability", p)]);
            assert!(compile(e, "bamboo", &cfg(&v, "bamboo").unwrap()).is_err());
        }
    }
}
