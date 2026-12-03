//! WP6S: `SculkPatchFeature` and the registration of the sculk features with the write-stage kernel.
//!
//! `register_wp6s` is the single entry the feature compiler calls (`feature.rs`): it recognises `sculk_patch` and the
//! `sequence`/`overlay` features that contain one (the `sculk_patch_deep_dark` and `sculk_patch_ancient_city` data are such
//! sequences), together with the `simple_block` of a sculk block that those sequences place. Everything else is left to
//! the other work packages (`None`). The local `sequence`, `overlay` and `simple_block` are deliberately narrow: once the
//! general versions exist, the integrator keeps this registration only for `sculk_patch` and drops the local composition.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.SculkPatchFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SequenceFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.OverlayFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SimpleBlockFeature
// mirror-of: net.minecraft.world.level.levelgen.placement.FeaturePlacer

use std::sync::Arc;

use super::cfg::Cfg;
use super::env::{ExecEnv, StateId};
use super::feature::FeatureCtx;
use super::placement::{compile_placed, PlacedProgram};
use super::placer::FeaturePlacer;
use super::sculk_ids::SculkIds;
use super::sculk_multiface::Lvl;
use super::sculk_spread::SculkSpreader;
use super::{budget, ExecError, Res};
use crate::features::dir::Direction;
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// `SculkPatchFeature` configuration (`charge_count` 1..=32, `amount_per_charge` 1..=500, `spread_attempts` 1..=64,
/// `growth_rounds` 0..=8, `spread_rounds` 0..=8).
#[derive(Clone, Debug)]
pub struct SculkPatchCfg {
    pub charge_count: i32,
    pub amount_per_charge: i32,
    pub spread_attempts: i32,
    pub growth_rounds: i32,
    pub spread_rounds: i32,
    ids: Arc<SculkIds>,
}

fn ranged(c: &Cfg<'_>, key: &str, lo: i32, hi: i32) -> Res<i32> {
    let v = c.i32(key)?;
    if (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        Err(ExecError::Config(format!(
            "{}.{key}: {v} outside {lo}..={hi}",
            c.what()
        )))
    }
}

impl SculkPatchCfg {
    pub fn compile(c: &Cfg<'_>, ids: Arc<SculkIds>) -> Res<Self> {
        Ok(Self {
            charge_count: ranged(c, "charge_count", 1, 32)?,
            amount_per_charge: ranged(c, "amount_per_charge", 1, 500)?,
            spread_attempts: ranged(c, "spread_attempts", 1, 64)?,
            growth_rounds: ranged(c, "growth_rounds", 0, 8)?,
            spread_rounds: ranged(c, "spread_rounds", 0, 8)?,
            ids,
        })
    }

    /// A configuration for tests and tools, with the same range checks as the codec.
    pub fn new(
        env: &ExecEnv,
        charge_count: i32,
        amount_per_charge: i32,
        spread_attempts: i32,
        growth_rounds: i32,
        spread_rounds: i32,
    ) -> Res<Self> {
        let check = |name: &str, v: i32, lo: i32, hi: i32| -> Res<i32> {
            if (lo..=hi).contains(&v) {
                Ok(v)
            } else {
                Err(ExecError::Config(format!("{name}: {v} outside {lo}..={hi}")))
            }
        };
        Ok(Self {
            charge_count: check("charge_count", charge_count, 1, 32)?,
            amount_per_charge: check("amount_per_charge", amount_per_charge, 1, 500)?,
            spread_attempts: check("spread_attempts", spread_attempts, 1, 64)?,
            growth_rounds: check("growth_rounds", growth_rounds, 0, 8)?,
            spread_rounds: check("spread_rounds", spread_rounds, 0, 8)?,
            ids: Arc::new(SculkIds::resolve(env)?),
        })
    }

