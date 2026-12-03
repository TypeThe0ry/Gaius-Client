//! `SpringFeature`: a fluid source embedded in rock with exactly `rock_count` solid neighbours and `hole_count` open ones.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.SpringFeature
// mirror-of: net.minecraft.world.level.material.FluidState
// mirror-of: net.minecraft.world.level.material.FlowingFluid

use super::cfg::Cfg;
use super::env::{BlockSet, ExecEnv, StateId};
use super::feature::FeatureCtx;
use super::world::{TickKind, WorldView};
use super::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// `BuiltInRegistries.FLUID` ids (`Fluids` declaration order): the tick type of a scheduled fluid tick.
pub const FLUID_ID_WATER: u32 = 2;
pub const FLUID_ID_LAVA: u32 = 4;

#[derive(Clone, Debug)]
pub struct SpringCfg {
    /// `FluidState.createLegacyBlock()` of the configured state.
    pub block: StateId,
    /// `FluidState.getType()` as a fluid registry id.
    pub fluid: u32,
    pub requires_block_below: bool,
    pub rock_count: i32,
    pub hole_count: i32,
    pub valid: BlockSet,
}

impl SpringCfg {
    /// `SpringFeature.CODEC`: `state` (a fluid state), `requires_block_below` (default true), `rock_count` (4),
    /// `hole_count` (1) and `valid_blocks`. A fluid state is `water` or `lava` (source) with an optional `falling`:
    /// `FlowingFluid.getLegacyLevel` is 0 for every source, so the block is the default (level 0) water or lava.
    pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        let name = match c.req("state")? {
            Value::Str(name) => name.as_str(),
            Value::Map(fields) => {
                let mut name = None;
                for (k, v) in fields {
                    match (k.as_str(), v) {
                        ("id", Value::Str(n)) => name = Some(n.as_str()),
                        ("properties", Value::Map(p)) => {
                            for (pk, pv) in p {
                                if pk != "falling" || !matches!(pv, Value::Str(s) if s == "true" || s == "false") {
                                    return Err(ExecError::Unsupported(format!("fluid state property {pk}")));
                                }
                            }
                        }
                        _ => return Err(ExecError::Config(format!("fluid state field {k}"))),
                    }
                }
                name.ok_or_else(|| ExecError::Config("fluid state without id".into()))?
            }
            _ => return Err(ExecError::Config("spring state".into())),
        };
        let (block_name, fluid) = match name {
            "minecraft:water" => ("minecraft:water", FLUID_ID_WATER),
            "minecraft:lava" => ("minecraft:lava", FLUID_ID_LAVA),
            other => return Err(ExecError::Unsupported(format!("spring fluid {other}"))),
        };
        Ok(Self {
            block: env.default_state(env.block_index(block_name)?)?,
            fluid,
            requires_block_below: c.bool_or("requires_block_below", true)?,
            rock_count: c.i32_or("rock_count", 4)?,
            hole_count: c.i32_or("hole_count", 1)?,
            valid: env.block_set(c.req("valid_blocks")?)?,
        })
    }
}

