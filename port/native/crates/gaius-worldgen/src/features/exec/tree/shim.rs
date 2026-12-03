//! Oracle shim for the selector features that lead to trees (`random_selector`, `simple_random_selector`,
//! `random_boolean_selector`). The selectors are owned by WP6; this module exists only so that the WP5 oracle can run
//! the `trees_*` placed features whose leaves are all WP5 features, in vanilla's own order. It is inert unless the
//! process environment sets `GAIUS_WP5_SELECTOR_SHIM=1` (never set in production), and it compiles a selector only
//! when every reachable leaf feature type is a WP5 type.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.RandomSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SimpleRandomSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.RandomBooleanSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.placement.PlacedFeature

use crate::features::exec::cfg::{cfg, type_name, Cfg};
use crate::features::exec::env::ExecEnv;
use crate::features::exec::feature::{FeatureCtx, FeatureSlot, Implemented};
use crate::features::exec::placement::{compile_placed, PlacedProgram, PlacementContext};
use crate::features::exec::placer::FeaturePlacer;
use crate::features::exec::providers::next_bounded;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::program::ProgramKind;
use crate::features::random::BitRandom;
use crate::features::value::Value;

/// A nested `PlacedFeature`: its placement list and the feature it places.
#[derive(Clone, Debug)]
pub struct Nested {
    program: PlacedProgram,
    feature: Box<Implemented>,
}

#[derive(Clone, Debug)]
pub enum Shim {
    Random {
        entries: Vec<(f32, Nested)>,
        default: Nested,
    },
    Simple(Vec<Nested>),
    Boolean {
        on_true: Nested,
        on_false: Nested,
    },
}

pub fn enabled() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var_os("GAIUS_WP5_SELECTOR_SHIM").is_some_and(|v| v == "1")
    }
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
}

/// The value of a placed feature reference: a registry name or an inline `{feature, placement}`.
fn placed_value<'e>(env: &'e ExecEnv, v: &'e Value) -> Option<&'e Value> {
    match v {
        Value::Str(name) => env
            .ir
            .programs
            .nodes
            .iter()
            .find(|n| n.kind == ProgramKind::Placed && n.name.as_deref() == Some(name.as_str()))
            .map(|n| &n.value),
        m @ Value::Map(_) => Some(m),
        _ => None,
    }
}

/// The configured feature value of a placed value.
fn feature_value<'e>(env: &'e ExecEnv, placed: &'e Value) -> Option<&'e Value> {
    let c = cfg(placed, "placed").ok()?;
    match c.get("feature")? {
        Value::Str(name) => env
            .ir
            .programs
            .nodes
            .iter()
            .find(|n| n.kind == ProgramKind::Configured && n.name.as_deref() == Some(name.as_str()))
            .map(|n| &n.value),
        m @ Value::Map(_) => Some(m),
        _ => None,
    }
}

/// True when the placed feature only reaches WP5 feature types.
fn all_leaves_wp5(env: &ExecEnv, placed: &Value, depth: usize) -> bool {
    if depth > 8 {
        return false;
    }
    let Some(feature) = feature_value(env, placed) else {
        return false;
    };
    let Ok(fc) = cfg(feature, "feature") else { return false };
    let Ok(ty) = type_name(&fc) else { return false };
    match ty {
        "random_selector" | "simple_random_selector" | "random_boolean_selector" => {
            Shim::refs(&fc, ty).is_some_and(|refs| {
                refs.iter()
                    .all(|r| placed_value(env, r).is_some_and(|p| all_leaves_wp5(env, p, depth + 1)))
            })
        }
        other => super::super::trees::WP5_TYPES.contains(&other),
    }
}

fn nested(env: &ExecEnv, reference: &Value) -> Res<Nested> {
    let placed = placed_value(env, reference).ok_or_else(|| ExecError::Registry("placed feature reference".into()))?;
    let program = compile_placed(env, placed)?;
    let feature =
        feature_value(env, placed).ok_or_else(|| ExecError::Registry("configured feature reference".into()))?;
    match FeatureSlot::compile(env, feature) {
        FeatureSlot::Implemented(f) => Ok(Nested {
            program,
            feature: Box::new(f),
        }),
        FeatureSlot::NotImplemented(t) => Err(ExecError::Unsupported(format!("nested feature {t}"))),
        FeatureSlot::Broken(e) => Err(e),
    }
}

impl Shim {
    /// The placed-feature references of a selector, `default` / `feature_false` last.
    fn refs<'a>(c: &Cfg<'a>, ty: &str) -> Option<Vec<&'a Value>> {
        let mut out = Vec::new();
        match ty {
            "random_selector" => {
                let Value::List(items) = c.get("features")? else {
                    return None;
                };
                for item in items {
                    out.push(cfg(item, "entry").ok()?.get("feature")?);
                }
                out.push(c.get("default")?);
            }
            "simple_random_selector" => {
                let Value::List(items) = c.get("features")? else {
                    return None;
                };
                out.extend(items.iter());
            }
            _ => {
                out.push(c.get("feature_true")?);
                out.push(c.get("feature_false")?);
            }
        }
        Some(out)
    }

    /// `None` when the selector does not qualify for the shim.
    pub fn compile(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Option<Res<Self>> {
        let refs = Self::refs(c, ty)?;
        if !refs
            .iter()
            .all(|r| placed_value(env, r).is_some_and(|p| all_leaves_wp5(env, p, 0)))
        {
            return None;
        }
        Some((|| -> Res<Self> {
            let mut nest = Vec::with_capacity(refs.len());
            for r in &refs {
                nest.push(nested(env, r)?);
            }
            Ok(match ty {
                "random_selector" => {
                    let Value::List(items) = c.req("features")? else {
                        return Err(ExecError::Config("features".into()));
                    };
                    let default = nest.pop().ok_or_else(|| ExecError::Config("default".into()))?;
                    let mut entries = Vec::new();
                    for (item, n) in items.iter().zip(nest) {
                        entries.push((cfg(item, "entry")?.f32("chance")?, n));
                    }
                    Self::Random { entries, default }
                }
                "simple_random_selector" => Self::Simple(nest),
                _ => {
                    let on_false = nest.pop().ok_or_else(|| ExecError::Config("feature_false".into()))?;
                    let on_true = nest.pop().ok_or_else(|| ExecError::Config("feature_true".into()))?;
                    Self::Boolean { on_true, on_false }
                }
            })
        })())
    }

    pub fn place<R: BitRandom>(&self, ctx: &FeatureCtx<'_>, rng: &mut R, pos: BlockPos) -> Res<bool> {
        match self {
            Self::Random { entries, default } => {
                for (chance, n) in entries {
                    if rng.next_float() < *chance {
                        return place_nested(ctx, rng, n, pos);
                    }
                }
                place_nested(ctx, rng, default, pos)
            }
            Self::Simple(list) => {
                let i = next_bounded(rng, list.len() as i32)?;
                place_nested(ctx, rng, &list[i as usize], pos)
            }
            Self::Boolean { on_true, on_false } => {
                let b = rng.next_boolean();
                place_nested(ctx, rng, if b { on_true } else { on_false }, pos)
            }
        }
    }
}

/// `PlacedFeature.place(level, generator, random, pos)`: the placement list, then the feature at every output.
fn place_nested<R: BitRandom>(ctx: &FeatureCtx<'_>, rng: &mut R, n: &Nested, pos: BlockPos) -> Res<bool> {
    let pctx = PlacementContext::new(ctx.env, ctx.world, None);
    FeaturePlacer::place(&pctx, rng, &n.program, pos, &mut |r, p| n.feature.place(ctx, r, p))
}
