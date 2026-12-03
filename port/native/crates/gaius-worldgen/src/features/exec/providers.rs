//! Integer providers, height providers and vertical anchors, compiled from the GFIR value trees and sampled with the
//! exact draw order of the vanilla classes.
//!
//! mirror-of: net.minecraft.util.valueproviders.ConstantInt
//! mirror-of: net.minecraft.util.valueproviders.UniformInt
//! mirror-of: net.minecraft.util.valueproviders.BiasedToBottomInt
//! mirror-of: net.minecraft.util.valueproviders.VeryBiasedToBottomInt
//! mirror-of: net.minecraft.util.valueproviders.ClampedInt
//! mirror-of: net.minecraft.util.valueproviders.ClampedNormalInt
//! mirror-of: net.minecraft.util.valueproviders.TrapezoidInt
//! mirror-of: net.minecraft.util.valueproviders.WeightedListInt
//! mirror-of: net.minecraft.util.valueproviders.ConstantFloat
//! mirror-of: net.minecraft.util.valueproviders.UniformFloat
//! mirror-of: net.minecraft.util.valueproviders.ClampedNormalFloat
//! mirror-of: net.minecraft.util.valueproviders.TrapezoidFloat
//! mirror-of: net.minecraft.util.random.WeightedList
//! mirror-of: net.minecraft.world.level.levelgen.heightproviders.ConstantHeight
//! mirror-of: net.minecraft.world.level.levelgen.heightproviders.UniformHeight
//! mirror-of: net.minecraft.world.level.levelgen.heightproviders.BiasedToBottomHeight
//! mirror-of: net.minecraft.world.level.levelgen.heightproviders.VeryBiasedToBottomHeight
//! mirror-of: net.minecraft.world.level.levelgen.heightproviders.TrapezoidHeight
//! mirror-of: net.minecraft.world.level.levelgen.heightproviders.WeightedListHeight
//! mirror-of: net.minecraft.world.level.levelgen.VerticalAnchor
//! mirror-of: net.minecraft.world.level.levelgen.WorldGenerationContext

use super::cfg::{cfg, type_name, Cfg};
use super::{budget, ExecError, Res};
use crate::features::mth;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// `RandomSource.nextInt(bound)`: vanilla throws for `bound <= 0`; here that is an error, never a silent 0.
#[inline]
pub fn next_bounded(r: &mut impl BitRandom, bound: i32) -> Res<i32> {
    if bound <= 0 {
        Err(ExecError::Bound(format!("nextInt({bound})")))
    } else {
        Ok(r.next_int_bound(bound))
    }
}

/// `Mth.randomBetweenInclusive(random, min, max)` = `nextInt(max - min + 1) + min` (int arithmetic wraps).
#[inline]
pub fn between_inclusive(r: &mut impl BitRandom, min: i32, max: i32) -> Res<i32> {
    Ok(next_bounded(r, max.wrapping_sub(min).wrapping_add(1))?.wrapping_add(min))
}

/// `Mth.nextInt(random, min, max)`: `min` without a draw when `min >= max`.
#[inline]
pub fn next_int_or_min(r: &mut impl BitRandom, min: i32, max: i32) -> Res<i32> {
    if min >= max {
        Ok(min)
    } else {
        Ok(next_bounded(r, max.wrapping_sub(min).wrapping_add(1))?.wrapping_add(min))
    }
}

