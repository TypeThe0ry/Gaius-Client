//! The feature selectors: `random_selector`, `weighted_random_selector`, `simple_random_selector`,
//! `random_boolean_selector` and `sequence`. Each draws from the one shared random source and then runs a nested
//! placed feature through the placer (`PlacedFeature.place`).
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.RandomSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.WeightedRandomSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SimpleRandomSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.RandomBooleanSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SequenceFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.WeightedPlacedFeature
// mirror-of: net.minecraft.util.random.WeightedList

use super::nested::{compile_placed_ref, PlacedRef};
use super::Compiled;
use crate::features::exec::cfg::{cfg, Cfg};
use crate::features::exec::env::ExecEnv;
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::providers::next_bounded;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

#[derive(Clone, Debug)]
pub enum Selector {
    /// `features`: `(chance, placed)` tried in order, `default` last.
    Random {
        features: Vec<(f32, PlacedRef)>,
        default: PlacedRef,
    },
    /// `WeightedList<PlacedFeature>`: one `nextInt(total)` draw, then the entry (an empty list draws nothing).
    Weighted { entries: Vec<(PlacedRef, i32)>, total: i32 },
    /// `HolderSet<PlacedFeature>`: `nextInt(size)`.
    Simple { features: Vec<PlacedRef> },
    /// `nextBoolean()`: `feature_true` or `feature_false`.
    Boolean {
        on_true: Box<PlacedRef>,
        on_false: Box<PlacedRef>,
    },
    /// Every feature in order; the first that fails ends the sequence.
    Sequence { features: Vec<PlacedRef> },
}

fn list<'a>(c: &Cfg<'a>, key: &str) -> Res<&'a [Value]> {
    match c.req(key)? {
        Value::List(items) => Ok(items),
        _ => Err(ExecError::Config(format!("{}.{key}: expected a list", c.what()))),
    }
}

/// Compiles the selector of type `ty`; a nested feature without a Rust body makes the selector missing too.
pub fn compile(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Res<Compiled<Selector>> {
    macro_rules! nested {
        ($v:expr) => {
            match compile_placed_ref(env, $v)? {
                Ok(p) => p,
                Err(missing) => return Ok(Err(missing)),
            }
        };
    }
    Ok(Ok(match ty {
        "random_selector" => {
            let mut features = Vec::new();
            for item in list(c, "features")? {
                let e = cfg(item, "random selector entry")?;
                let chance = e.f32("chance")?;
                if !(0.0..=1.0).contains(&chance) {
                    return Err(ExecError::Config("chance must be in 0..=1".into()));
                }
                features.push((chance, nested!(e.req("feature")?)));
            }
            Selector::Random {
                features,
                default: nested!(c.req("default")?),
            }
        }
        "weighted_random_selector" => {
            let mut entries = Vec::new();
            let mut total = 0i32;
            for item in list(c, "features")? {
                let e = cfg(item, "weighted entry")?;
                let weight = e.i32("weight")?;
                if weight < 0 {
                    return Err(ExecError::Config("weight should be >= 0".into()));
                }
                total = total
                    .checked_add(weight)
                    .ok_or_else(|| ExecError::Bound("weighted list total weight overflows".into()))?;
                entries.push((nested!(e.req("data")?), weight));
            }
            Selector::Weighted { entries, total }
        }
        "simple_random_selector" => {
            let mut features = Vec::new();
            for item in list(c, "features")? {
                features.push(nested!(item));
            }
            Selector::Simple { features }
        }
        "random_boolean_selector" => Selector::Boolean {
            on_true: Box::new(nested!(c.req("feature_true")?)),
            on_false: Box::new(nested!(c.req("feature_false")?)),
        },
        "sequence" => {
            let mut features = Vec::new();
            for item in list(c, "features")? {
                features.push(nested!(item));
            }
            Selector::Sequence { features }
        }
        other => return Err(ExecError::Unsupported(format!("selector {other}"))),
    }))
}

impl Selector {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Random { .. } => "random_selector",
            Self::Weighted { .. } => "weighted_random_selector",
            Self::Simple { .. } => "simple_random_selector",
            Self::Boolean { .. } => "random_boolean_selector",
            Self::Sequence { .. } => "sequence",
        }
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        match self {
            Self::Random { features, default } => {
                for (chance, feature) in features {
                    // `random.nextFloat() < chance`
                    let draw = rng.next_float();
                    if draw < *chance || (mutant("selector-chance-le") && draw <= *chance) {
                        if mutant("selector-random-draws-all-chances") {
                            for _ in 0..features.len() {
                                let _ = rng.next_float();
                            }
                        }
                        return feature.place(ctx, rng, pos);
                    }
                }
                default.place(ctx, rng, pos)
            }
            Self::Weighted { entries, total } => {
                if *total == 0 {
                    return Ok(false);
                }
                let mut index = next_bounded(rng, *total)?;
                for (feature, weight) in entries {
                    index -= *weight;
                    if index < 0 || (mutant("selector-weighted-index-le") && index == 0) {
                        return feature.place(ctx, rng, pos);
                    }
                }
                Err(ExecError::Bound("weighted list index beyond total".into()))
            }
            Self::Simple { features } => {
                let mut bound = i32::try_from(features.len()).unwrap_or(i32::MAX);
                if mutant("selector-simple-size-minus-one") && bound > 1 {
                    bound -= 1;
                }
                let index = next_bounded(rng, bound)?;
                match features.get(index as usize) {
                    Some(f) => f.place(ctx, rng, pos),
                    None => Err(ExecError::Bound("selector index".into())),
                }
            }
            Self::Boolean { on_true, on_false } => {
                if rng.next_boolean() != mutant("selector-boolean-inverted") {
                    on_true.place(ctx, rng, pos)
                } else {
                    on_false.place(ctx, rng, pos)
                }
            }
            Self::Sequence { features } => {
                if mutant("selector-sequence-no-short-circuit") {
                    let mut all = true;
                    for f in features {
                        all &= f.place(ctx, rng, pos)?;
                    }
                    return Ok(all);
                }
                for f in features {
                    if !f.place(ctx, rng, pos)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        }
    }
}
