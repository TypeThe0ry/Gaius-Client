//! mirror-of: net.minecraft.world.level.levelgen.WorldgenRandom
//! mirror-of: net.minecraft.world.level.levelgen.LegacyRandomSource
//! mirror-of: net.minecraft.world.level.levelgen.XoroshiroRandomSource
//! mirror-of: net.minecraft.world.level.levelgen.BitRandomSource
//! mirror-of: net.minecraft.util.Mth

use crate::features::hostmath::Math;
use gaius_noise::random::{LegacyRandom, PositionalRandomFactory, RandomKind, RandomSource, XoroshiroRandom};
use std::mem;

const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

/// Test-only named semantic switches. Production builds compile every switch away.
#[inline]
pub fn mutant(name: &str) -> bool {
    #[cfg(feature = "mutate")]
    {
        // read once per process: the hooks sit in inner loops and a mutation run fixes the selected mutant at start
        static SELECTED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        SELECTED
            .get_or_init(|| std::env::var("GAIUS_FEATURES_MUTANT").ok())
            .as_deref()
            == Some(name)
    }
    #[cfg(not(feature = "mutate"))]
    {
        let _ = name;
        false
    }
}

/// Java's `BitRandomSource` defaults over a source that only provides `next(bits)`.
pub trait BitRandom {
    fn next_bits_raw(&mut self, bits: u32) -> i32;

    /// Number of `next(bits)` draws recorded so far by a tracing source (0 for sources that do not count). The write
    /// stage uses it to place block writes between the draws of a trace.
    fn draw_count(&self) -> u64 {
        0
    }
    fn gaussian_state(&mut self) -> &mut MarsagliaPolarGaussian;

    #[inline]
    fn next_bits(&mut self, bits: u32) -> i32 {
        self.next_bits_raw(bits)
    }

    #[inline]
    fn next_int(&mut self) -> i32 {
        self.next_bits(32)
    }

