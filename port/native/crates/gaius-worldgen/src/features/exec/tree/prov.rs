//! `BlockStateProvider`s as the tree classes use them: simple, weighted, rule based, randomized int, and the data-pack
//! registry entries (`worldgen/block_state_provider`) the baked image only carries by name.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.SimpleStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.WeightedStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RuleBasedStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RandomizedIntStateProvider
// mirror-of: net.minecraft.util.random.WeightedList

use super::shared::{default_state, state_from_value, with_prop, Lvl};
use crate::features::exec::cfg::{cfg, type_name};
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::predicate::Pred;
use crate::features::exec::providers::{next_bounded, IntProv};
use crate::features::exec::{budget, ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;
use crate::features::value::Value;

#[derive(Clone, Debug)]
pub enum Prov {
    Simple(StateId),
    /// `WeightedList`: one `nextInt(total)` draw, then the first entry whose cumulative weight exceeds it.
    Weighted {
        entries: Vec<(StateId, i32)>,
        total: i32,
    },
    RuleBased {
        fallback: Option<Box<Prov>>,
        rules: Vec<(Pred, Prov)>,
    },
    /// `RandomizedIntStateProvider`: the source state with an integer property set from an int provider.
    RandomizedInt {
        source: Box<Prov>,
        property: String,
        values: IntProv,
    },
}

/// The three `worldgen/block_state_provider` entries of the 26.3 data pack that the tree configurations reference by
/// name (the baked image does not carry that registry). Verified against the jar JSON by `registry_providers_match_the_data_pack`.
fn registry_entry(env: &ExecEnv, name: &str) -> Res<Option<Prov>> {
    let tag = |t: &str| -> Res<Pred> {
        Pred::compile(
            env,
            &Value::Map(vec![
                ("tag".into(), Value::Str(t.into())),
                ("type".into(), Value::Str("minecraft:matching_block_tag".into())),
            ]),
        )
    };
    Ok(match name {
        "minecraft:soil_beneath_tree" => Some(Prov::RuleBased {
            fallback: None,
            rules: vec![(
                Pred::Not(Box::new(tag("minecraft:cannot_replace_below_tree_trunk")?)),
                Prov::Simple(default_state(env, "minecraft:dirt")?),
            )],
        }),
        "minecraft:podzol_beneath_tree" => {
            let podzol = env.block_index("minecraft:podzol")?;
            let id = env
                .ir
                .blocks
                .state_id(podzol as usize, &[("snowy", "false")])
                .and_then(|g| StateId::try_from(g).ok())
                .ok_or_else(|| ExecError::Registry("podzol state".into()))?;
            Some(Prov::RuleBased {
                fallback: None,
                rules: vec![(tag("minecraft:beneath_tree_podzol_replaceable")?, Prov::Simple(id))],
            })
        }
        "minecraft:mangrove_propagule" => {
            let source = Value::Map(vec![
                ("id".into(), Value::Str("minecraft:mangrove_propagule".into())),
                (
                    "properties".into(),
                    Value::Map(vec![
                        ("age".into(), Value::Str("0".into())),
                        ("hanging".into(), Value::Str("true".into())),
                        ("stage".into(), Value::Str("0".into())),
                        ("waterlogged".into(), Value::Str("false".into())),
                    ]),
                ),
            ]);
            Some(Prov::RandomizedInt {
                source: Box::new(Prov::Simple(state_from_value(env, &source)?)),
                property: "age".into(),
                values: IntProv::Uniform { min: 0, max: 4 },
            })
        }
        _ => None,
    })
}

impl Prov {
    /// `BlockStateProvider.CODEC` as a `Holder` field: a registry name, an inline typed provider or a bare block state.
    pub fn compile(env: &ExecEnv, value: &Value) -> Res<Self> {
        Self::compile_depth(env, value, 0)
    }

    fn compile_depth(env: &ExecEnv, value: &Value, depth: usize) -> Res<Self> {
        if depth > budget::NESTING {
            return Err(ExecError::Budget("state provider nesting"));
        }
        match value {
            Value::Str(name) => match registry_entry(env, name)? {
                Some(p) => Ok(p),
                None => Ok(Self::Simple(state_from_value(env, value)?)),
            },
            Value::Map(fields) if fields.iter().any(|(k, _)| k == "type") => {
                let c = cfg(value, "block state provider")?;
                match type_name(&c)? {
                    "simple_state_provider" => Ok(Self::Simple(state_from_value(env, c.req("state")?)?)),
                    "weighted_state_provider" | "weighted" => {
                        let Value::List(items) = c.req("entries")? else {
                            return Err(ExecError::Config("weighted provider entries".into()));
                        };
                        if items.is_empty() {
                            return Err(ExecError::Config("Weighted list must have at least one entry".into()));
                        }
                        let mut entries = Vec::with_capacity(items.len());
                        let mut total = 0i64;
                        for item in items {
                            let e = cfg(item, "weighted entry")?;
                            let weight = e.i32("weight")?;
                            if weight < 1 {
                                return Err(ExecError::Config("weight must be positive".into()));
                            }
                            total += i64::from(weight);
                            entries.push((state_from_value(env, e.req("data")?)?, weight));
                        }
                        let total = i32::try_from(total)
                            .map_err(|_| ExecError::Config("Sum of weights must be <= 2147483647".into()))?;
                        Ok(Self::Weighted { entries, total })
                    }
                    "rule_based" => {
                        let fallback = match c.get("fallback") {
                            Some(v) => Some(Box::new(Self::compile_depth(env, v, depth + 1)?)),
                            None => None,
                        };
                        let Value::List(items) = c.req("rules")? else {
                            return Err(ExecError::Config("rule based provider rules".into()));
                        };
                        let mut rules = Vec::with_capacity(items.len());
                        for item in items {
                            let r = cfg(item, "state provider rule")?;
                            rules.push((
                                Pred::compile(env, r.req("if_true")?)?,
                                Self::compile_depth(env, r.req("then")?, depth + 1)?,
                            ));
                        }
                        Ok(Self::RuleBased { fallback, rules })
                    }
                    "randomized_int_state_provider" | "randomized_int" => Ok(Self::RandomizedInt {
                        source: Box::new(Self::compile_depth(env, c.req("source")?, depth + 1)?),
                        property: c.str("property")?.to_owned(),
                        values: IntProv::compile(c.req("values")?)?,
                    }),
                    other => Err(ExecError::Unsupported(format!("block state provider {other}"))),
                }
            }
            other => Ok(Self::Simple(state_from_value(env, other)?)),
        }
    }

    /// `BlockStateProvider.getState(level, random, pos)`.
    pub fn state<R: BitRandom>(&self, lv: &Lvl<'_>, rng: &mut R, pos: BlockPos) -> Res<StateId> {
        match self {
            Self::Simple(s) => Ok(*s),
            Self::Weighted { entries, total } => {
                let mut index = next_bounded(rng, *total - i32::from(mutant("prov-weighted-total")))?;
                for (s, w) in entries {
                    index -= w;
                    if index < 0 {
                        return Ok(*s);
                    }
                }
                Err(ExecError::Bound("weighted list selector".into()))
            }
            Self::RuleBased { .. } => match self.optional_state(lv, rng, pos)? {
                Some(s) => Ok(s),
                None => lv.state_id(pos),
            },
            Self::RandomizedInt {
                source,
                property,
                values,
            } => {
                let base = source.state(lv, rng, pos)?;
                if super::shared::prop(lv.env(), base, property).is_none() {
                    return Ok(base);
                }
                let v = values.sample(rng)?;
                with_prop(lv.env(), base, property, &v.to_string())
            }
        }
    }

    /// `BlockStateProvider.getOptionalState`: only the rule based provider can answer `null`.
    pub fn optional_state<R: BitRandom>(&self, lv: &Lvl<'_>, rng: &mut R, pos: BlockPos) -> Res<Option<StateId>> {
        match self {
            Self::RuleBased { fallback, rules } => {
                for (cond, then) in rules {
                    if cond.test(&lv.f.pctx, pos)? {
                        if let Some(s) = then.optional_state(lv, rng, pos)? {
                            return Ok(Some(s));
                        }
                    }
                }
                match fallback {
                    Some(f) => f.optional_state(lv, rng, pos),
                    None => Ok(None),
                }
            }
            other => Ok(Some(other.state(lv, rng, pos)?)),
        }
    }
}
