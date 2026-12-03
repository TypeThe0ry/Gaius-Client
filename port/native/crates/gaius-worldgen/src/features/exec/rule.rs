//! Rule tests (`RuleTest`): the block-state matchers of ore targets and similar configurations, compiled from the
//! `predicate_type` dispatch of the GFIR value trees.
//!
//! mirror-of: net.minecraft.world.level.levelgen.structure.templatesystem.RuleTest
//! mirror-of: net.minecraft.world.level.levelgen.structure.templatesystem.AllOfRuleTest
//! mirror-of: net.minecraft.world.level.levelgen.structure.templatesystem.AnyOfRuleTest
//! mirror-of: net.minecraft.world.level.levelgen.structure.templatesystem.NotRuleTest
//! mirror-of: net.minecraft.world.level.levelgen.structure.templatesystem.HeightMatchTest
//! mirror-of: net.minecraft.world.level.levelgen.structure.templatesystem.TagMatchTest

use super::cfg::cfg;
use super::env::{BlockSet, ExecEnv, StateInfo};
use super::{budget, ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::value::Value;

#[derive(Clone, Debug)]
pub enum RuleTest {
    AllOf(Vec<RuleTest>),
    AnyOf(Vec<RuleTest>),
    Not(Box<RuleTest>),
    HeightMatch { min: i32, max: i32 },
    TagMatch(BlockSet),
}

impl RuleTest {
    pub fn compile(env: &ExecEnv, value: &Value) -> Res<Self> {
        Self::compile_depth(env, value, 0)
    }

    fn compile_depth(env: &ExecEnv, value: &Value, depth: usize) -> Res<Self> {
        if depth > budget::NESTING {
            return Err(ExecError::Budget("rule test nesting"));
        }
        let c = cfg(value, "rule test")?;
        let name = c.str("predicate_type")?;
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        let list = || -> Res<Vec<RuleTest>> {
            match c.req("rules")? {
                Value::List(items) => items.iter().map(|v| Self::compile_depth(env, v, depth + 1)).collect(),
                _ => Err(ExecError::Config("rules must be a list".into())),
            }
        };
        Ok(match name {
            "all_of" => Self::AllOf(list()?),
            "any_of" => Self::AnyOf(list()?),
            "not" => Self::Not(Box::new(Self::compile_depth(env, c.req("rule")?, depth + 1)?)),
            "height_match" => Self::HeightMatch {
                min: c.i32("min_inclusive")?,
                max: c.i32("max_inclusive")?,
            },
            "tag_match" => Self::TagMatch(env.tag(c.str("tag")?.trim_start_matches('#'))?.clone()),
            other => return Err(ExecError::Unsupported(format!("rule test {other}"))),
        })
    }

    /// `RuleTest.test(state, pos, random)` (none of the supported tests draws from the random source).
    pub fn test(&self, state: &StateInfo, pos: BlockPos) -> bool {
        match self {
            Self::AllOf(rules) => rules.iter().all(|r| r.test(state, pos)),
            Self::AnyOf(rules) => rules.iter().any(|r| r.test(state, pos)),
            Self::Not(r) => !r.test(state, pos),
            Self::HeightMatch { min, max } => *min <= pos.y && pos.y <= *max,
            Self::TagMatch(set) => set.contains(state.block),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::testing::{env, state_of};

    fn m(fields: &[(&str, Value)]) -> Value {
        let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        f.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Map(f)
    }
    fn s(v: &str) -> Value {
        Value::Str(v.to_owned())
    }

    #[test]
    fn rule_tests_follow_the_template_system_bodies() {
        let e = env();
        let stone = e.states[usize::from(state_of(e, "minecraft:stone"))];
        let dirt = e.states[usize::from(state_of(e, "minecraft:dirt"))];
        let tag = m(&[
            ("predicate_type", s("minecraft:tag_match")),
            ("tag", s("minecraft:base_stone_overworld")),
        ]);
        let height = m(&[
            ("predicate_type", s("minecraft:height_match")),
            ("min_inclusive", Value::I32(0)),
            ("max_inclusive", Value::I32(10)),
        ]);
        let all = m(&[
            ("predicate_type", s("minecraft:all_of")),
            ("rules", Value::List(vec![tag.clone(), height.clone()])),
        ]);
        let any = m(&[
            ("predicate_type", s("minecraft:any_of")),
            ("rules", Value::List(vec![tag.clone(), height.clone()])),
        ]);
        let not = m(&[("predicate_type", s("minecraft:not")), ("rule", tag.clone())]);
        let (all, any, not) = (
            RuleTest::compile(e, &all).unwrap(),
            RuleTest::compile(e, &any).unwrap(),
            RuleTest::compile(e, &not).unwrap(),
        );
        let at = |y| BlockPos::new(0, y, 0);
        assert!(all.test(&stone, at(10)) && !all.test(&stone, at(11)) && !all.test(&dirt, at(5)));
        assert!(any.test(&dirt, at(0)) && any.test(&stone, at(99)) && !any.test(&dirt, at(-1)));
        assert!(!not.test(&stone, at(0)) && not.test(&dirt, at(0)));
        assert!(RuleTest::compile(e, &m(&[("predicate_type", s("minecraft:random_block_match"))])).is_err());
    }
}
