//! `BlockStateProvider` in full: the simple, weighted, random-block, rotated, randomized-int, rule-based and the three
//! noise providers, with the exact draw order of the vanilla classes.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.BlockStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.SimpleStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.WeightedStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RandomBlockProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RotatedBlockProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RandomizedIntStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RuleBasedStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.NoiseBasedStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.NoiseProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.NoiseThresholdProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.DualNoiseProvider
// mirror-of: net.minecraft.util.Util

use gaius_noise::synth32::{NoiseStack, NormalNoise, NormalNoiseParameters, Normalization};
use gaius_noise::{RandomKind, RandomSource};

use super::common::{prop, prop_len, try_with_prop};
use super::Compiled;
use crate::features::dir::{Axis, Direction};
use crate::features::exec::cfg::{cfg, type_name, Cfg};
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::predicate::{direction_from_name, Pred};
use crate::features::exec::providers::{next_bounded, IntProv};
use crate::features::exec::world::WorldView;
use crate::features::exec::{budget, ExecError, Res};
use crate::features::mth;
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

#[derive(Clone, Debug)]
pub enum Bsp {
    Simple(StateId),
    /// `WeightedList<BlockState>`: `nextInt(total)`; a list without weight draws nothing and throws.
    Weighted {
        entries: Vec<(StateId, i32)>,
        total: i32,
    },
    /// The default states of a block list (`HolderSet.getRandomElement`: one `nextInt(size)`); empty = `null`.
    RandomBlock {
        states: Vec<StateId>,
    },
    Rotated {
        state: Box<Bsp>,
        direction: Option<Direction>,
    },
    RandomizedInt {
        source: Box<Bsp>,
        property: String,
        values: IntProv,
    },
    RuleBased {
        fallback: Option<Box<Bsp>>,
        rules: Vec<(Pred, Bsp)>,
    },
    Noise(Box<NoiseCfg>),
    NoiseThreshold(Box<NoiseThresholdCfg>),
    DualNoise(Box<DualNoiseCfg>),
}

#[derive(Clone, Debug)]
pub struct NoiseCfg {
    noise: NoiseStack,
    scale: f32,
    states: Vec<StateId>,
}

#[derive(Clone, Debug)]
pub struct NoiseThresholdCfg {
    noise: NoiseStack,
    scale: f32,
    threshold: f32,
    high_chance: f32,
    default: StateId,
    low: Vec<StateId>,
    high: Vec<StateId>,
}

#[derive(Clone, Debug)]
pub struct DualNoiseCfg {
    noise: NoiseStack,
    slow_noise: NoiseStack,
    scale: f32,
    slow_scale: f32,
    variety: (i32, i32),
    states: Vec<StateId>,
}

/// `Util.getRandom(list, random)`: `list.get(random.nextInt(list.size()))`.
fn pick<T: Copy>(list: &[T], rng: &mut impl BitRandom) -> Res<T> {
    let mut i = next_bounded(rng, i32::try_from(list.len()).unwrap_or(i32::MAX))?;
    if mutant("bsp-random-pick-last") {
        i = i32::try_from(list.len()).unwrap_or(1) - 1;
    }
    list.get(i as usize)
        .copied()
        .ok_or_else(|| ExecError::Bound("random list index".into()))
}

fn state_list(env: &ExecEnv, c: &Cfg<'_>, key: &str) -> Res<Vec<StateId>> {
    match c.req(key)? {
        Value::List(items) => items.iter().map(|v| env.state_from_value(v)).collect(),
        _ => Err(ExecError::Config(format!(
            "{}.{key}: expected a list of block states",
            c.what()
        ))),
    }
}

fn seed_of(c: &Cfg<'_>) -> Res<i64> {
    match c.req("seed")? {
        Value::I64(n) => Ok(*n),
        Value::I32(n) => Ok(i64::from(*n)),
        _ => Err(ExecError::Config(format!("{}.seed: expected a long", c.what()))),
    }
}

