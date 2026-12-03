//! mirror-of: net.minecraft.util.Mth

use crate::features::hostmath::Math;
use crate::features::random::{mutant, BitRandom};
use std::sync::OnceLock;

pub use gaius_noise::mth::float::{
    clamped_lerp as clamped_lerp_f32, inverse_lerp as inverse_lerp_f32, lerp as lerp_f32, map as map_f32,
    smoothstep as smoothstep_f32,
};
pub use gaius_noise::mth::{get_seed, inverse_lerp, lerp as lerp_f64, lerp2, lerp3, map, square, FloorMode};

const SIN_SCALE: f64 = 10_430.378_350_470_453f64;
const COS_OFFSET: f64 = 16_384.0f64;
static SIN_TABLE: OnceLock<Vec<f32>> = OnceLock::new();

/// The lazily initialized 65,536-entry table, built through the selected math facade.
pub fn sin_table() -> &'static [f32] {
    SIN_TABLE.get_or_init(|| {
        (0..65_536)
            .map(|index| {
                let angle = index as f64 / SIN_SCALE;
                Math::sin(angle) as f32
            })
            .collect()
    })
}

#[inline]
pub fn sin(value: f64) -> f32 {
    let angle = if mutant("sin-as-f32") {
        value as f32 as f64
    } else {
        value
    };
    let index = (angle * SIN_SCALE) as i64 as u64 & 65_535;
    sin_table()[index as usize]
}

#[inline]
pub fn cos(value: f64) -> f32 {
    let angle = if mutant("sin-as-f32") {
        value as f32 as f64
    } else {
        value
    };
    let index = (angle * SIN_SCALE + COS_OFFSET) as i64 as u64 & 65_535;
    sin_table()[index as usize]
}

#[inline]
pub fn sin_f32(value: f32) -> f32 {
    sin(value as f64)
}
#[inline]
pub fn cos_f32(value: f32) -> f32 {
    cos(value as f64)
}

#[inline]
pub fn sqrt(value: f32) -> f32 {
    (Math::sqrt(value as f64)) as f32
}

#[inline]
pub fn inv_sqrt(value: f64) -> f64 {
    1.0 / Math::sqrt(value)
}

#[inline]
pub fn inv_sqrt_f32(value: f32) -> f32 {
    1.0f32 / (Math::sqrt(value as f64) as f32)
}

#[inline]
pub fn square_f32(value: f32) -> f32 {
    value * value
}

#[inline]
pub fn square_i32(value: i32) -> i32 {
    value.wrapping_mul(value)
}

#[inline]
pub fn floor(value: f64) -> i32 {
    value.floor() as i32
}

#[inline]
pub fn floor_f32(value: f32) -> i32 {
    value.floor() as i32
}

#[inline]
pub fn ceil(value: f64) -> i32 {
    value.ceil() as i32
}

#[inline]
pub fn ceil_f32(value: f32) -> i32 {
    value.ceil() as i32
}

#[inline]
pub fn lfloor(value: f64) -> i64 {
    value.floor() as i64
}

#[inline]
pub fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else {
        crate::java::min_f64(value, max)
    }
}

#[inline]
pub fn clamp_i32(value: i32, min: i32, max: i32) -> i32 {
    value.max(min).min(max)
}

#[inline]
pub fn clamp_i64(value: i64, min: i64, max: i64) -> i64 {
    value.max(min).min(max)
}

#[inline]
pub fn clamp_f32(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else {
        crate::java::min_f32(value, max)
    }
}

#[inline]
pub fn lerp(delta: f64, start: f64, end: f64) -> f64 {
    start + delta * (end - start)
}

#[inline]
pub fn frac(value: f64) -> f64 {
    value - lfloor(value) as f64
}

#[inline]
pub fn frac_f32(value: f32) -> f32 {
    value - floor_f32(value) as f32
}

#[inline]
pub fn abs_i32(value: i32) -> i32 {
    value.wrapping_abs()
}

#[inline]
pub fn abs_i64(value: i64) -> i64 {
    value.wrapping_abs()
}

#[inline]
pub fn abs_f32(value: f32) -> f32 {
    value.abs()
}

#[inline]
pub fn abs_f64(value: f64) -> f64 {
    value.abs()
}

#[inline]
pub fn next_int(random: &mut impl BitRandom, min: i32, max_inclusive: i32) -> i32 {
    if min >= max_inclusive {
        min
    } else {
        let bound = max_inclusive.wrapping_sub(min).wrapping_add(1);
        random.next_int_bound(bound).wrapping_add(min)
    }
}

#[inline]
pub fn random_between_inclusive(random: &mut impl BitRandom, min: i32, max_inclusive: i32) -> i32 {
    random.next_int_between_inclusive(min, max_inclusive)
}

#[inline]
pub fn random_between(random: &mut impl BitRandom, min: f32, max: f32) -> f32 {
    min + random.next_float() * (max - min)
}

#[inline]
pub fn normal_f64(random: &mut impl BitRandom, mean: f64, deviation: f64) -> f64 {
    mean + deviation * random.next_gaussian()
}

#[inline]
pub fn normal(random: &mut impl BitRandom, mean: f32, deviation: f32) -> f32 {
    mean + random.next_gaussian() as f32 * deviation
}

#[inline]
pub fn normal_f32(random: &mut impl BitRandom, mean: f32, deviation: f32) -> f32 {
    normal(random, mean, deviation)
}

