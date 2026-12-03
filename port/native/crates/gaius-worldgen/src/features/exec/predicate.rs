//! Block predicates (`BlockPredicate`), compiled from the GFIR value trees. One evaluator: every read goes through
//! the [`PlacementContext`] and any failure is an error that declines the chunk.
//!
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.AllOfPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.AnyOfPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.NotPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.TrueBlockPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.MatchingBlocksPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.MatchingBlockTagPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.MatchingFluidsPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.HasSturdyFacePredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.SolidPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.ReplaceablePredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.InsideWorldBoundsPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.WouldSurvivePredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.VolumeMatchPredicate
//! mirror-of: net.minecraft.world.level.levelgen.blockpredicates.StateTestingPredicate

use super::cfg::{cfg, type_name, Cfg};
use super::env::{BlockSet, ExecEnv, FluidSet};
use super::placement::PlacementContext;
use super::stats::ExecStats;
use super::survive::SurviveState;
use super::{budget, ExecError, Res};
use crate::features::dir::Direction;
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::value::Value;

pub type Offset = [i32; 3];

#[derive(Clone, Debug)]
pub enum Pred {
    True,
    AllOf(Vec<Pred>),
    AnyOf(Vec<Pred>),
    Not(Box<Pred>),
    MatchingBlocks {
        off: Offset,
        set: BlockSet,
    },
    MatchingBlockTag {
        off: Offset,
        set: BlockSet,
    },
    MatchingFluids {
        off: Offset,
        set: FluidSet,
    },
    HasSturdyFace {
        off: Offset,
        face: Direction,
    },
    Solid {
        off: Offset,
    },
    Replaceable {
        off: Offset,
    },
    InsideWorldBounds {
        off: Offset,
    },
    WouldSurvive {
        off: Offset,
        state: SurviveState,
    },
    VolumeMatch {
        min: Offset,
        max: Offset,
        matching: Box<Pred>,
    },
}

/// `Direction.CODEC` names.
pub fn direction_from_name(name: &str) -> Res<Direction> {
    Ok(match name {
        "down" => Direction::Down,
        "up" => Direction::Up,
        "north" => Direction::North,
        "south" => Direction::South,
        "west" => Direction::West,
        "east" => Direction::East,
        other => return Err(ExecError::Config(format!("unknown direction {other}"))),
    })
}

impl Pred {
    pub fn compile(env: &ExecEnv, value: &Value) -> Res<Self> {
        Self::compile_depth(env, value, 0)
    }