fn noise_parameters(c: &Cfg<'_>, key: &str) -> Res<NormalNoiseParameters> {
    let n = cfg(c.req(key)?, "noise parameters")?;
    let mut p = NormalNoiseParameters::new(n.i32("base_octave")?);
    if !(-32..=32).contains(&p.base_octave) {
        return Err(ExecError::Config("base_octave must be in -32..=32".into()));
    }
    p.base_amplitude = n.f64_or("base_amplitude", 1.0)?;
    if !(9.999999747378752E-6..=1000000.0).contains(&p.base_amplitude) {
        return Err(ExecError::Config("base_amplitude out of range".into()));
    }
    p.octave_count = n.i32_or("octave_count", 1)?;
    if !(1..=32).contains(&p.octave_count) {
        return Err(ExecError::Config("octave_count must be in 1..=32".into()));
    }
    p.normalize = match n.get("normalize") {
        None => Normalization::Enabled,
        Some(Value::Str(s)) => match s.as_str() {
            "enabled" => Normalization::Enabled,
            "disabled" => Normalization::Disabled,
            "legacy" => Normalization::Legacy,
            other => return Err(ExecError::Config(format!("normalization {other}"))),
        },
        Some(_) => return Err(ExecError::Config("normalize must be a string".into())),
    };
    if let Some(v) = n.get("amplitude_modifiers") {
        let Value::List(items) = v else {
            return Err(ExecError::Config("amplitude_modifiers must be a list".into()));
        };
        if items.len() > 32 {
            return Err(ExecError::Config("too many amplitude modifiers".into()));
        }
        p.amplitude_modifiers = items
            .iter()
            .map(|x| match x {
                Value::F64(d) if (0.0..=1_000_000.0).contains(d) => Ok(*d),
                _ => Err(ExecError::Config("amplitude modifier".into())),
            })
            .collect::<Res<Vec<_>>>()?;
        if !p.amplitude_modifiers.is_empty() && p.amplitude_modifiers.len() != p.octave_count as usize {
            return Err(ExecError::Config(
                "amplitude modifiers do not match the octave count".into(),
            ));
        }
    }
    Ok(p)
}

/// `NoiseBasedStateProvider(seed, parameters, scale)`: `parameters.create(new WorldgenRandom(new LegacyRandomSource(seed)))`.
fn make_noise(p: NormalNoiseParameters, seed: i64) -> NoiseStack {
    let mut random = RandomSource::new(RandomKind::Legacy, seed);
    NormalNoise::new(p).create(&mut random)
}

fn scale_of(c: &Cfg<'_>, key: &str) -> Res<f32> {
    let s = c.f32(key)?;
    if !(1.0E-4..=f32::MAX).contains(&s) {
        return Err(ExecError::Config(format!("{}.{key} out of range", c.what())));
    }
    Ok(s)
}

impl Bsp {
    /// `BlockStateProvider.CODEC` in a provider position: a typed map, or a block state map (the simple provider).
    pub fn compile(env: &ExecEnv, value: &Value) -> Res<Compiled<Self>> {
        Self::compile_depth(env, value, 0)
    }