    fn next_int_bound(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let mask = bound - 1;
        if bound & mask == 0 {
            return ((bound as i64).wrapping_mul(self.next_bits(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next_bits(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(mask) >= 0 {
                return value;
            }
        }
    }

    #[inline]
    fn next_int_range(&mut self, min: i32, max_exclusive: i32) -> i32 {
        assert!(min < max_exclusive, "origin must be less than bound");
        let width = max_exclusive.wrapping_sub(min);
        if width > 0 {
            return self.next_int_bound(width).wrapping_add(min);
        }
        loop {
            let value = self.next_int();
            if value >= min && value < max_exclusive {
                return value;
            }
        }
    }

    #[inline]
    fn next_int_between_inclusive(&mut self, min: i32, max: i32) -> i32 {
        min.wrapping_add(self.next_int_bound(max.wrapping_sub(min).wrapping_add(1)))
    }

    #[inline]
    fn next_long(&mut self) -> i64 {
        ((self.next_bits(32) as i64) << 32).wrapping_add(self.next_bits(32) as i64)
    }

    #[inline]
    fn next_boolean(&mut self) -> bool {
        self.next_bits(1) != 0
    }

    #[inline]
    fn next_float(&mut self) -> f32 {
        self.next_bits(24) as f32 * 5.9604645E-8f32
    }

    #[inline]
    fn next_double(&mut self) -> f64 {
        let high = self.next_bits(26) as i64;
        let low = self.next_bits(27) as i64;
        (((high << 27) + low) as f64) * 1.1102230246251565E-16
    }

    #[inline]
    fn triangle(&mut self, mean: f64, deviation: f64) -> f64 {
        mean + deviation * (self.next_double() - self.next_double())
    }

    fn next_gaussian(&mut self) -> f64 {
        let mut gaussian = mem::take(self.gaussian_state());
        let value = gaussian.next(|| self.next_double());
        *self.gaussian_state() = gaussian;
        value
    }

    fn consume_count(&mut self, count: i32) {
        for _ in 0..count {
            self.next_int();
        }
    }
}

/// Cached second half of the Marsaglia polar sample pair.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarsagliaPolarGaussian {
    next: Option<f64>,
}

impl MarsagliaPolarGaussian {
    pub fn reset(&mut self) {
        self.next = None;
    }

    pub fn has_pending(&self) -> bool {
        self.next.is_some()
    }

    fn next(&mut self, mut next_double: impl FnMut() -> f64) -> f64 {
        if let Some(value) = self.next.take() {
            return value;
        }
        loop {
            let x = 2.0 * next_double() - 1.0;
            let y = 2.0 * next_double() - 1.0;
            let radius = x * x + y * y;
            if radius >= 1.0 || radius == 0.0 {
                continue;
            }
            let scale = Math::sqrt(-2.0 * Math::log(radius) / radius);
            self.next = Some(y * scale);
            return x * scale;
        }
    }
}

/// `WorldgenRandom` counts `next(bits)` calls while drawing from either delegate.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldgenRandom {
    delegate: RandomSource,
    count: i32,
    gaussian: MarsagliaPolarGaussian,
}

impl WorldgenRandom {
    pub fn new(delegate: RandomSource) -> Self {
        Self {
            delegate,
            count: 0,
            gaussian: MarsagliaPolarGaussian::default(),
        }
    }

    pub fn with_kind(kind: RandomKind, seed: i64) -> Self {
        Self::new(RandomSource::new(kind, seed))
    }

    /// The wrapped source is reseeded, but the cached Gaussian survives just as it does in Java.
    pub fn set_seed(&mut self, seed: i64) {
        self.delegate.set_seed(seed);
        if mutant("gaussian-reset-on-set-seed") {
            self.gaussian.reset();
        }
    }

    pub fn count(&self) -> i32 {
        self.count
    }

    pub fn delegate_kind(&self) -> RandomKind {
        self.delegate.kind()
    }

    pub fn set_decoration_seed(&mut self, seed: i64, x: i32, z: i32) -> i64 {
        set_decoration_seed(self, seed, x, z)
    }

    pub fn set_feature_seed(&mut self, decoration_seed: i64, index: i32, step: i32) -> i64 {
        set_feature_seed(self, decoration_seed, index, step)
    }

    pub fn set_large_feature_seed(&mut self, seed: i64, x: i32, z: i32) -> i64 {
        set_large_feature_seed(self, seed, x, z)
    }

    pub fn set_large_feature_with_salt(&mut self, seed: i64, x: i32, z: i32, salt: i32) -> i64 {
        set_large_feature_with_salt(self, seed, x, z, salt)
    }

    pub fn fork(&mut self) -> RandomSource {
        self.delegate.fork()
    }

    pub fn fork_positional(&mut self) -> PositionalRandomFactory {
        self.delegate.fork_positional()
    }
}

impl BitRandom for WorldgenRandom {
    fn next_bits_raw(&mut self, bits: u32) -> i32 {
        if !mutant("count-not-incremented") {
            self.count = self.count.wrapping_add(1);
        }
        match &mut self.delegate {
            RandomSource::Legacy(rng) => rng.next(bits),
            RandomSource::Xoroshiro(rng) => {
                let shift = 64 - bits - u32::from(mutant("next-bits-shift"));
                ((rng.next_long() as u64) >> shift) as i32
            }
        }
    }

    fn next_int_bound(&mut self, bound: i32) -> i32 {
        if mutant("legacy-derivation-over-xoroshiro") {
            if let RandomSource::Xoroshiro(rng) = &mut self.delegate {
                return rng.next_int_bound(bound);
            }
        }
        <Self as BitRandomDefaultBound>::next_int_bound_default(self, bound)
    }

    fn gaussian_state(&mut self) -> &mut MarsagliaPolarGaussian {
        &mut self.gaussian
    }
}

trait BitRandomDefaultBound: BitRandom {
    fn next_int_bound_default(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let mask = bound - 1;
        if bound & mask == 0 {
            return ((bound as i64).wrapping_mul(self.next_bits(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next_bits(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(mask) >= 0 {
                return value;
            }
        }
    }
}

impl<T: BitRandom> BitRandomDefaultBound for T {}

/// A standalone source whose seed reset also clears its Gaussian cache.
#[derive(Clone, Debug, PartialEq)]
pub struct LegacyRandomSource {
    source: LegacyRandom,
    gaussian: MarsagliaPolarGaussian,
}

impl LegacyRandomSource {
    pub fn new(seed: i64) -> Self {
        Self {
            source: LegacyRandom::new(seed),
            gaussian: MarsagliaPolarGaussian::default(),
        }
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.source.set_seed(seed);
        self.gaussian.reset();
    }

    pub fn fork(&mut self) -> RandomSource {
        RandomSource::new(RandomKind::Legacy, self.next_long())
    }

    pub fn fork_positional(&mut self) -> PositionalRandomFactory {
        PositionalRandomFactory::Legacy { seed: self.next_long() }
    }
}

impl BitRandom for LegacyRandomSource {
    fn next_bits_raw(&mut self, bits: u32) -> i32 {
        self.source.next(bits)
    }
    fn gaussian_state(&mut self) -> &mut MarsagliaPolarGaussian {
        &mut self.gaussian
    }
}

/// A standalone xoroshiro source whose primitive methods use xoroshiro's own algorithms.
#[derive(Clone, Debug, PartialEq)]
pub struct XoroshiroRandomSource {
    source: XoroshiroRandom,
    gaussian: MarsagliaPolarGaussian,
}

impl XoroshiroRandomSource {
    pub fn new(seed: i64) -> Self {
        Self {
            source: XoroshiroRandom::new(seed),
            gaussian: MarsagliaPolarGaussian::default(),
        }
    }

    /// A source continuing from the state of an existing xoroshiro generator (e.g. one made by a positional factory).
    pub fn from_source(source: XoroshiroRandom) -> Self {
        Self {
            source,
            gaussian: MarsagliaPolarGaussian::default(),
        }
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.source.set_seed(seed);
        self.gaussian.reset();
    }

    pub fn next_int_bound(&mut self, bound: i32) -> i32 {
        self.source.next_int_bound(bound)
    }
    pub fn next_double(&mut self) -> f64 {
        self.source.next_double()
    }
    pub fn next_float(&mut self) -> f32 {
        self.source.next_float()
    }
    pub fn next_boolean(&mut self) -> bool {
        self.source.next_boolean()
    }
    pub fn next_int(&mut self) -> i32 {
        self.source.next_int()
    }
    pub fn next_long(&mut self) -> i64 {
        self.source.next_long()
    }
    pub fn next_gaussian(&mut self) -> f64 {
        BitRandom::next_gaussian(self)
    }
    pub fn fork(&mut self) -> RandomSource {
        let lo = self.source.next_long();
        let hi = self.source.next_long();
        RandomSource::Xoroshiro(XoroshiroRandom::from_parts(lo, hi))
    }
    pub fn fork_positional(&mut self) -> PositionalRandomFactory {
        let lo = self.source.next_long();
        let hi = self.source.next_long();
        PositionalRandomFactory::Xoroshiro {
            seed_lo: lo,
            seed_hi: hi,
        }
    }
}

impl BitRandom for XoroshiroRandomSource {
    fn next_bits_raw(&mut self, bits: u32) -> i32 {
        ((self.source.next_long() as u64) >> (64 - bits)) as i32
    }
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        self.source.next_int_bound(bound)
    }
    fn next_long(&mut self) -> i64 {
        self.source.next_long()
    }
    fn next_double(&mut self) -> f64 {
        self.source.next_double()
    }
    fn next_float(&mut self) -> f32 {
        self.source.next_float()
    }
    fn next_boolean(&mut self) -> bool {
        self.source.next_boolean()
    }
    fn gaussian_state(&mut self) -> &mut MarsagliaPolarGaussian {
        &mut self.gaussian
    }
}

/// `WorldgenRandom.setDecorationSeed` and its two odd coordinate multipliers.
pub fn set_decoration_seed(random: &mut WorldgenRandom, seed: i64, x: i32, z: i32) -> i64 {
    random.set_seed(seed);
    let mut a = random.next_long();
    let b = random.next_long() | 1;
    if !mutant("decoration-seed-a-even") {
        a |= 1;
    }
    let result = (x as i64).wrapping_mul(a).wrapping_add((z as i64).wrapping_mul(b)) ^ seed;
    random.set_seed(result);
    result
}

/// `WorldgenRandom.setFeatureSeed` (`seed + index + 10000 * step`).
pub fn set_feature_seed(random: &mut WorldgenRandom, decoration_seed: i64, index: i32, step: i32) -> i64 {
    let (index, step) = if mutant("feature-seed-index-step-swapped") {
        (step, index)
    } else {
        (index, step)
    };
    let seed = decoration_seed
        .wrapping_add(index as i64)
        // The vanilla expression evaluates `10000 * step` as an i32 before
        // adding it to the long seed.
        .wrapping_add(step.wrapping_mul(10_000) as i64);
    random.set_seed(seed);
    seed
}

/// `WorldgenRandom.setLargeFeatureSeed`.
pub fn set_large_feature_seed(random: &mut WorldgenRandom, seed: i64, x: i32, z: i32) -> i64 {
    random.set_seed(seed);
    let a = random.next_long();
    let b = random.next_long();
    let result = (x as i64).wrapping_mul(a) ^ (z as i64).wrapping_mul(b) ^ seed;
    random.set_seed(result);
    result
}

/// `WorldgenRandom.setLargeFeatureWithSalt`.
pub fn set_large_feature_with_salt(random: &mut WorldgenRandom, seed: i64, x: i32, z: i32, salt: i32) -> i64 {
    let result = (x as i64)
        .wrapping_mul(341_873_128_712)
        .wrapping_add((z as i64).wrapping_mul(132_897_987_541))
        .wrapping_add(seed)
        .wrapping_add(salt as i64);
    random.set_seed(result);
    result
}

/// Chained RNG trace used by the feature differential tooling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RngTrace {
    pub draws: u64,
    pub hash: u64,
}

impl Default for RngTrace {
    fn default() -> Self {
        Self {
            draws: 0,
            hash: FNV_OFFSET,
        }
    }
}

impl RngTrace {
    pub fn record(&mut self, bits: u32, value: i32) {
        self.draws = self.draws.wrapping_add(1);
        let word = ((bits as u64) << 32) | value as u32 as u64;
        self.hash = (self.hash ^ word).wrapping_mul(FNV_PRIME);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic]
    fn overflow_checks_are_enabled_for_tests() {
        let left = std::hint::black_box(i32::MAX);
        let right = std::hint::black_box(1);
        let _ = left + right;
    }

    #[test]
    fn bit_random_defaults_match_java_util_random() {
        let mut rng = LegacyRandomSource::new(42);
        assert_eq!(rng.next_int(), -1_170_105_035);
        let mut rng = LegacyRandomSource::new(42);
        assert_eq!(rng.next_int_bound(10), 0);
        assert_eq!(rng.next_int_bound(10), 3);
        let mut rng = LegacyRandomSource::new(42);
        assert_eq!(rng.next_double().to_bits(), 0.7275636800328681f64.to_bits());
    }

    #[test]
    fn xoroshiro_worldgen_uses_bit_defaults() {
        let mut worldgen = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 42);
        let mut plain = XoroshiroRandomSource::new(42);
        let high = plain.next_bits(26) as i64;
        let low = plain.next_bits(27) as i64;
        let expected = (((high << 27) + low) as f64) * 1.1102230246251565E-16;
        assert_eq!(worldgen.next_double().to_bits(), expected.to_bits());
        assert_eq!(worldgen.count(), 2);

        let mut worldgen = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 42);
        let mut delegate = XoroshiroRandom::new(42);
        let first = ((delegate.next_long() as u64) >> 33) as i32;
        assert_eq!(worldgen.next_int_bound(101), first % 101);
    }

    #[test]
    fn gaussian_pending_value_survives_worldgen_seed_reset() {
        let mut worldgen = WorldgenRandom::with_kind(RandomKind::Legacy, 19);
        let mut continuous = worldgen.clone();
        let first = worldgen.next_gaussian();
        let _ = continuous.next_gaussian();
        assert!(worldgen.gaussian.has_pending());
        worldgen.set_seed(100);
        let stale = worldgen.next_gaussian();
        let expected_cached = continuous.next_gaussian();
        assert!(stale.is_finite());
        assert_ne!(first.to_bits(), stale.to_bits());
        assert_eq!(stale.to_bits(), expected_cached.to_bits());
        assert!(!worldgen.gaussian.has_pending());
    }

    #[test]
    fn feature_seed_and_rng_trace_are_stable() {
        let mut worldgen = WorldgenRandom::with_kind(RandomKind::Legacy, 0);
        assert_eq!(set_feature_seed(&mut worldgen, -9, 12, 3), 30_003);
        assert_eq!(worldgen.next_bits(5), LegacyRandom::new(30_003).next(5));
        let mut trace = RngTrace::default();
        trace.record(5, -1);
        assert_eq!(trace.draws, 1);
        assert_eq!(trace.hash, (FNV_OFFSET ^ 0x0000_0005_FFFF_FFFF).wrapping_mul(FNV_PRIME));
    }

    #[test]
    fn feature_seed_multiplies_step_as_wrapping_i32() {
        let mut worldgen = WorldgenRandom::with_kind(RandomKind::Legacy, 0);
        let expected = (i32::MAX.wrapping_mul(10_000) as i64).wrapping_add(7);
        assert_eq!(set_feature_seed(&mut worldgen, 7, 0, i32::MAX), expected);

        let expected = (i32::MIN.wrapping_mul(10_000) as i64).wrapping_sub(11);
        assert_eq!(set_feature_seed(&mut worldgen, -11, 0, i32::MIN), expected);
    }

    #[test]
    fn decoration_seed_forces_both_coordinate_multipliers_odd() {
        let seed = (0i64..1024)
            .find(|&seed| LegacyRandom::new(seed).next_long() & 1 == 0)
            .expect("the deterministic seed range contains an even first multiplier");
        let (x, z) = (1, 0);
        let mut reference = LegacyRandom::new(seed);
        let a = reference.next_long() | 1;
        let b = reference.next_long() | 1;
        let expected = (x as i64).wrapping_mul(a).wrapping_add((z as i64).wrapping_mul(b)) ^ seed;
        let mut worldgen = WorldgenRandom::with_kind(RandomKind::Legacy, 0);
        assert_eq!(set_decoration_seed(&mut worldgen, seed, x, z), expected);
    }

    #[test]
    fn worldgen_draw_count_wraps_like_a_java_int() {
        let mut random = WorldgenRandom::with_kind(RandomKind::Legacy, 3);
        random.count = i32::MAX;
        let _ = random.next_int();
        assert_eq!(random.count(), i32::MIN);
    }
}