#[inline]
pub fn clamped_lerp(delta: f64, min: f64, max: f64) -> f64 {
    if delta < 0.0 {
        min
    } else if delta > 1.0 {
        max
    } else {
        lerp(delta, min, max)
    }
}

#[inline]
pub fn clamped_map(value: f64, from_min: f64, from_max: f64, to_min: f64, to_max: f64) -> f64 {
    clamped_lerp((value - from_min) / (from_max - from_min), to_min, to_max)
}

#[inline]
pub fn clamped_map_f32(value: f32, from_min: f32, from_max: f32, to_min: f32, to_max: f32) -> f32 {
    let factor = (value - from_min) / (from_max - from_min);
    if factor < 0.0 {
        to_min
    } else if factor > 1.0 {
        to_max
    } else {
        lerp_f32(factor, to_min, to_max)
    }
}

#[inline]
pub fn wrap_degrees(mut degrees: f32) -> f32 {
    degrees %= 360.0;
    if degrees >= 180.0 {
        degrees -= 360.0;
    }
    if degrees < -180.0 {
        degrees += 360.0;
    }
    degrees
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::random::LegacyRandomSource;

    #[test]
    fn sin_cos_table_and_index_wrapping() {
        assert_eq!(sin_table().len(), 65_536);
        assert_eq!(sin(0.0).to_bits(), 0.0f32.to_bits());
        assert_eq!(cos(0.0), 1.0);
        assert_eq!(sin(f64::NAN).to_bits(), sin(0.0).to_bits());
        assert_eq!(sin(-0.0).to_bits(), sin(0.0).to_bits());
        assert_eq!(cos(1.0e30).to_bits(), cos(1.0e30).to_bits());
    }

    #[test]
    fn java_cast_edges_and_wrap() {
        assert_eq!(floor(f64::NAN), 0);
        assert_eq!(floor(f64::NEG_INFINITY), i32::MIN);
        assert_eq!(floor(3.5), 3);
        assert_eq!(ceil_f32(f32::INFINITY), i32::MAX);
        assert_eq!(lfloor(f64::NEG_INFINITY), i64::MIN);
        assert_eq!(abs_i32(i32::MIN), i32::MIN);
        assert_eq!(wrap_degrees(540.0), -180.0);
    }

    #[test]
    fn frac_uses_saturating_java_floor_conversions() {
        assert_eq!(frac(f64::INFINITY), f64::INFINITY);
        assert_eq!(frac(f64::NEG_INFINITY), f64::NEG_INFINITY);
        assert_eq!(frac(f64::MAX), f64::MAX - i64::MAX as f64);
        assert_eq!(frac_f32(f32::INFINITY), f32::INFINITY);
        assert_eq!(frac_f32(f32::NEG_INFINITY), f32::NEG_INFINITY);
        assert_eq!(frac_f32(f32::MAX), f32::MAX - i32::MAX as f32);
    }

    #[test]
    fn random_helpers_consume_java_defaults() {
        let mut random = LegacyRandomSource::new(42);
        assert_eq!(next_int(&mut random, -5, 5), 2);
        let mut expected_random = LegacyRandomSource::new(42);
        let mut inclusive_random = LegacyRandomSource::new(42);
        let expected = next_int(&mut expected_random, -5, 5);
        let inclusive = random_between_inclusive(&mut inclusive_random, -5, 5);
        assert_eq!(inclusive, expected);
        let value = random_between(&mut random, -2.0, 3.0);
        assert!((-2.0..3.0).contains(&value));
        assert!(normal(&mut random, 0.0, 1.0).is_finite());
        assert!(normal_f32(&mut random, 0.0, 1.0).is_finite());
    }

    #[test]
    fn next_int_returns_min_without_drawing_for_degenerate_ranges() {
        let mut actual = LegacyRandomSource::new(42);
        let mut untouched = LegacyRandomSource::new(42);
        assert_eq!(next_int(&mut actual, 7, 7), 7);
        assert_eq!(next_int(&mut actual, 9, 3), 9);
        assert_eq!(actual.next_int(), untouched.next_int());
    }

    #[test]
    fn clamp_matches_java_overloads_for_nan_signed_zero_and_inverted_bounds() {
        assert_eq!(clamp_f64(1.0, f64::NAN, 2.0), 1.0);
        assert!(clamp_f64(f64::NAN, 0.0, 2.0).is_nan());
        assert_eq!(clamp_f64(0.0, -1.0, -0.0).to_bits(), (-0.0f64).to_bits());
        assert!(clamp_f32(f32::NAN, 0.0, 2.0).is_nan());
        assert_eq!(clamp_f32(3.0, 4.0, 2.0), 4.0);
        assert_eq!(clamp_f32(1.0, f32::NAN, 2.0), 1.0);
        assert_eq!(clamp_i32(3, 4, 2), 2);
        assert_eq!(clamp_i64(3, 4, 2), 2);
    }

    #[test]
    fn sin_uses_double_precision_index_arithmetic() {
        let value = 123.456_789_123_456_78f64;
        let index = (value * SIN_SCALE) as i64 as u64 & 65_535;
        assert_eq!(sin(value).to_bits(), sin_table()[index as usize].to_bits());
    }

    #[test]
    fn scanned_math_square_and_inverse_sqrt_overloads_are_available() {
        assert_eq!(square_i32(i32::MIN), 0);
        assert_eq!(square_f32(-3.0), 9.0);
        assert_eq!(inv_sqrt(4.0).to_bits(), 0.5f64.to_bits());
        assert_eq!(inv_sqrt_f32(4.0).to_bits(), 0.5f32.to_bits());
    }
}