    pub fn compile_depth(env: &ExecEnv, value: &Value, depth: usize) -> Res<Compiled<Self>> {
        if depth > budget::NESTING {
            return Err(ExecError::Budget("state provider nesting"));
        }
        let Value::Map(fields) = value else {
            return Err(ExecError::Config(
                "block state provider reference is not baked into the image".into(),
            ));
        };
        if !fields.iter().any(|(k, _)| k == "type") {
            return Ok(Ok(Self::Simple(env.state_from_value(value)?)));
        }
        let c = cfg(value, "block state provider")?;
        macro_rules! sub {
            ($v:expr) => {
                match Self::compile_depth(env, $v, depth + 1)? {
                    Ok(p) => p,
                    Err(m) => return Ok(Err(m)),
                }
            };
        }
        Ok(Ok(match type_name(&c)? {
            "simple_state_provider" => Self::Simple(env.state_from_value(c.req("state")?)?),
            "weighted" => {
                let Value::List(items) = c.req("entries")? else {
                    return Err(ExecError::Config("weighted provider entries must be a list".into()));
                };
                let mut entries = Vec::with_capacity(items.len());
                let mut total = 0i32;
                for item in items {
                    let e = cfg(item, "weighted state entry")?;
                    let weight = e.i32("weight")?;
                    if weight < 0 {
                        return Err(ExecError::Config("weight should be >= 0".into()));
                    }
                    total = total
                        .checked_add(weight)
                        .ok_or_else(|| ExecError::Bound("weighted list total weight overflows".into()))?;
                    entries.push((env.state_from_value(e.req("data")?)?, weight));
                }
                if entries.is_empty() {
                    return Err(ExecError::Config("weighted state provider without entries".into()));
                }
                if total == 0 && !mutant("codec-weighted-zero-accepted") {
                    return Err(ExecError::Config(
                        "weighted state provider must contain at least one entry with non-zero weight".into(),
                    ));
                }
                Self::Weighted { entries, total }
            }
            "random_block" => {
                let blocks = c.req("blocks")?;
                let Value::List(items) = blocks else {
                    return Ok(Err("random_block with a tag".into()));
                };
                let mut states = Vec::with_capacity(items.len());
                for item in items {
                    let Value::Str(name) = item else {
                        return Err(ExecError::Config("random_block blocks must be names".into()));
                    };
                    states.push(env.default_state(env.block_index(name)?)?);
                }
                Self::RandomBlock { states }
            }
            "rotated" => {
                let direction = match c.get("direction") {
                    None => None,
                    Some(Value::Str(s)) => Some(direction_from_name(s)?),
                    Some(_) => return Err(ExecError::Config("rotated direction".into())),
                };
                Self::Rotated {
                    state: Box::new(sub!(c.req("state")?)),
                    direction,
                }
            }
            "randomized_int" => Self::RandomizedInt {
                source: Box::new(sub!(c.req("source")?)),
                property: c.str("property")?.to_owned(),
                values: IntProv::compile(c.req("values")?)?,
            },
            "rule_based" => {
                let fallback = match c.get("fallback") {
                    Some(v) => Some(Box::new(sub!(v))),
                    None => None,
                };
                let Value::List(items) = c.req("rules")? else {
                    return Err(ExecError::Config("rule based provider rules must be a list".into()));
                };
                let mut rules = Vec::with_capacity(items.len());
                for item in items {
                    let r = cfg(item, "state provider rule")?;
                    rules.push((Pred::compile(env, r.req("if_true")?)?, sub!(r.req("then")?)));
                }
                Self::RuleBased { fallback, rules }
            }
            "noise" => Self::Noise(Box::new(NoiseCfg {
                noise: make_noise(noise_parameters(&c, "noise")?, seed_of(&c)?),
                scale: scale_of(&c, "scale")?,
                states: nonempty(state_list(env, &c, "states")?)?,
            })),
            "noise_threshold" => {
                let threshold = c.f32("threshold")?;
                let high_chance = c.f32("high_chance")?;
                if !(-1.0..=1.0).contains(&threshold) || !(0.0..=1.0).contains(&high_chance) {
                    return Err(ExecError::Config("noise threshold provider out of range".into()));
                }
                Self::NoiseThreshold(Box::new(NoiseThresholdCfg {
                    noise: make_noise(noise_parameters(&c, "noise")?, seed_of(&c)?),
                    scale: scale_of(&c, "scale")?,
                    threshold,
                    high_chance,
                    default: env.state_from_value(c.req("default_state")?)?,
                    low: nonempty(state_list(env, &c, "low_states")?)?,
                    high: nonempty(state_list(env, &c, "high_states")?)?,
                }))
            }
            "dual_noise" => {
                let variety = match c.req("variety")? {
                    Value::List(v) if v.len() == 2 => match (&v[0], &v[1]) {
                        (Value::I32(a), Value::I32(b)) if (1..=64).contains(a) && (1..=64).contains(b) && a <= b => {
                            (*a, *b)
                        }
                        _ => return Err(ExecError::Config("variety must be an ordered range in 1..=64".into())),
                    },
                    _ => return Err(ExecError::Config("variety must be [min, max]".into())),
                };
                Self::DualNoise(Box::new(DualNoiseCfg {
                    noise: make_noise(noise_parameters(&c, "noise")?, seed_of(&c)?),
                    slow_noise: make_noise(noise_parameters(&c, "slow_noise")?, seed_of(&c)?),
                    scale: scale_of(&c, "scale")?,
                    slow_scale: scale_of(&c, "slow_scale")?,
                    variety,
                    states: nonempty(state_list(env, &c, "states")?)?,
                }))
            }
            other => return Ok(Err(format!("block state provider {other}"))),
        }))
    }