/// `SpringFeature.place`.
pub fn place_spring(cfg: &SpringCfg, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
    let w = ctx.world;
    let env = ctx.env;
    let block_of = |pos: BlockPos| -> Res<u32> { Ok(env.state(w.state_id(pos)?)?.block) };
    if !cfg.valid.contains(block_of(origin.above())?) && !mutant("spring-above-check-dropped") {
        return Ok(false);
    }
    if cfg.requires_block_below && !cfg.valid.contains(block_of(origin.below())?) {
        return Ok(false);
    }
    let here = env.state(w.state_id(origin)?)?;
    if !here.is_air() && !cfg.valid.contains(here.block) {
        return Ok(false);
    }
    let sides = [
        origin.offset(-1, 0, 0),
        origin.offset(1, 0, 0),
        origin.offset(0, 0, -1),
        origin.offset(0, 0, 1),
    ];
    let mut rocks = 0;
    for p in sides.iter().chain(std::iter::once(&origin.below())) {
        if cfg.valid.contains(block_of(*p)?) {
            rocks += 1;
        }
    }
    let mut holes = 0;
    for p in sides.iter().chain(std::iter::once(&origin.below())) {
        if env.state(w.state_id(*p)?)?.is_air() {
            holes += 1;
        }
    }
    let rock_ok = if mutant("spring-rock-count-at-least") {
        rocks >= cfg.rock_count
    } else {
        rocks == cfg.rock_count
    };
    if rock_ok && holes == cfg.hole_count {
        ctx.set_block(&*rng, origin, cfg.block, 2)?;
        w.schedule_tick(
            if mutant("spring-tick-block-kind") {
                TickKind::Block
            } else {
                TickKind::Fluid
            },
            cfg.fluid,
            origin,
        )?;
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::feature::{FeatureCtx, FeatureSlot, Implemented};
    use crate::features::exec::testing::{env, flat_world, state_of};
    use crate::features::exec::testing_wp4::{parse_diff, ScriptedRandom};
    use crate::features::exec::world::SnapshotWorld;

    fn map(fields: &[(&str, Value)]) -> Value {
        let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        f.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Map(f)
    }

    fn s(v: &str) -> Value {
        Value::Str(v.to_owned())
    }

    fn spring(fluid: &str, extra: &[(&str, Value)]) -> FeatureSlot {
        let mut f = vec![
            ("type", s("minecraft:spring_feature")),
            (
                "state",
                map(&[("id", s(fluid)), ("properties", map(&[("falling", s("true"))]))]),
            ),
            (
                "valid_blocks",
                Value::List(vec![s("minecraft:stone"), s("minecraft:dirt")]),
            ),
        ];
        f.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
        FeatureSlot::compile(env(), &map(&f))
    }

    fn implemented(slot: FeatureSlot) -> Implemented {
        match slot {
            FeatureSlot::Implemented(f) => f,
            other => panic!("{other:?}"),
        }
    }

    /// A cavity at (4, 40, 4) in stone: the neighbours listed as air are open, the rest stays stone.
    fn pocket(open: &[(i32, i32, i32)], other: &[((i32, i32, i32), &str)]) -> SnapshotWorld {
        let e = env();
        let mut w = flat_world(e, "minecraft:stone", 63);
        w.set_state(BlockPos::new(4, 40, 4), e.air).unwrap();
        for &(dx, dy, dz) in open {
            w.set_state(BlockPos::new(4 + dx, 40 + dy, 4 + dz), e.air).unwrap();
        }
        for &((dx, dy, dz), name) in other {
            w.set_state(BlockPos::new(4 + dx, 40 + dy, 4 + dz), state_of(e, name))
                .unwrap();
        }
        w
    }

    fn run(f: &Implemented, w: &SnapshotWorld) -> bool {
        let ctx = FeatureCtx::new(env(), w, None);
        f.place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 40, 4))
            .unwrap()
    }

    #[test]
    fn spring_requires_exact_rock_and_hole_counts() {
        let e = env();
        // defaults: four rock neighbours and one hole among west, east, north, south, below
        let f = implemented(spring("minecraft:water", &[]));
        assert!(run(&f, &pocket(&[(1, 0, 0)], &[])), "4 rocks, 1 hole");
        assert!(!run(&f, &pocket(&[(1, 0, 0), (-1, 0, 0)], &[])), "3 rocks, 2 holes");
        assert!(!run(&f, &pocket(&[], &[])), "5 rocks, no hole");
        // rock_count 3, hole_count 1: the stone-neighbour count is compared for equality, not "at least"
        let f3 = implemented(spring("minecraft:water", &[("rock_count", Value::I32(3))]));
        assert!(
            !run(&f3, &pocket(&[(1, 0, 0)], &[])),
            "4 rocks and 1 hole does not match 3 rocks"
        );
        assert!(
            run(&f3, &pocket(&[(1, 0, 0)], &[((-1, 0, 0), "minecraft:gravel")])),
            "3 rocks, 1 hole, 1 other block"
        );
        let _ = e;
    }

    #[test]
    fn spring_checks_the_block_above_the_block_below_and_its_own_block() {
        let e = env();
        let f = implemented(spring("minecraft:water", &[]));
        assert!(
            !run(&f, &pocket(&[(1, 0, 0)], &[((0, 1, 0), "minecraft:gravel")])),
            "above must be a valid block"
        );
        assert!(
            !run(
                &f,
                &pocket(
                    &[(1, 0, 0)],
                    &[((0, 1, 0), "minecraft:stone"), ((0, -1, 0), "minecraft:gravel")]
                )
            ),
            "below must be valid"
        );
        // requires_block_below = false: the block below is neither required nor counted as a rock
        let free = implemented(spring(
            "minecraft:water",
            &[
                ("requires_block_below", Value::Bool(false)),
                ("rock_count", Value::I32(3)),
                ("hole_count", Value::I32(2)),
            ],
        ));
        assert!(
            run(&free, &pocket(&[(1, 0, 0), (0, -1, 0)], &[])),
            "3 rocks (W, N, S), holes: east and below"
        );
        assert!(!run(&f, &pocket(&[(1, 0, 0), (0, -1, 0)], &[])));
        // the block itself must be air or valid
        let mut w = pocket(&[(1, 0, 0)], &[]);
        w.set_state(BlockPos::new(4, 40, 4), state_of(e, "minecraft:gravel"))
            .unwrap();
        assert!(!run(&f, &w));
        w.set_state(BlockPos::new(4, 40, 4), state_of(e, "minecraft:dirt"))
            .unwrap();
        assert!(run(&f, &w), "a valid block is replaced too");
    }

    #[test]
    fn spring_places_a_level_zero_source_and_schedules_a_fluid_tick_of_its_type() {
        let e = env();
        for (fluid, id, block) in [
            ("minecraft:water", 2, "minecraft:water"),
            ("minecraft:lava", 4, "minecraft:lava"),
        ] {
            let f = implemented(spring(fluid, &[]));
            let w = pocket(&[(1, 0, 0)], &[]);
            w.begin_write_trace(true);
            assert!(run(&f, &w));
            let at = BlockPos::new(4, 40, 4);
            let want = e.default_state(e.block_index(block).unwrap()).unwrap();
            assert_eq!(
                w.state_id(at).unwrap(),
                want,
                "{fluid}: FlowingFluid.getLegacyLevel is 0 for a source, falling or not"
            );
            let (bytes, _) = w.encode_diff(0).unwrap();
            let d = parse_diff(&bytes);
            assert_eq!(d.chunks[4].fluid_ticks, vec![(id, at, 3)]);
            assert!(d.chunks[4].block_ticks.is_empty());
            assert_eq!(
                w.take_write_trace().unwrap().count,
                2,
                "section write plus region event"
            );
        }
    }

    #[test]
    fn spring_config_accepts_sources_only_and_reads_the_defaults() {
        assert!(matches!(
            spring("minecraft:flowing_water", &[]),
            FeatureSlot::Broken(ExecError::Unsupported(_))
        ));
        let f = implemented(spring("minecraft:lava", &[]));
        match f {
            Implemented::Spring(c) => {
                assert_eq!(
                    (c.rock_count, c.hole_count, c.requires_block_below, c.fluid),
                    (4, 1, true, FLUID_ID_LAVA)
                );
            }
            other => panic!("{other:?}"),
        }
        let bad = map(&[
            ("type", s("minecraft:spring_feature")),
            (
                "state",
                map(&[("id", s("minecraft:water")), ("properties", map(&[("level", s("3"))]))]),
            ),
            ("valid_blocks", Value::List(vec![s("minecraft:stone")])),
        ]);
        assert!(matches!(
            FeatureSlot::compile(env(), &bad),
            FeatureSlot::Broken(ExecError::Unsupported(_))
        ));
    }
}
