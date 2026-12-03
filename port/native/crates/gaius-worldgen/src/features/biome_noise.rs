//! mirror-of: net.minecraft.world.level.biome.Biome
//! Biome's three seeded static noises, using the existing float-noise kernels.

use gaius_noise::synth32::{LayerNoise, NoiseStack, SimplexNoise};
use gaius_noise::{RandomKind, RandomSource};
use std::sync::OnceLock;

struct BiomeNoises {
    temperature: SimplexNoise,
    frozen: NoiseStack,
    information: SimplexNoise,
}

fn noises() -> &'static BiomeNoises {
    static NOISES: OnceLock<BiomeNoises> = OnceLock::new();
    NOISES.get_or_init(|| {
        let temperature = SimplexNoise::with_zero_offsets(&mut RandomSource::new(RandomKind::Legacy, 1234), true);
        let mut random = RandomSource::new(RandomKind::Legacy, 3456);
        let first = SimplexNoise::with_zero_offsets(&mut random, true);
        let second = SimplexNoise::with_zero_offsets(&mut random, true);
        let third = SimplexNoise::with_zero_offsets(&mut random, true);
        let frozen = NoiseStack::builder()
            .add(LayerNoise::Simplex(first), 1.0, 0.14285715)
            .add(LayerNoise::Simplex(second), 0.5, 0.2857143)
            .add(LayerNoise::Simplex(third), 0.25, 0.5714286)
            .build();
        let information = SimplexNoise::with_zero_offsets(&mut RandomSource::new(RandomKind::Legacy, 2345), true);
        BiomeNoises {
            temperature,
            frozen,
            information,
        }
    })
}

pub fn temperature(x: f64, z: f64) -> f32 {
    noises().temperature.get_2d(x, z)
}
pub fn frozen(x: f64, z: f64) -> f32 {
    noises().frozen.get_2d(x, z)
}
pub fn information(x: f64, z: f64) -> f32 {
    noises().information.get_2d(x, z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_static_noises_are_repeatable_and_finite() {
        for (x, z) in [(-1_000.5, 64.25), (-0.0, 0.0), (12345.0, -67890.0)] {
            let values = [temperature(x, z), frozen(x, z), information(x, z)];
            assert!(values.iter().all(|value| value.is_finite()));
            assert_eq!(values[0].to_bits(), temperature(x, z).to_bits());
            assert_eq!(values[1].to_bits(), frozen(x, z).to_bits());
            assert_eq!(values[2].to_bits(), information(x, z).to_bits());
        }
    }
}