    /// Every state this provider can yield (for compile-time checks), `None` when it depends on the world
    /// (a rule-based provider without a fallback may return the world's own state).
    pub fn possible_states(&self, out: &mut Vec<StateId>) -> bool {
        match self {
            Self::Simple(s) => out.push(*s),
            Self::Weighted { entries, .. } => out.extend(entries.iter().map(|(s, _)| *s)),
            Self::RandomBlock { states } => out.extend(states),
            Self::Rotated { state, .. } => return state.possible_states(out),
            Self::RandomizedInt { source, .. } => return source.possible_states(out),
            Self::RuleBased { fallback, rules } => {
                let mut exact = fallback.is_some();
                for (_, p) in rules {
                    exact &= p.possible_states(out);
                }
                if let Some(f) = fallback {
                    exact &= f.possible_states(out);
                }
                return exact;
            }
            Self::Noise(n) => out.extend(&n.states),
            Self::NoiseThreshold(n) => {
                out.push(n.default);
                out.extend(&n.low);
                out.extend(&n.high);
            }
            Self::DualNoise(n) => out.extend(&n.states),
        }
        true
    }

    /// `BlockStateProvider.getOptionalState(level, random, pos)`.
    pub fn optional_state(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        pos: BlockPos,
    ) -> Res<Option<StateId>> {
        match self {
            Self::RandomBlock { states } => {
                // `HolderSet.getRandomElement`: empty set -> no draw, `null`
                if states.is_empty() {
                    return Ok(None);
                }
                Ok(Some(pick(states, rng)?))
            }
            Self::RuleBased { fallback, rules } => {
                for (cond, then) in rules {
                    if cond.test(&ctx.pctx, pos)? {
                        let r = then.optional_state(ctx, rng, pos)?;
                        if r.is_some() || mutant("bsp-rule-no-fallthrough") {
                            return Ok(r);
                        }
                    }
                }
                match fallback {
                    Some(f) => f.optional_state(ctx, rng, pos),
                    None => Ok(None),
                }
            }
            other => Ok(Some(other.state(ctx, rng, pos)?)),
        }
    }

