//! Test support of the write stage: a scripted random source and a full parser of `FDF1` frames.

use std::collections::VecDeque;

use super::env::ExecEnv;
use super::world::SnapshotWorld;
use crate::features::random::{BitRandom, MarsagliaPolarGaussian};

/// A random source that answers `next(bits)` from a script (raw values as the bit source would return them).
pub struct ScriptedRandom {
    values: VecDeque<i32>,
    pub draws: u64,
    gaussian: MarsagliaPolarGaussian,
}

impl ScriptedRandom {
    pub fn new(values: &[i32]) -> Self {
        Self {
            values: values.iter().copied().collect(),
            draws: 0,
            gaussian: MarsagliaPolarGaussian::default(),
        }
    }

    pub fn remaining(&self) -> usize {
        self.values.len()
    }
}

/// The raw 24-bit value whose `nextFloat()` is `numerator / 2^24`.
pub const fn raw_float(numerator: i32) -> i32 {
    numerator
}

impl BitRandom for ScriptedRandom {
    fn next_bits_raw(&mut self, _bits: u32) -> i32 {
        self.draws += 1;
        self.values.pop_front().expect("scripted random exhausted")
    }

    fn gaussian_state(&mut self) -> &mut MarsagliaPolarGaussian {
        &mut self.gaussian
    }

    fn draw_count(&self) -> u64 {
        self.draws
    }
}

pub use super::diff::{ParsedChunk, ParsedDiff, ParsedSection};

/// Parses an `FDF1` frame completely (panics on a malformed frame: test code).
pub fn parse_diff(bytes: &[u8]) -> ParsedDiff {
    super::diff::parse_diff(bytes).unwrap_or_else(|e| panic!("{e}"))
}

/// Unpacks a heightmap record (9 bits per value for a 384 high world) into first-available y values.
pub fn unpack_map(words: &[u64], min_y: i32, height: i32) -> Vec<i32> {
    let bits = (32 - (height as u32).leading_zeros()) as usize;
    let per = 64 / bits;
    (0..256)
        .map(|i| min_y + ((words[i / per] >> ((i % per) * bits)) & ((1 << bits) - 1)) as i32)
        .collect()
}

/// The state id of the first state of a block that has the given property values for every listed property.
pub fn state_with(env: &ExecEnv, block: &str, props: &[(&str, &str)]) -> u16 {
    let bi = env.block_index(block).unwrap_or_else(|e| panic!("{e}")) as usize;
    env.ir
        .blocks
        .state_id(bi, props)
        .unwrap_or_else(|| panic!("no state of {block} with {props:?}")) as u16
}

/// A flat world around chunk (0, 0) (see [`super::testing::flat_world`]) plus its column of the window.
pub fn flat(env: &ExecEnv, ground: &str, surface: i32) -> SnapshotWorld {
    super::testing::flat_world(env, ground, surface)
}
