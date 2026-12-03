//! `OverlayFeature`: every placed feature of the list is run at the origin through the placer; the result is the
//! OR of all of them (no short circuit, unlike `sequence`).
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.OverlayFeature

use super::nested::{compile_placed_ref, PlacedRef};
use super::Compiled;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::ExecEnv;
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

#[derive(Clone, Debug)]
pub struct Overlay {
    features: Vec<PlacedRef>,
}

pub fn compile(env: &ExecEnv, _ty: &str, c: &Cfg<'_>) -> Res<Compiled<Overlay>> {
    let Value::List(items) = c.req("features")? else {
        return Err(ExecError::Config("overlay features must be a list".into()));
    };
    let mut features = Vec::with_capacity(items.len());
    for item in items {
        match compile_placed_ref(env, item)? {
            Ok(p) => features.push(p),
            Err(missing) => return Ok(Err(missing)),
        }
    }
    Ok(Ok(Overlay { features }))
}

impl Overlay {
    pub fn type_name(&self) -> &'static str {
        "overlay"
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        let mut placed = false;
        for f in &self.features {
            let r = f.place(ctx, rng, pos)?;
            placed |= r;
            if mutant("overlay-short-circuits") && r {
                return Ok(true);
            }
        }
        Ok(placed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::cfg::cfg;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::test_support::*;

    /// `{feature: {type: simple_block, to_place: {id}}, placement: [offset x, (filter that never matches)]}`.
    fn placed(block: &str, dx: i32, never: bool) -> Value {
        let mut placement = vec![map(&[
            ("type", s("minecraft:offset")),
            ("x", Value::I32(dx)),
            ("y", Value::I32(0)),
            ("z", Value::I32(0)),
        ])];
        if never {
            placement.push(map(&[
                ("type", s("minecraft:block_predicate_filter")),
                (
                    "predicate",
                    map(&[
                        ("type", s("minecraft:matching_blocks")),
                        ("blocks", s("minecraft:diamond_block")),
                    ]),
                ),
            ]));
        }
        map(&[
            (
                "feature",
                map(&[
                    ("type", s("minecraft:simple_block")),
                    ("to_place", map(&[("id", s(block))])),
                ]),
            ),
            ("placement", Value::List(placement)),
        ])
    }

    fn overlay(e: &ExecEnv, items: Vec<Value>) -> Overlay {
        let v = map(&[("type", s("minecraft:overlay")), ("features", Value::List(items))]);
        match compile(e, "overlay", &cfg(&v, "overlay").unwrap()).unwrap() {
            Ok(o) => o,
            Err(m) => panic!("{m}"),
        }
    }

    #[test]
    fn overlay_runs_every_feature_and_ors_the_results_without_short_circuit() {
        let e = env();
        let w = flat(e, "minecraft:stone", 62, "minecraft:plains");
        let f = overlay(
            e,
            vec![
                placed("minecraft:glass", 0, false),
                placed("minecraft:diamond_ore", 1, true), // never places: false
                placed("minecraft:gold_block", 2, false),
            ],
        );
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        let writes = region_writes(&w);
        assert_eq!(
            writes.iter().map(|(p, _, f)| (p.x, p.y, p.z, *f)).collect::<Vec<_>>(),
            vec![(4, 63, 4, 2), (6, 63, 4, 2)],
            "the first feature does not stop the third"
        );
        assert_eq!(at(&w, 4, 63, 4), state_of(e, "minecraft:glass"));
        assert_eq!(at(&w, 6, 63, 4), state_of(e, "minecraft:gold_block"));
        assert_eq!(at(&w, 5, 63, 4), e.air);
    }

    #[test]
    fn overlay_is_false_when_no_feature_places_and_true_for_an_empty_list_of_successes() {
        let e = env();
        let w = flat(e, "minecraft:stone", 62, "minecraft:plains");
        let ctx = FeatureCtx::new(e, &w, None);
        let f = overlay(
            e,
            vec![placed("minecraft:glass", 0, true), placed("minecraft:glass", 1, true)],
        );
        assert!(!f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 63, 4))
            .unwrap());
        assert!(!overlay(e, vec![])
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 63, 4))
            .unwrap());
    }

    #[test]
    fn overlay_with_an_unimplemented_nested_feature_is_missing() {
        let e = env();
        let nested = map(&[
            ("feature", map(&[("type", s("minecraft:end_spike"))])),
            ("placement", Value::List(vec![])),
        ]);
        let v = map(&[
            ("type", s("minecraft:overlay")),
            ("features", Value::List(vec![nested])),
        ]);
        assert!(compile(e, "overlay", &cfg(&v, "overlay").unwrap()).unwrap().is_err());
    }
}