    /// `BlockStateProvider.getState(level, random, pos)`.
    pub fn state(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<StateId> {
        match self {
            Self::Simple(s) => Ok(*s),
            Self::Weighted { entries, total } => {
                if *total == 0 {
                    return Err(ExecError::Bound("Weighted list has no elements".into()));
                }
                if mutant("bsp-weighted-first") {
                    return Ok(entries[0].0);
                }
                let mut index = next_bounded(rng, *total)?;
                for (state, weight) in entries {
                    index -= *weight;
                    if index < 0 {
                        return Ok(*state);
                    }
                }
                Err(ExecError::Bound("weighted list index beyond total".into()))
            }
            Self::RandomBlock { states } => {
                if states.is_empty() {
                    return state_at(ctx, pos);
                }
                pick(states, rng)
            }
            Self::Rotated { state, direction } => {
                // `direction.orElseGet(() -> Direction.getRandom(random))` BEFORE the inner provider is evaluated
                let early = if mutant("bsp-rotated-state-first") {
                    Some(state.state(ctx, rng, pos)?)
                } else {
                    None
                };
                let dir = match direction {
                    Some(d) => *d,
                    None => Direction::get_random(rng),
                };
                let mut s = match early {
                    Some(s) => s,
                    None => state.state(ctx, rng, pos)?,
                };
                let env = ctx.env;
                // `trySetValue(AXIS)`, `trySetValue(FACING)`, then `trySetValue(HORIZONTAL_FACING)` when the axis is
                // horizontal: the properties are distinguished by their domain (3 / 6 / 4 values)
                if prop_len(env, s, "axis") == Some(3) {
                    s = try_with_prop(env, s, "axis", axis_name(dir.axis()));
                }
                if prop_len(env, s, "facing") == Some(6) {
                    s = try_with_prop(env, s, "facing", dir_name(dir));
                }
                if dir.axis().is_horizontal() && prop_len(env, s, "facing") == Some(4) {
                    s = try_with_prop(env, s, "facing", dir_name(dir));
                }
                Ok(s)
            }
            Self::RandomizedInt {
                source,
                property,
                values,
            } => {
                let s = source.state(ctx, rng, pos)?;
                if prop(ctx.env, s, property).is_none() {
                    // `findProperty` fails: the unchanged state, no draw
                    if mutant("bsp-randomized-int-always-draws") {
                        let _ = values.sample(rng)?;
                    }
                    return Ok(s);
                }
                let v = values.sample(rng)?;
                match super::common::with_prop(ctx.env, s, property, &v.to_string()) {
                    Some(n) => Ok(n),
                    None => Err(ExecError::Config(format!("property {property} has no value {v}"))),
                }
            }
            Self::RuleBased { .. } => match self.optional_state(ctx, rng, pos)? {
                Some(s) => Ok(s),
                None => state_at(ctx, pos),
            },
            Self::Noise(n) => {
                let v = noise_value(&n.noise, pos, f64::from(n.scale));
                index_by_noise(&n.states, v)
            }
            Self::NoiseThreshold(n) => {
                let v = f64::from(noise_value(&n.noise, pos, f64::from(n.scale)));
                if v < f64::from(n.threshold) {
                    return pick(&n.low, rng);
                }
                if (rng.next_float() < n.high_chance) != mutant("bsp-threshold-chance-inverted") {
                    return pick(&n.high, rng);
                }
                Ok(n.default)
            }
            Self::DualNoise(n) => {
                let slow = f64::from(slow_noise_value(&n.slow_noise, pos, n.slow_scale));
                let count = dual_count(slow, n.variety);
                let mut chosen = Vec::with_capacity(count.max(0) as usize);
                for i in 0..count.max(0) {
                    let p = pos.offset(i.wrapping_mul(54545), 0, i.wrapping_mul(34234));
                    let sv = slow_noise_value(&n.slow_noise, p, n.slow_scale);
                    chosen.push(index_by_noise(&n.states, sv)?);
                }
                let v = noise_value(&n.noise, pos, f64::from(n.scale));
                index_by_noise(&chosen, v)
            }
        }
    }
}

/// `(int) Mth.clampedMap(slowNoise, -1, 1, variety.min, variety.max + 1)`: how many states the slow noise leaves in play.
fn dual_count(slow: f64, variety: (i32, i32)) -> i32 {
    let max = if mutant("bsp-dual-variety-max-exclusive") {
        variety.1
    } else {
        variety.1.wrapping_add(1)
    };
    mth::clamped_map(slow, -1.0, 1.0, f64::from(variety.0), f64::from(max)) as i32
}

fn nonempty(v: Vec<StateId>) -> Res<Vec<StateId>> {
    if v.is_empty() {
        Err(ExecError::Config("state list must not be empty".into()))
    } else {
        Ok(v)
    }
}

fn state_at(ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<StateId> {
    ctx.world.state_id(pos)
}

/// `NoiseBasedStateProvider.getNoiseValue(pos, scale)`: `noise.get(x * scale, y * scale, z * scale)` (float).
fn noise_value(noise: &NoiseStack, pos: BlockPos, scale: f64) -> f32 {
    noise.get(
        f64::from(pos.x) * scale,
        f64::from(pos.y) * scale,
        f64::from(pos.z) * scale,
    )
}

/// `DualNoiseProvider.getSlowNoiseValue(pos)`: `slowNoise.get(x * slowScale, ...)` where the product is a float.
fn slow_noise_value(noise: &NoiseStack, pos: BlockPos, scale: f32) -> f32 {
    noise.get(
        f64::from(pos.x as f32 * scale),
        f64::from(pos.y as f32 * scale),
        f64::from(pos.z as f32 * scale),
    )
}

/// `NoiseProvider.getRandomState(states, noise)`: index `(int) (clamp((1 + noise) / 2, 0, 0.9999) * size)`.
fn index_by_noise(states: &[StateId], noise: f32) -> Res<StateId> {
    let t = if mutant("bsp-noise-no-halving") {
        mth::clamp_f32(noise, 0.0, 0.9999f32)
    } else {
        mth::clamp_f32(
            (1.0f32 + noise)
                / (if crate::features::random::mutant("audit6-bsp-noise-div") {
                    2.1f32
                } else {
                    2.0f32
                }),
            0.0,
            0.9999f32,
        )
    };
    // `list.get((int) (t * size))`: an empty list (a dual noise whose variety count is 0) throws in vanilla
    let i = (t * states.len() as f32) as usize;
    states
        .get(i.min(states.len().saturating_sub(1)))
        .copied()
        .ok_or_else(|| ExecError::Bound("noise state list is empty".into()))
}

fn axis_name(a: Axis) -> &'static str {
    match a {
        Axis::X => "x",
        Axis::Y => "y",
        Axis::Z => "z",
    }
}

fn dir_name(d: Direction) -> &'static str {
    match d {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

#[cfg(test)]
pub fn index_by_noise_for_tests(states: &[StateId], noise: f32) -> StateId {
    index_by_noise(states, noise).expect("non-empty list")
}

#[cfg(test)]
pub fn dual_count_for_tests(slow: f64, variety: (i32, i32)) -> i32 {
    dual_count(slow, variety)
}