    fn compile_depth(env: &ExecEnv, value: &Value, depth: usize) -> Res<Self> {
        if depth > budget::NESTING {
            return Err(ExecError::Budget("predicate nesting"));
        }
        let c = cfg(value, "block predicate")?;
        let list = |c: &Cfg<'_>| -> Res<Vec<Pred>> {
            match c.req("predicates")? {
                Value::List(items) => items.iter().map(|v| Self::compile_depth(env, v, depth + 1)).collect(),
                _ => Err(ExecError::Config("predicates must be a list".into())),
            }
        };
        Ok(match type_name(&c)? {
            "true" => Self::True,
            "all_of" => Self::AllOf(list(&c)?),
            "any_of" => Self::AnyOf(list(&c)?),
            "not" => Self::Not(Box::new(Self::compile_depth(env, c.req("predicate")?, depth + 1)?)),
            "matching_blocks" => Self::MatchingBlocks {
                off: c.offset()?,
                set: env.block_set(c.req("blocks")?)?,
            },
            "matching_block_tag" => {
                let tag = c.str("tag")?;
                if tag.starts_with('#') && !mutant("codec-matching-tag-hash-accepted") {
                    return Err(ExecError::Config(
                        "matching_block_tag.tag must not start with '#'".into(),
                    ));
                }
                Self::MatchingBlockTag {
                    off: c.offset()?,
                    set: env
                        .tag(if mutant("codec-matching-tag-hash-accepted") {
                            tag.trim_start_matches('#')
                        } else {
                            tag
                        })?
                        .clone(),
                }
            }
            "matching_fluids" => Self::MatchingFluids {
                off: c.offset()?,
                set: env.fluid_set(c.req("fluids")?)?,
            },
            "has_sturdy_face" => Self::HasSturdyFace {
                off: c.offset()?,
                face: direction_from_name(c.str("direction")?)?,
            },
            "solid" => Self::Solid { off: c.offset()? },
            "replaceable" => Self::Replaceable { off: c.offset()? },
            "inside_world_bounds" => Self::InsideWorldBounds { off: c.offset()? },
            "would_survive" => Self::WouldSurvive {
                off: c.offset()?,
                state: SurviveState::compile(env, c.req("state")?)?,
            },
            "volume_match" => {
                let vec3 = |key: &str| -> Res<Offset> { cfg_vec3(&c, key) };
                let (min, max) = (vec3("min")?, vec3("max")?);
                if min[0] > max[0] || min[1] > max[1] || min[2] > max[2] {
                    return Err(ExecError::Config("min bound cannot be larger than max bound".into()));
                }
                Self::VolumeMatch {
                    min,
                    max,
                    matching: Box::new(Self::compile_depth(env, c.req("match")?, depth + 1)?),
                }
            }
            other => return Err(ExecError::Unsupported(format!("block predicate {other}"))),
        })
    }

    /// Index into [`super::stats::PREDICATE_NAMES`].
    pub fn kind(&self) -> usize {
        match self {
            Self::True => 0,
            Self::AllOf(_) => 1,
            Self::AnyOf(_) => 2,
            Self::Not(_) => 3,
            Self::MatchingBlocks { .. } => 4,
            Self::MatchingBlockTag { .. } => 5,
            Self::MatchingFluids { .. } => 6,
            Self::HasSturdyFace { .. } => 7,
            Self::Solid { .. } => 8,
            Self::Replaceable { .. } => 9,
            Self::InsideWorldBounds { .. } => 10,
            Self::WouldSurvive { .. } => 11,
            Self::VolumeMatch { .. } => 12,
        }
    }

    /// `BlockPredicate.test(level, pos)`.
    pub fn test(&self, ctx: &PlacementContext<'_>, pos: BlockPos) -> Res<bool> {
        let result = self.test_inner(ctx, pos)?;
        if let Some(st) = ctx.stats {
            let k = self.kind();
            let counter = if result {
                &st.predicate_true[k]
            } else {
                &st.predicate_false[k]
            };
            ExecStats::bump(counter, 1);
        }
        Ok(result)
    }

    fn test_inner(&self, ctx: &PlacementContext<'_>, pos: BlockPos) -> Res<bool> {
        let at = |off: &Offset| pos.offset(off[0], off[1], off[2]);
        match self {
            Self::True => Ok(true),
            Self::AllOf(children) => {
                let mut all = true;
                for p in children {
                    if !p.test(ctx, pos)? {
                        if !mutant("all-of-short-circuit-skips-draws") {
                            return Ok(false);
                        }
                        // mutant: keep evaluating the remaining children (their reads still happen)
                        all = false;
                    }
                }
                Ok(all)
            }
            Self::AnyOf(children) => {
                for p in children {
                    if p.test(ctx, pos)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Self::Not(p) => Ok(!p.test(ctx, pos)?),
            Self::MatchingBlocks { off, set } | Self::MatchingBlockTag { off, set } => {
                let s = ctx.state(at(off))?;
                Ok(set.contains(s.block))
            }
            Self::MatchingFluids { off, set } => {
                let s = ctx.state(at(off))?;
                Ok(set.contains(s.fluid))
            }
            Self::HasSturdyFace { off, face } => Ok(ctx.state(at(off))?.face_sturdy_full(*face as usize)),
            Self::Solid { off } => Ok(ctx.state(at(off))?.solid()),
            Self::Replaceable { off } => Ok(ctx.state(at(off))?.replaceable()),
            Self::InsideWorldBounds { off } => Ok(!ctx.is_outside_build_height(at(off).y)),
            Self::WouldSurvive { off, state } => ctx.survive.can_survive(ctx, state, at(off)),
            Self::VolumeMatch { min, max, matching } => {
                let (mut x, z0, y0) = (i64::from(min[0]), i64::from(min[2]), i64::from(min[1]));
                while x <= i64::from(max[0]) {
                    let mut z = z0;
                    while z <= i64::from(max[2]) {
                        let mut y = y0;
                        while y <= i64::from(max[1]) {
                            if !matching.test(ctx, pos.offset(x as i32, y as i32, z as i32))? {
                                return Ok(false);
                            }
                            y += 1;
                        }
                        z += 1;
                    }
                    x += 1;
                }
                Ok(true)
            }
        }
    }
}

fn cfg_vec3(c: &Cfg<'_>, key: &str) -> Res<Offset> {
    match c.req(key)? {
        Value::List(items) if items.len() == 3 => {
            let mut out = [0; 3];
            for (slot, item) in out.iter_mut().zip(items) {
                match item {
                    Value::I32(n) if (-16..=16).contains(n) => *slot = *n,
                    _ => return Err(ExecError::Config(format!("{key}: components in -16..=16"))),
                }
            }
            Ok(out)
        }
        _ => Err(ExecError::Config(format!("{key}: expected [x, y, z]"))),
    }
}