    /// `SculkPatchFeature.canSpreadFrom(level, pos)`: a sculk block, or air or still water next to a block with a full
    /// collision shape (the neighbours are read in `Direction.stream()` order until one matches).
    fn can_spread_from(&self, lv: &Lvl<'_, '_>, pos: BlockPos) -> Res<bool> {
        let (_, state) = lv.state(pos)?;
        if state.block == self.ids.sculk || state.block == self.ids.vein {
            return Ok(true);
        }
        let water =
            state.block == self.ids.water && (self.ids.is_water_type(state) || mutant("sculk-origin-flowing-water"));
        if state.is_air() || water {
            if mutant("sculk-origin-ignores-neighbours") {
                return Ok(true);
            }
            for &d in Direction::values() {
                let (_, neighbour) = lv.state(pos.relative(d))?;
                if super::sculk_ids::full_collision_block(neighbour) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// `SculkPatchFeature.place`.
    pub fn place<R: BitRandom>(&self, ctx: &FeatureCtx<'_>, rng: &mut R, origin: BlockPos) -> Res<bool> {
        let lv = Lvl { ctx, ids: &self.ids };
        if !self.can_spread_from(&lv, origin)? {
            return Ok(false);
        }
        let mut spreader = SculkSpreader::new(&lv);
        let rounds = self.spread_rounds.wrapping_add(self.growth_rounds);
        for i in 0..rounds {
            for _ in 0..self.charge_count {
                spreader.add_cursors(origin, self.amount_per_charge);
            }
            let spread_veins = if mutant("sculk-spread-flag-inverted") {
                i >= self.spread_rounds
            } else {
                i < self.spread_rounds
            };
            for _ in 0..self.spread_attempts {
                spreader.update_cursors(rng, origin, spread_veins)?;
            }
            spreader.clear();
        }
        Ok(true)
    }
}

/// The part of a local composition: a sculk patch, a sculk block placed by `simple_block`, or a list of placed
/// features applied by `sequence` (stop at the first failure) or `overlay` (apply all, any success counts).
#[derive(Clone, Debug)]
pub enum Part {
    Patch(SculkPatchCfg),
    SimpleBlock(StateId),
    Sequence(Vec<Sub>),
    Overlay(Vec<Sub>),
}

/// One entry of a `sequence`/`overlay`: an inline placed feature.
#[derive(Clone, Debug)]
pub struct Sub {
    program: PlacedProgram,
    feature: Part,
}

impl Part {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Patch(_) => "sculk_patch",
            Self::SimpleBlock(_) => "simple_block",
            Self::Sequence(_) => "sequence",
            Self::Overlay(_) => "overlay",
        }
    }

    /// `Feature.place(level, generator, random, pos)`.
    pub fn place<R: BitRandom>(&self, ctx: &FeatureCtx<'_>, rng: &mut R, pos: BlockPos) -> Res<bool> {
        match self {
            Self::Patch(cfg) => cfg.place(ctx, rng, pos),
            Self::SimpleBlock(state) => {
                // SimpleBlockFeature: the sculk blocks always survive; the block is set with flags 2
                ctx.set_block(
                    &*rng,
                    pos,
                    *state,
                    if mutant("sculk-simple-block-flags-16") { 18 } else { 2 },
                )?;
                Ok(true)
            }
            Self::Sequence(subs) => {
                for sub in subs {
                    let placed = FeaturePlacer::place(&ctx.pctx, rng, &sub.program, pos, &mut |r, p| {
                        sub.feature.place(ctx, r, p)
                    })?;
                    if !placed && !mutant("sculk-sequence-no-short-circuit") {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Self::Overlay(subs) => {
                let mut any = false;
                for sub in subs {
                    any |= FeaturePlacer::place(&ctx.pctx, rng, &sub.program, pos, &mut |r, p| {
                        sub.feature.place(ctx, r, p)
                    })?;
                }
                Ok(any)
            }
        }
    }
}

/// The feature a placed program of the sculk work package places.
#[derive(Clone, Debug)]
pub struct Wp6sFeature {
    part: Part,
}

impl Wp6sFeature {
    pub fn type_name(&self) -> &'static str {
        self.part.type_name()
    }

    pub fn place<R: BitRandom>(&self, ctx: &FeatureCtx<'_>, rng: &mut R, pos: BlockPos) -> Res<bool> {
        self.part.place(ctx, rng, pos)
    }

    /// The patch configuration of a plain `sculk_patch` (tests and tools).
    pub fn patch(&self) -> Option<&SculkPatchCfg> {
        match &self.part {
            Part::Patch(c) => Some(c),
            _ => None,
        }
    }

    pub fn from_patch(cfg: SculkPatchCfg) -> Self {
        Self { part: Part::Patch(cfg) }
    }
}

/// The single hook of the feature compiler: `Ok(Some(..))` when `ty` is a feature of the sculk package, `Ok(None)` when it
/// is not (another package or no body), `Err` when it is but its configuration is invalid.
pub fn register_wp6s(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Res<Option<Wp6sFeature>> {
    match ty {
        "sculk_patch" => {
            let ids = Arc::new(SculkIds::resolve(env)?);
            Ok(Some(Wp6sFeature {
                part: Part::Patch(SculkPatchCfg::compile(c, ids)?),
            }))
        }
        "sequence" | "overlay" => {
            if !mentions_sculk_patch(c, 0) {
                return Ok(None);
            }
            let ids = Arc::new(SculkIds::resolve(env)?);
            Ok(compile_composite(env, ty, c, &ids, 0)?.map(|part| Wp6sFeature { part }))
        }
        _ => Ok(None),
    }
}

/// The inline `feature` value of one entry of a `sequence`/`overlay` (`None` for a registry reference).
fn inline_feature(item: &Value) -> Option<&Value> {
    let Value::Map(fields) = item else { return None };
    match fields.iter().find(|(k, _)| k == "feature") {
        Some((_, v @ Value::Map(_))) => Some(v),
        _ => None,
    }
}

/// Whether a `sequence`/`overlay` contains a `sculk_patch` (at any depth of inline features).
fn mentions_sculk_patch(c: &Cfg<'_>, depth: usize) -> bool {
    if depth > budget::NESTING {
        return false;
    }
    let Some(Value::List(items)) = c.get("features") else {
        return false;
    };
    items.iter().filter_map(inline_feature).any(|feature| {
        let Ok(fc) = super::cfg::cfg(feature, "sub-feature") else {
            return false;
        };
        match super::cfg::type_name(&fc) {
            Ok("sculk_patch") => true,
            Ok("sequence" | "overlay") => mentions_sculk_patch(&fc, depth + 1),
            _ => false,
        }
    })
}

fn compile_composite(env: &ExecEnv, ty: &str, c: &Cfg<'_>, ids: &Arc<SculkIds>, depth: usize) -> Res<Option<Part>> {
    if depth > budget::NESTING {
        return Err(ExecError::Budget("sculk composite nesting"));
    }
    let Some(Value::List(items)) = c.get("features") else {
        return Err(ExecError::Config("sequence features must be a list".into()));
    };
    let mut subs = Vec::with_capacity(items.len());
    for item in items {
        // a registry reference to a placed feature is not resolvable here
        let Some(feature_value) = inline_feature(item) else {
            return Ok(None);
        };
        let fc = super::cfg::cfg(feature_value, "placed sub-feature")?;
        let sub_ty = super::cfg::type_name(&fc)?;
        let part = match sub_ty {
            "sculk_patch" => Part::Patch(SculkPatchCfg::compile(&fc, Arc::clone(ids))?),
            "sequence" | "overlay" => match compile_composite(env, sub_ty, &fc, ids, depth + 1)? {
                Some(p) => p,
                None => return Ok(None),
            },
            "simple_block" => match compile_simple_block(env, &fc, ids)? {
                Some(p) => p,
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        subs.push(Sub {
            program: compile_placed(env, item)?,
            feature: part,
        });
    }
    Ok(Some(if ty == "sequence" {
        Part::Sequence(subs)
    } else {
        Part::Overlay(subs)
    }))
}

/// `simple_block` restricted to a plain state of a sculk catalyst, shrieker or sensor (no `canSurvive`, no tick). The
/// state is `{id, properties}` or a typed `simple_state_provider`; properties not listed keep their default.
fn compile_simple_block(env: &ExecEnv, c: &Cfg<'_>, ids: &SculkIds) -> Res<Option<Part>> {
    if c.bool_or("schedule_tick", false)? {
        return Ok(None);
    }
    let mut state_value = c.req("to_place")?;
    if let Value::Map(fields) = state_value {
        if fields.iter().any(|(k, _)| k == "type") {
            let pc = super::cfg::cfg(state_value, "block state provider")?;
            if super::cfg::type_name(&pc)? != "simple_state_provider" {
                return Ok(None);
            }
            state_value = pc.req("state")?;
        }
    }
    let Value::Map(fields) = state_value else {
        return Ok(None);
    };
    let name = fields
        .iter()
        .find_map(|(k, v)| match (k.as_str(), v) {
            ("id", Value::Str(name)) => Some(name.as_str()),
            _ => None,
        })
        .ok_or_else(|| ExecError::Config("block state without id".into()))?;
    let block = env.block_index(name)?;
    if block != ids.catalyst && block != ids.shrieker && block != ids.sensor {
        return Ok(None);
    }
    // Use the same lenient BlockState.CODEC rules as other state providers.
    let state = env.state_from_value(state_value)?;
    Ok(Some(Part::SimpleBlock(state)))
}

/// The state a `simple_block` configuration of the sculk package places (tests).
#[cfg(test)]
pub(crate) fn simple_block_state_for_tests(env: &ExecEnv, value: &Value) -> Res<StateId> {
    let c = super::cfg::cfg(value, "simple_block")?;
    let ids = SculkIds::resolve(env)?;
    match compile_simple_block(env, &c, &ids)? {
        Some(Part::SimpleBlock(s)) => Ok(s),
        _ => Err(ExecError::Unsupported("not a sculk simple block".into())),
    }
}