fn depth_check(depth: usize) -> Res<()> {
    if depth > budget::NESTING {
        Err(ExecError::Budget("provider nesting"))
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// IntProvider
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum IntProv {
    Constant(i32),
    Uniform {
        min: i32,
        max: i32,
    },
    BiasedToBottom {
        min: i32,
        max: i32,
    },
    VeryBiasedToBottom {
        min: i32,
        max: i32,
    },
    Clamped {
        source: Box<IntProv>,
        min: i32,
        max: i32,
    },
    ClampedNormal {
        mean: f32,
        deviation: f32,
        min: i32,
        max: i32,
    },
    Trapezoid {
        min: i32,
        max: i32,
        plateau: i32,
    },
    WeightedList {
        entries: Vec<(IntProv, i32)>,
        total: i32,
    },
}

fn need_ordered(c: &Cfg<'_>, min: i32, max: i32) -> Res<()> {
    if max < min {
        Err(ExecError::Config(format!("{}: max must be at least min", c.what())))
    } else {
        Ok(())
    }
}

impl IntProv {
    /// `IntProviders.CODEC`: a bare int is a constant, a map dispatches on `type`.
    pub fn compile(value: &Value) -> Res<Self> {
        Self::compile_depth(value, 0)
    }

    fn compile_depth(value: &Value, depth: usize) -> Res<Self> {
        depth_check(depth)?;
        if let Value::I32(n) = value {
            return Ok(Self::Constant(*n));
        }
        let c = cfg(value, "int provider")?;
        match type_name(&c)? {
            "constant" => Ok(Self::Constant(c.i32("value")?)),
            "uniform" => {
                let (min, max) = (c.i32("min_inclusive")?, c.i32("max_inclusive")?);
                need_ordered(&c, min, max)?;
                Ok(Self::Uniform { min, max })
            }
            "biased_to_bottom" => {
                let (min, max) = (c.i32("min_inclusive")?, c.i32("max_inclusive")?);
                need_ordered(&c, min, max)?;
                Ok(Self::BiasedToBottom { min, max })
            }
            "very_biased_to_bottom" => {
                let (min, max) = (c.i32("min_inclusive")?, c.i32("max_inclusive")?);
                need_ordered(&c, min, max)?;
                Ok(Self::VeryBiasedToBottom { min, max })
            }
            "clamped" => {
                let (min, max) = (c.i32("min_inclusive")?, c.i32("max_inclusive")?);
                need_ordered(&c, min, max)?;
                let source = Self::compile_depth(c.req("source")?, depth + 1)?;
                Ok(Self::Clamped {
                    source: Box::new(source),
                    min,
                    max,
                })
            }
            "clamped_normal" => {
                let (min, max) = (c.i32("min_inclusive")?, c.i32("max_inclusive")?);
                need_ordered(&c, min, max)?;
                Ok(Self::ClampedNormal {
                    mean: c.f32("mean")?,
                    deviation: c.f32("deviation")?,
                    min,
                    max,
                })
            }
            "trapezoid" => {
                let (min, max, plateau) = (c.i32("min")?, c.i32("max")?, c.i32("plateau")?);
                need_ordered(&c, min, max)?;
                if plateau > max.wrapping_sub(min) {
                    return Err(ExecError::Config(
                        "trapezoid: plateau can't be larger than the size of the range".into(),
                    ));
                }
                Ok(Self::Trapezoid { min, max, plateau })
            }
            "weighted_list" => {
                let entries = weighted_entries(&c, |v| Self::compile_depth(v, depth + 1))?;
                let total = total_weight(&entries)?;
                Ok(Self::WeightedList { entries, total })
            }
            other => Err(ExecError::Unsupported(format!("int provider {other}"))),
        }
    }

    /// `IntProvider.minInclusive()`.
    pub fn min_inclusive(&self) -> i32 {
        match self {
            Self::Constant(v) => *v,
            Self::Uniform { min, .. }
            | Self::BiasedToBottom { min, .. }
            | Self::VeryBiasedToBottom { min, .. }
            | Self::ClampedNormal { min, .. }
            | Self::Trapezoid { min, .. } => *min,
            Self::Clamped { source, min, .. } => (*min).max(source.min_inclusive()),
            Self::WeightedList { entries, .. } => entries.iter().map(|(p, _)| p.min_inclusive()).min().unwrap_or(0),
        }
    }

    /// `IntProvider.maxInclusive()`.
    pub fn max_inclusive(&self) -> i32 {
        match self {
            Self::Constant(v) => *v,
            Self::Uniform { max, .. }
            | Self::BiasedToBottom { max, .. }
            | Self::VeryBiasedToBottom { max, .. }
            | Self::ClampedNormal { max, .. }
            | Self::Trapezoid { max, .. } => *max,
            Self::Clamped { source, max, .. } => (*max).min(source.max_inclusive()),
            Self::WeightedList { entries, .. } => entries.iter().map(|(p, _)| p.max_inclusive()).max().unwrap_or(0),
        }
    }

    /// `IntProviders.codec(min, max)`: the provider's range must lie inside `[lo, hi]`.
    pub fn compile_in_range(value: &Value, lo: i32, hi: i32) -> Res<Self> {
        let p = Self::compile(value)?;
        if p.min_inclusive() < lo {
            return Err(ExecError::Config(format!(
                "value provider too low: {} < {lo}",
                p.min_inclusive()
            )));
        }
        if p.max_inclusive() > hi {
            return Err(ExecError::Config(format!(
                "value provider too high: {} > {hi}",
                p.max_inclusive()
            )));
        }
        Ok(p)
    }

    pub fn sample(&self, r: &mut impl BitRandom) -> Res<i32> {
        match self {
            Self::Constant(v) => Ok(*v),
            Self::Uniform { min, max } => between_inclusive(r, *min, *max),
            Self::BiasedToBottom { min, max } => {
                let inner = next_bounded(r, max.wrapping_sub(*min).wrapping_add(1))?;
                Ok(min.wrapping_add(next_bounded(r, inner.wrapping_add(1))?))
            }
            Self::VeryBiasedToBottom { min, max } => {
                let a = next_bounded(r, max.wrapping_sub(*min).wrapping_add(1))?;
                let b = next_bounded(r, a.wrapping_add(1))?;
                Ok(min.wrapping_add(next_bounded(r, b.wrapping_add(1))?))
            }
            Self::Clamped { source, min, max } => Ok(mth::clamp_i32(source.sample(r)?, *min, *max)),
            Self::ClampedNormal {
                mean,
                deviation,
                min,
                max,
            } => {
                if mutant("clamped-normal-ignores-pending-gaussian") {
                    // mutant: forget the cached second half of the previous Marsaglia pair
                    r.gaussian_state().reset();
                }
                let v = mth::normal(r, *mean, *deviation);
                Ok(mth::clamp_f32(v, *min as f32, *max as f32) as i32)
            }
            Self::Trapezoid { min, max, plateau } => {
                if *plateau == 0 && *max == min.wrapping_neg() {
                    let bound = max.wrapping_add(1);
                    let a = next_bounded(r, bound)?;
                    let b = next_bounded(r, bound)?;
                    return Ok(a.wrapping_sub(b));
                }
                let d = max.wrapping_sub(*min);
                if *plateau == d && !mutant("trapezoid-plateau") {
                    return between_inclusive(r, *min, *max);
                }
                let x = d.wrapping_sub(*plateau) / 2;
                let y = d.wrapping_sub(x);
                let first = min.wrapping_add(between_inclusive(r, 0, y)?);
                Ok(first.wrapping_add(between_inclusive(r, 0, x)?))
            }
            Self::WeightedList { entries, total } => {
                let index = next_bounded(r, *total)?;
                pick_weighted(entries, index)?.sample(r)
            }
        }
    }
}

fn weighted_entries<T>(c: &Cfg<'_>, mut compile: impl FnMut(&Value) -> Res<T>) -> Res<Vec<(T, i32)>> {
    let list = match c.req("distribution")? {
        Value::List(l) if !l.is_empty() => l,
        _ => {
            return Err(ExecError::Config(format!(
                "{}: distribution must be a non-empty list",
                c.what()
            )))
        }
    };
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let e = cfg(item, "weighted entry")?;
        let weight = e.i32("weight")?;
        if weight < 0 {
            return Err(ExecError::Config("weight should be >= 0".into()));
        }
        out.push((compile(e.req("data")?)?, weight));
    }
    Ok(out)
}

fn total_weight<T>(entries: &[(T, i32)]) -> Res<i32> {
    let mut total = 0i32;
    for (_, w) in entries {
        total = total
            .checked_add(*w)
            .ok_or_else(|| ExecError::Bound("weighted list total weight overflows".into()))?;
    }
    if total == 0 {
        return Err(ExecError::Config("weighted list has no elements".into()));
    }
    Ok(total)
}

/// `WeightedList.Compact.get(index)`: subtract weights in list order until negative.
fn pick_weighted<T>(entries: &[(T, i32)], mut index: i32) -> Res<&T> {
    for (value, weight) in entries {
        index -= *weight;
        if index < 0 {
            return Ok(value);
        }
    }
    Err(ExecError::Bound("weighted list index beyond total".into()))
}

// ---------------------------------------------------------------------------------------------------------------
// FloatProvider (used by feature configurations such as the dripstone cluster)
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum FloatProv {
    Constant(f32),
    Uniform {
        min: f32,
        max: f32,
    },
    ClampedNormal {
        mean: f32,
        deviation: f32,
        min: f32,
        max: f32,
    },
    Trapezoid {
        min: f32,
        max: f32,
        plateau: f32,
    },
}

impl FloatProv {
    /// `FloatProviders.CODEC`: a bare float is a constant, a map dispatches on `type`.
    /// (`multiplied_floats` and `sampled` are outside the overworld closure and unsupported.)
    pub fn compile(value: &Value) -> Res<Self> {
        if let Value::F32(n) = value {
            return Ok(Self::Constant(*n));
        }
        let c = cfg(value, "float provider")?;
        match type_name(&c)? {
            "constant" => Ok(Self::Constant(c.f32("value")?)),
            "uniform" => {
                let (min, max) = (c.f32("min_inclusive")?, c.f32("max_exclusive")?);
                // vanilla: the exclusive maximum must be strictly above the minimum
                if max.partial_cmp(&min) != Some(core::cmp::Ordering::Greater) {
                    return Err(ExecError::Config("uniform float: max must be larger than min".into()));
                }
                Ok(Self::Uniform { min, max })
            }
            "clamped_normal" => {
                let (min, max) = (c.f32("min")?, c.f32("max")?);
                if max.partial_cmp(&min) == Some(core::cmp::Ordering::Less) || max.is_nan() || min.is_nan() {
                    return Err(ExecError::Config(
                        "clamped normal float: max must be at least min".into(),
                    ));
                }
                Ok(Self::ClampedNormal {
                    mean: c.f32("mean")?,
                    deviation: c.f32("deviation")?,
                    min,
                    max,
                })
            }
            "trapezoid" => {
                let (min, max, plateau) = (c.f32("min")?, c.f32("max")?, c.f32("plateau")?);
                if max < min || max.is_nan() || min.is_nan() || plateau.is_nan() || plateau > max - min {
                    return Err(ExecError::Config("trapezoid float: invalid range or plateau".into()));
                }
                Ok(Self::Trapezoid { min, max, plateau })
            }
            other => Err(ExecError::Unsupported(format!("float provider {other}"))),
        }
    }

    pub fn min_value(&self) -> f32 {
        match self {
            Self::Constant(v) => *v,
            Self::Uniform { min, .. } | Self::ClampedNormal { min, .. } | Self::Trapezoid { min, .. } => *min,
        }
    }

    pub fn max_value(&self) -> f32 {
        match self {
            Self::Constant(v) => *v,
            Self::Uniform { max, .. } | Self::ClampedNormal { max, .. } | Self::Trapezoid { max, .. } => *max,
        }
    }

    pub fn sample(&self, r: &mut impl BitRandom) -> f32 {
        match self {
            Self::Constant(v) => *v,
            Self::Uniform { min, max } => mth::random_between(r, *min, *max),
            Self::ClampedNormal {
                mean,
                deviation,
                min,
                max,
            } => mth::clamp_f32(mth::normal(r, *mean, *deviation), *min, *max),
            Self::Trapezoid { min, max, plateau } => {
                let d = max - min;
                let x = (d - plateau) / 2.0;
                let y = d - x;
                let first = min + r.next_float() * y;
                first + r.next_float() * x
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// VerticalAnchor and HeightProvider
// ---------------------------------------------------------------------------------------------------------------

/// `WorldGenerationContext`: the vertical frame anchors resolve against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenFrame {
    pub min_y: i32,
    pub height: i32,
    pub sea_level: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalAnchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
    RelativeToSeaLevel(i32),
}

impl VerticalAnchor {
    pub fn compile(value: &Value) -> Res<Self> {
        let c = cfg(value, "vertical anchor")?;
        let found: Vec<(&str, &Value)> = ["absolute", "above_bottom", "below_top", "relative_to_sea_level"]
            .into_iter()
            .filter_map(|k| c.get(k).map(|v| (k, v)))
            .collect();
        match found.as_slice() {
            [(key, Value::I32(n))] => Ok(match *key {
                "absolute" => Self::Absolute(*n),
                "above_bottom" => Self::AboveBottom(*n),
                "below_top" => Self::BelowTop(*n),
                _ => Self::RelativeToSeaLevel(*n),
            }),
            _ => Err(ExecError::Config("vertical anchor needs exactly one int field".into())),
        }
    }

    pub fn resolve(self, f: &GenFrame) -> i32 {
        match self {
            Self::Absolute(y) => y,
            Self::AboveBottom(o) => f.min_y.wrapping_add(o),
            Self::BelowTop(o) => f.height.wrapping_sub(1).wrapping_add(f.min_y).wrapping_sub(o),
            Self::RelativeToSeaLevel(o) => f.sea_level.wrapping_add(o),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HeightProv {
    Constant(VerticalAnchor),
    Uniform {
        min: VerticalAnchor,
        max: VerticalAnchor,
    },
    Trapezoid {
        min: VerticalAnchor,
        max: VerticalAnchor,
        plateau: i32,
    },
    BiasedToBottom {
        min: VerticalAnchor,
        max: VerticalAnchor,
        inner: i32,
    },
    VeryBiasedToBottom {
        min: VerticalAnchor,
        max: VerticalAnchor,
        inner: i32,
    },
    WeightedList {
        entries: Vec<(HeightProv, i32)>,
        total: i32,
    },
}

impl HeightProv {
    /// `HeightProvider.CODEC`: a bare anchor is a constant height, a map with `type` dispatches.
    pub fn compile(value: &Value) -> Res<Self> {
        Self::compile_depth(value, 0)
    }

    fn compile_depth(value: &Value, depth: usize) -> Res<Self> {
        depth_check(depth)?;
        let c = cfg(value, "height provider")?;
        if !c.has("type") {
            return Ok(Self::Constant(VerticalAnchor::compile(value)?));
        }
        let anchors = |c: &Cfg<'_>| -> Res<(VerticalAnchor, VerticalAnchor)> {
            Ok((
                VerticalAnchor::compile(c.req("min_inclusive")?)?,
                VerticalAnchor::compile(c.req("max_inclusive")?)?,
            ))
        };
        let inner = |c: &Cfg<'_>| -> Res<i32> {
            let inner = c.i32_or("inner", 1)?;
            if inner < 1 {
                return Err(ExecError::Config("height provider inner must be >= 1".into()));
            }
            Ok(inner)
        };
        match type_name(&c)? {
            "constant" => Ok(Self::Constant(VerticalAnchor::compile(c.req("value")?)?)),
            "uniform" => {
                let (min, max) = anchors(&c)?;
                Ok(Self::Uniform { min, max })
            }
            "trapezoid" => {
                let (min, max) = anchors(&c)?;
                Ok(Self::Trapezoid {
                    min,
                    max,
                    plateau: c.i32_or("plateau", 0)?,
                })
            }
            "biased_to_bottom" => {
                let (min, max) = anchors(&c)?;
                Ok(Self::BiasedToBottom {
                    min,
                    max,
                    inner: inner(&c)?,
                })
            }
            "very_biased_to_bottom" => {
                let (min, max) = anchors(&c)?;
                Ok(Self::VeryBiasedToBottom {
                    min,
                    max,
                    inner: inner(&c)?,
                })
            }
            "weighted_list" => {
                let entries = weighted_entries(&c, |v| Self::compile_depth(v, depth + 1))?;
                let total = total_weight(&entries)?;
                Ok(Self::WeightedList { entries, total })
            }
            other => Err(ExecError::Unsupported(format!("height provider {other}"))),
        }
    }

    pub fn sample(&self, r: &mut impl BitRandom, f: &GenFrame) -> Res<i32> {
        match self {
            Self::Constant(a) => Ok(a.resolve(f)),
            Self::Uniform { min, max } => {
                let (lo, hi) = (min.resolve(f), max.resolve(f));
                if hi < lo {
                    // vanilla warns and returns the minimum without a draw
                    return Ok(lo);
                }
                between_inclusive(r, lo, hi)
            }
            Self::Trapezoid { min, max, plateau } => {
                let (lo, hi) = (min.resolve(f), max.resolve(f));
                if hi < lo {
                    return Ok(lo);
                }
                let d = hi.wrapping_sub(lo);
                if *plateau >= d.wrapping_add(i32::from(mutant("audit-height-trapezoid-plateau-gt"))) {
                    return between_inclusive(r, lo, hi);
                }
                let x = d.wrapping_sub(*plateau) / 2;
                let y = d.wrapping_sub(x);
                let first = lo.wrapping_add(between_inclusive(r, 0, y)?);
                Ok(first.wrapping_add(between_inclusive(r, 0, x)?))
            }
            Self::BiasedToBottom { min, max, inner } => {
                let (lo, hi) = (min.resolve(f), max.resolve(f));
                let span = hi.wrapping_sub(lo).wrapping_sub(*inner).wrapping_add(1);
                if span <= 0 {
                    return Ok(lo);
                }
                let a = next_bounded(r, span)?;
                Ok(next_bounded(r, a.wrapping_add(*inner))?.wrapping_add(lo))
            }
            Self::VeryBiasedToBottom { min, max, inner } => {
                let (lo, hi) = (min.resolve(f), max.resolve(f));
                let span = hi.wrapping_sub(lo).wrapping_sub(*inner).wrapping_add(1);
                if span <= 0 {
                    return Ok(lo);
                }
                let a = next_int_or_min(r, lo.wrapping_add(*inner), hi)?;
                let b = next_int_or_min(r, lo, a.wrapping_sub(1))?;
                next_int_or_min(r, lo, b.wrapping_sub(1).wrapping_add(*inner))
            }
            Self::WeightedList { entries, total } => {
                let index = next_bounded(r, *total)?;
                pick_weighted(entries, index)?.sample(r, f)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::random::WorldgenRandom;
    use gaius_noise::random::RandomKind;

    fn rng(seed: i64) -> WorldgenRandom {
        WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed)
    }

    fn map(fields: &[(&str, Value)]) -> Value {
        let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        f.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Map(f)
    }
    fn s(v: &str) -> Value {
        Value::Str(v.to_owned())
    }

    #[test]
    fn bare_int_is_constant_and_draws_nothing() {
        let p = IntProv::compile(&Value::I32(7)).unwrap();
        let mut r = rng(1);
        assert_eq!(p.sample(&mut r).unwrap(), 7);
        assert_eq!(r.count(), 0);
    }

    #[test]
    fn uniform_draws_even_for_equal_bounds() {
        let p = IntProv::Uniform { min: 5, max: 5 };
        let mut r = rng(2);
        assert_eq!(p.sample(&mut r).unwrap(), 5);
        assert_eq!(r.count(), 1, "UniformInt.sample is nextInt(1) + min, one draw");
    }

    #[test]
    fn invalid_configs_are_errors_not_panics() {
        let bad = [
            map(&[
                ("type", s("minecraft:uniform")),
                ("min_inclusive", Value::I32(3)),
                ("max_inclusive", Value::I32(2)),
            ]),
            map(&[
                ("type", s("minecraft:trapezoid")),
                ("min", Value::I32(0)),
                ("max", Value::I32(4)),
                ("plateau", Value::I32(5)),
            ]),
            map(&[
                ("type", s("minecraft:weighted_list")),
                ("distribution", Value::List(vec![])),
            ]),
            map(&[("type", s("minecraft:mystery"))]),
        ];
        for v in &bad {
            assert!(IntProv::compile(v).is_err(), "{v:?}");
        }
        // a sample whose bound overflows to <= 0 must be an error
        let p = IntProv::Uniform {
            min: i32::MIN,
            max: i32::MAX,
        };
        assert!(matches!(p.sample(&mut rng(3)), Err(ExecError::Bound(_))));
        let p = IntProv::Trapezoid {
            min: -3,
            max: i32::MAX,
            plateau: 0,
        };
        let mut r = rng(4);
        for _ in 0..8 {
            let _ = p.sample(&mut r); // never panics
        }
    }

    #[test]
    fn range_check_matches_codec_bounds() {
        let v = map(&[
            ("type", s("minecraft:uniform")),
            ("min_inclusive", Value::I32(0)),
            ("max_inclusive", Value::I32(5000)),
        ]);
        assert!(IntProv::compile_in_range(&v, 0, 4096).is_err());
        assert!(IntProv::compile_in_range(&Value::I32(9), 0, 4096).is_ok());
        assert!(IntProv::compile_in_range(&Value::I32(-1), 0, 4096).is_err());
    }

    #[test]
    fn anchors_resolve_against_the_generation_frame() {
        let f = GenFrame {
            min_y: -64,
            height: 384,
            sea_level: 63,
        };
        assert_eq!(VerticalAnchor::Absolute(10).resolve(&f), 10);
        assert_eq!(VerticalAnchor::AboveBottom(8).resolve(&f), -56);
        assert_eq!(VerticalAnchor::BelowTop(8).resolve(&f), 311);
        assert_eq!(VerticalAnchor::RelativeToSeaLevel(-3).resolve(&f), 60);
    }

    #[test]
    fn height_uniform_draws_when_min_equals_max_and_not_when_empty() {
        let f = GenFrame {
            min_y: -64,
            height: 384,
            sea_level: 63,
        };
        let p = HeightProv::Uniform {
            min: VerticalAnchor::Absolute(5),
            max: VerticalAnchor::Absolute(5),
        };
        let mut r = rng(5);
        assert_eq!(p.sample(&mut r, &f).unwrap(), 5);
        assert_eq!(r.count(), 1);
        let p = HeightProv::Uniform {
            min: VerticalAnchor::Absolute(9),
            max: VerticalAnchor::Absolute(5),
        };
        let mut r = rng(5);
        assert_eq!(p.sample(&mut r, &f).unwrap(), 9);
        assert_eq!(r.count(), 0);
    }

    #[test]
    fn bare_anchor_height_provider_is_constant() {
        let v = map(&[("above_bottom", Value::I32(4))]);
        assert_eq!(
            HeightProv::compile(&v).unwrap(),
            HeightProv::Constant(VerticalAnchor::AboveBottom(4))
        );
    }

    #[test]
    fn float_providers_follow_the_bytecode_draw_order() {
        let mut replica = rng(21);
        let (a, b) = (replica.next_float(), replica.next_float());
        // trapezoid: min + nextFloat * y + nextFloat * x with x = (d - plateau) / 2 and y = d - x
        let p = FloatProv::Trapezoid {
            min: 1.0,
            max: 5.0,
            plateau: 2.0,
        };
        let (x, y) = ((4.0f32 - 2.0) / 2.0, 4.0f32 - (4.0f32 - 2.0) / 2.0);
        assert_eq!(p.sample(&mut rng(21)), 1.0 + a * y + b * x);
        let p = FloatProv::Uniform { min: 0.5, max: 2.5 };
        assert_eq!(p.sample(&mut rng(21)), 0.5 + a * (2.5 - 0.5));
        let p = FloatProv::ClampedNormal {
            mean: 0.0,
            deviation: 1.0,
            min: -0.25,
            max: 0.25,
        };
        let mut r = rng(22);
        let v = p.sample(&mut r);
        assert!((-0.25..=0.25).contains(&v));
        let draws = r.count();
        let _ = p.sample(&mut r);
        assert_eq!(r.count(), draws, "second sample uses the pending gaussian");
        // compile: bare float, validation
        assert_eq!(FloatProv::compile(&Value::F32(0.5)).unwrap(), FloatProv::Constant(0.5));
        let bad = map(&[
            ("type", s("minecraft:uniform")),
            ("min_inclusive", Value::F32(1.0)),
            ("max_exclusive", Value::F32(1.0)),
        ]);
        assert!(FloatProv::compile(&bad).is_err());
        let bad = map(&[
            ("type", s("minecraft:trapezoid")),
            ("min", Value::F32(0.0)),
            ("max", Value::F32(1.0)),
            ("plateau", Value::F32(2.0)),
        ]);
        assert!(FloatProv::compile(&bad).is_err());
    }
}
