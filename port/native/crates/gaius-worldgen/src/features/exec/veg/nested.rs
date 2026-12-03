//! A placed feature nested inside a feature configuration (`random_selector`, `sequence`, the weighted selector, ...):
//! `PlacedFeature.place(level, generator, random, pos)`. Vanilla builds a fresh `FeaturePlacer` and a
//! `PlacementContext` without a top feature for it, runs the modifier list on the SAME random source, then applies the
//! feature to every resulting position (OR-ing the results). The kernel reuses `FeaturePlacer::place_modifiers`.
//!
// mirror-of: net.minecraft.world.level.levelgen.placement.PlacedFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.WeightedPlacedFeature

use super::Compiled;
use crate::features::exec::cfg::cfg;
use crate::features::exec::env::ExecEnv;
use crate::features::exec::feature::{FeatureCtx, FeatureSlot, Implemented};
use crate::features::exec::placement::{compile_placed, Modifier};
use crate::features::exec::placer::FeaturePlacer;
use crate::features::exec::{budget, ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::program::ProgramKind;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// A compiled nested placed feature.
#[derive(Clone, Debug)]
pub struct PlacedRef {
    mods: Vec<Modifier>,
    feature: Box<Implemented>,
}

impl PlacedRef {
    /// `PlacedFeature.place(level, generator, random, pos)`.
    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        let mods: &[Modifier] = if mutant("nested-modifiers-ignored") {
            &[]
        } else {
            &self.mods
        };
        FeaturePlacer::place_modifiers(&ctx.pctx, rng, mods, pos, &mut |r, p| self.feature.place(ctx, r, p))
    }

    /// The `Feature` types the nested feature consists of (for diagnostics).
    pub fn type_name(&self) -> &'static str {
        self.feature.type_name()
    }
}

/// Resolves and compiles a placed-feature holder value: a registry name of a placed feature (a named placed program
/// of the image) or an inline `{feature, placement}` map whose feature is a configured feature name or an inline tree.
/// `Ok(Err(name))` names the first nested feature type without a Rust body.
pub fn compile_placed_ref(env: &ExecEnv, value: &Value) -> Res<Compiled<PlacedRef>> {
    let _guard = DepthGuard::enter()?;
    match value {
        Value::Str(name) => {
            if name.starts_with('#') {
                return Ok(Err(format!("placed feature tag {name}")));
            }
            let node = env
                .ir
                .programs
                .nodes
                .iter()
                .find(|n| n.kind == ProgramKind::Placed && n.name.as_deref() == Some(name.as_str()))
                .ok_or_else(|| ExecError::Registry(format!("placed feature {name} is not in the image")))?;
            compile_placed_ref(env, &node.value)
        }
        Value::Map(_) => {
            let c = cfg(value, "nested placed feature")?;
            let mods = compile_placed(env, value)?.modifiers;
            let feature = match c.req("feature")? {
                Value::Str(name) => {
                    let node = env
                        .ir
                        .programs
                        .nodes
                        .iter()
                        .find(|n| n.kind == ProgramKind::Configured && n.name.as_deref() == Some(name.as_str()))
                        .ok_or_else(|| ExecError::Registry(format!("configured feature {name} is not in the image")))?;
                    compile_feature(env, &node.value)?
                }
                inline @ Value::Map(_) => compile_feature(env, inline)?,
                _ => return Err(ExecError::Config("nested placed feature without a feature".into())),
            };
            Ok(feature.map(|f| PlacedRef {
                mods,
                feature: Box::new(f),
            }))
        }
        _ => Err(ExecError::Config("expected a placed feature".into())),
    }
}

/// Compiles a configured feature value through the registry of the kernel (any type).
fn compile_feature(env: &ExecEnv, value: &Value) -> Res<Compiled<Implemented>> {
    Ok(match FeatureSlot::compile(env, value) {
        FeatureSlot::Implemented(f) => Ok(f),
        FeatureSlot::NotImplemented(ty) => {
            // Coverage simulation is compiled only for the explicitly opted-in example feature.
            #[cfg(feature = "coverage-sim")]
            if ASSUMED.with(|a| a.borrow().contains(&ty)) {
                return Ok(Ok(Implemented::Veg(super::VegFeature::NoOp)));
            }
            Err(ty)
        }
        FeatureSlot::Broken(e) => return Err(e),
    })
}

thread_local! {
    #[cfg(feature = "coverage-sim")]
    /// Feature types a coverage simulation (`--supported`) treats as implemented inside nested features.
    static ASSUMED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Guards the recursion `FeatureSlot::compile -> selector -> nested placed feature -> FeatureSlot::compile`, which
/// a cyclic or absurdly deep image would otherwise turn into a stack overflow.
pub struct DepthGuard;

impl DepthGuard {
    pub fn enter() -> Res<Self> {
        DEPTH.with(|d| {
            if d.get() >= budget::NESTING {
                Err(ExecError::Budget("nested feature depth"))
            } else {
                d.set(d.get() + 1);
                Ok(Self)
            }
        })
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// Declares feature types as implemented for nested features of this thread (coverage simulation only: the nested
/// feature then compiles to a no-op, which is never executed by a real job). Pass an empty list to reset.
#[cfg(feature = "coverage-sim")]
pub fn simulate_supported(types: &[&str]) {
    ASSUMED.with(|a| *a.borrow_mut() = types.iter().map(|t| (*t).to_owned()).collect());
}
