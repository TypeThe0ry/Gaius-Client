//! `DiskFeature`: a flat disk of radius `radius` around the origin; each column of `2 * half_height` blocks is replaced
//! wherever the target predicate holds and the state provider yields a state.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.DiskFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.SimpleStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RuleBasedStateProvider
// mirror-of: net.minecraft.core.BlockPos

use super::cfg::{cfg, type_name, Cfg};
use super::env::{ExecEnv, StateId};
use super::feature::FeatureCtx;
use super::ore::coordinate_overflow;
use super::predicate::Pred;
use super::providers::IntProv;
use super::{budget, ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// The block state providers a disk can name: a plain state, or the rule-based chooser.
#[derive(Clone, Debug)]
pub enum StateProvider {
    Simple(StateId),
    RuleBased {
        fallback: Option<Box<StateProvider>>,
        rules: Vec<(Pred, StateProvider)>,
    },
}

impl StateProvider {
    /// `BlockStateProvider.CODEC` as the GFIR carries it: a block state (`"name"` or `{id, properties}`) is the simple
    /// provider; a map with `type` is a typed provider.
    pub fn compile(env: &ExecEnv, value: &Value, depth: usize) -> Res<Self> {
        if depth > budget::NESTING {
            return Err(ExecError::Budget("state provider nesting"));
        }
        match value {
            Value::Map(fields) if fields.iter().any(|(k, _)| k == "type") => {
                let c = cfg(value, "block state provider")?;
                match type_name(&c)? {
                    "simple_state_provider" => Ok(Self::Simple(env.state_from_value(c.req("state")?)?)),
                    "rule_based" => Self::compile_rules(env, &c, depth),
                    other => Err(ExecError::Unsupported(format!("block state provider {other}"))),
                }
            }
            other => Ok(Self::Simple(env.state_from_value(other)?)),
        }
    }

    fn compile_rules(env: &ExecEnv, c: &Cfg<'_>, depth: usize) -> Res<Self> {
        let fallback = match c.get("fallback") {
            Some(v) => Some(Box::new(Self::compile(env, v, depth + 1)?)),
            None => None,
        };
        let Value::List(items) = c.req("rules")? else {
            return Err(ExecError::Config("rule based provider rules must be a list".into()));
        };
        let mut rules = Vec::with_capacity(items.len());
        for item in items {
            let r = cfg(item, "state provider rule")?;
            rules.push((
                Pred::compile(env, r.req("if_true")?)?,
                Self::compile(env, r.req("then")?, depth + 1)?,
            ));
        }
        Ok(Self::RuleBased { fallback, rules })
    }

    /// `BlockStateProvider.getOptionalState(level, random, pos)`; `None` is vanilla's `null`.
    pub fn optional_state(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<Option<StateId>> {
        match self {
            Self::Simple(s) => Ok(Some(*s)),
            Self::RuleBased { fallback, rules } => {
                for (cond, then) in rules {
                    if cond.test(&ctx.pctx, pos)? {
                        if let Some(s) = then.optional_state(ctx, pos)? {
                            return Ok(Some(s));
                        }
                    }
                }
                match fallback {
                    Some(f) => f.optional_state(ctx, pos),
                    None => Ok(None),
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiskCfg {
    pub provider: StateProvider,
    pub target: Pred,
    pub radius: IntProv,
    pub half_height: i32,
}

impl DiskCfg {
    /// `DiskFeature.CODEC`: `state_provider`, `target`, `radius` (int provider within 0..=8) and `half_height` (0..=4).
    pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        let half_height = c.i32("half_height")?;
        if !(0..=4).contains(&half_height) {
            return Err(ExecError::Config("half_height must be in 0..=4".into()));
        }
        Ok(Self {
            provider: StateProvider::compile(env, c.req("state_provider")?, 0)?,
            target: Pred::compile(env, c.req("target")?)?,
            radius: IntProv::compile_in_range(c.req("radius")?, 0, 8)?,
            half_height,
        })
    }
}

/// `DiskFeature.place`: the columns of the square `[-r, r]^2` in `BlockPos.betweenClosed` order (x fastest, then z) that
/// lie within the circle `dx² + dz² <= r²`.
pub fn place_disk(cfg: &DiskCfg, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
    let mut placed = false;
    let top = origin.y.wrapping_add(cfg.half_height);
    let bottom = origin.y.wrapping_sub(cfg.half_height).wrapping_sub(1);
    let radius = cfg.radius.sample(rng)?;
    let mut z = origin.z.wrapping_sub(radius);
    while i64::from(z) <= i64::from(origin.z) + i64::from(radius) {
        let mut x = origin.x.wrapping_sub(radius);
        while i64::from(x) <= i64::from(origin.x) + i64::from(radius) {
            let dx = x.wrapping_sub(origin.x);
            let dz = z.wrapping_sub(origin.z);
            let outside = dx.wrapping_mul(dx).wrapping_add(dz.wrapping_mul(dz)) > radius.wrapping_mul(radius);
            if mutant("disk-radius-exclusive")
                && dx.wrapping_mul(dx).wrapping_add(dz.wrapping_mul(dz)) >= radius.wrapping_mul(radius)
            {
                x = x.checked_add(1).ok_or_else(coordinate_overflow)?;
                continue;
            }
            if !outside {
                placed |= place_column(cfg, ctx, rng, top, bottom, BlockPos::new(x, origin.y, z))?;
            }
            x = x.checked_add(1).ok_or_else(coordinate_overflow)?;
        }
        z = z.checked_add(1).ok_or_else(coordinate_overflow)?;
    }
    Ok(placed)
}

/// `DiskFeature.placeColumn`: from `top` down to `bottom + 1`; a failing target resets the "previous was placed" flag,
/// a provider that yields nothing leaves it unchanged; the first placed block of a run marks the blocks above for
/// post-processing.
fn place_column(
    cfg: &DiskCfg,
    ctx: &FeatureCtx<'_>,
    rng: &mut impl BitRandom,
    top: i32,
    bottom: i32,
    column: BlockPos,
) -> Res<bool> {
    let mut placed = false;
    let mut previous = false;
    let mut y = top;
    while y > bottom || (mutant("disk-bottom-inclusive") && y >= bottom) {
        let pos = BlockPos::new(column.x, y, column.z);
        if cfg.target.test(&ctx.pctx, pos)? {
            if let Some(state) = cfg.provider.optional_state(ctx, pos)? {
                ctx.set_block(&*rng, pos, state, 2)?;
                if !previous || mutant("disk-mark-every-block") {
                    mark_above_for_post_processing(ctx, pos)?;
                }
                placed = true;
                previous = true;
            }
        } else {
            previous = false;
        }
        y = y.checked_sub(1).ok_or_else(coordinate_overflow)?;
    }
    Ok(placed)
}

/// `Feature.markAboveForPostProcessing`: up to two blocks above, stopping at the first air.
pub fn mark_above_for_post_processing(ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<()> {
    let mut p = pos;
    for _ in 0..2 {
        p = p.above();
        if ctx
            .env
            .state(super::world::WorldView::state_id(ctx.world, p)?)?
            .is_air()
        {
            return Ok(());
        }
        ctx.world.mark_post_process(p)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::feature::{FeatureSlot, Implemented};
    use crate::features::exec::testing::{env, flat_world, state_of};
    use crate::features::exec::testing_wp4::{parse_diff, ScriptedRandom};
    use crate::features::exec::world::{SnapshotWorld, WorldView};

    fn map(fields: &[(&str, Value)]) -> Value {
        let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        f.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Map(f)
    }

    fn s(v: &str) -> Value {
        Value::Str(v.to_owned())
    }

    fn blocks(names: &[&str]) -> Value {
        map(&[
            ("type", s("minecraft:matching_blocks")),
            ("blocks", Value::List(names.iter().map(|n| s(n)).collect())),
        ])
    }

    fn disk(radius: Value, half_height: i32, target: Value, provider: Value) -> Implemented {
        let v = map(&[
            ("type", s("minecraft:disk")),
            ("radius", radius),
            ("half_height", Value::I32(half_height)),
            ("target", target),
            ("state_provider", provider),
        ]);
        match FeatureSlot::compile(env(), &v) {
            FeatureSlot::Implemented(f) => f,
            other => panic!("{other:?}"),
        }
    }

    fn write_positions(w: &SnapshotWorld) -> Vec<BlockPos> {
        w.take_write_trace()
            .unwrap()
            .events
            .unwrap()
            .iter()
            .filter(|e| e.flags & 0x1000 != 0)
            .map(|e| e.pos)
            .collect()
    }

    #[test]
    fn disk_covers_the_inclusive_circle_in_between_closed_order() {
        let e = env();
        let w = flat_world(e, "minecraft:stone", 63);
        let d = disk(Value::I32(3), 0, blocks(&["minecraft:stone"]), s("minecraft:clay"));
        let mut rng = ScriptedRandom::new(&[]);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(d.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap());
        let mut want = Vec::new();
        for dz in -3i32..=3 {
            for dx in -3i32..=3 {
                if dx * dx + dz * dz <= 9 {
                    want.push(BlockPos::new(4 + dx, 63, 4 + dz));
                }
            }
        }
        assert_eq!(want.len(), 29);
        assert_eq!(
            write_positions(&w),
            want,
            "x runs fastest, z is the outer loop, the radius is inclusive"
        );
        let clay = state_of(e, "minecraft:clay");
        assert!(want.iter().all(|p| w.state_id(*p).unwrap() == clay));
        assert_eq!(
            w.state_id(BlockPos::new(4, 62, 4)).unwrap(),
            state_of(e, "minecraft:stone")
        );
    }

    #[test]
    fn disk_column_resets_on_a_failed_target_and_marks_above_once_per_run() {
        let e = env();
        let mut w = flat_world(e, "minecraft:stone", 63);
        let dirt = state_of(e, "minecraft:dirt");
        for y in [65, 64, 62, 61, 59] {
            w.set_state(BlockPos::new(4, y, 4), dirt).unwrap();
        }
        let d = disk(Value::I32(0), 3, blocks(&["minecraft:dirt"]), s("minecraft:clay"));
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(d
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 63, 4))
            .unwrap());
        // top = 63 + 3 = 66, bottom = 63 - 3 - 1 = 59 exclusive: 66 (air) .. 60
        let at: Vec<i32> = write_positions(&w).iter().map(|p| p.y).collect();
        assert_eq!(
            at,
            vec![65, 64, 62, 61],
            "the bottom (63 - 3 - 1 = 59) is exclusive: the dirt there stays"
        );
        let (bytes, _) = w.encode_diff(0).unwrap();
        // run 65..64: the block above 65 is air, so nothing is marked; run 62..61 starts after the stone at 63: the two
        // blocks above 62 (stone at 63, clay at 64) are marked, once for the run
        assert_eq!(
            parse_diff(&bytes).chunks[4].post,
            vec![BlockPos::new(4, 63, 4), BlockPos::new(4, 64, 4)]
        );
    }

    #[test]
    fn rule_based_provider_takes_the_first_rule_that_yields_a_state_then_the_fallback_or_nothing() {
        let e = env();
        let below_air = map(&[
            ("type", s("minecraft:matching_blocks")),
            ("blocks", s("minecraft:air")),
            (
                "offset",
                Value::List(vec![Value::I32(0), Value::I32(-1), Value::I32(0)]),
            ),
        ]);
        let rules = |fallback: Option<Value>| {
            let mut f = vec![
                ("type", s("minecraft:rule_based")),
                (
                    "rules",
                    Value::List(vec![map(&[
                        ("if_true", below_air.clone()),
                        ("then", s("minecraft:sandstone")),
                    ])]),
                ),
            ];
            if let Some(fb) = fallback {
                f.push(("fallback", fb));
            }
            map(&f)
        };
        let mut w = flat_world(e, "minecraft:stone", 63);
        w.set_state(BlockPos::new(4, 62, 4), e.air).unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        let sand = state_of(e, "minecraft:sand");
        let d = disk(
            Value::I32(1),
            0,
            blocks(&["minecraft:stone"]),
            rules(Some(s("minecraft:sand"))),
        );
        d.place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 63, 4))
            .unwrap();
        assert_eq!(
            w.state_id(BlockPos::new(4, 63, 4)).unwrap(),
            state_of(e, "minecraft:sandstone"),
            "rule: air below"
        );
        assert_eq!(w.state_id(BlockPos::new(5, 63, 4)).unwrap(), sand, "fallback");
        // no fallback and no matching rule: no state, nothing is written and the disk reports false
        let w2 = flat_world(e, "minecraft:stone", 63);
        let ctx2 = FeatureCtx::new(e, &w2, None);
        let none = disk(Value::I32(1), 0, blocks(&["minecraft:stone"]), rules(None));
        assert!(!none
            .place(&ctx2, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 63, 4))
            .unwrap());
        assert_eq!(
            w2.state_id(BlockPos::new(4, 63, 4)).unwrap(),
            state_of(e, "minecraft:stone")
        );
    }

    #[test]
    fn disk_samples_the_radius_before_anything_else_and_validates_its_config() {
        let e = env();
        let w = flat_world(e, "minecraft:stone", 63);
        let radius = map(&[
            ("type", s("minecraft:uniform")),
            ("min_inclusive", Value::I32(2)),
            ("max_inclusive", Value::I32(4)),
        ]);
        let d = disk(radius, 1, blocks(&["minecraft:stone"]), s("minecraft:clay"));
        let ctx = FeatureCtx::new(e, &w, None);
        let mut rng = ScriptedRandom::new(&[2]); // nextInt(3) = 2 -> radius 4
        d.place(&ctx, &mut rng, BlockPos::new(4, 63, 4)).unwrap();
        assert_eq!(rng.draws, 1);
        assert_eq!(
            w.state_id(BlockPos::new(8, 63, 4)).unwrap(),
            state_of(e, "minecraft:clay"),
            "radius 4 reaches x + 4"
        );
        assert_ne!(
            w.state_id(BlockPos::new(9, 63, 4)).unwrap(),
            state_of(e, "minecraft:clay")
        );
        for (radius, half) in [(Value::I32(9), 1), (Value::I32(-1), 1), (Value::I32(2), 5)] {
            let v = map(&[
                ("type", s("minecraft:disk")),
                ("radius", radius),
                ("half_height", Value::I32(half)),
                ("target", blocks(&["minecraft:stone"])),
                ("state_provider", s("minecraft:clay")),
            ]);
            assert!(matches!(FeatureSlot::compile(e, &v), FeatureSlot::Broken(_)));
        }
    }
}
