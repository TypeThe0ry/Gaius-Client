//! Placement-stage execution of the FEATURES kernel (WP3).
//!
//! Everything here decides *where* a placed feature is applied and with which random draws; the feature bodies
//! (`Feature.place`) are a callback owned by later work packages. The real GFIR placed programs are compiled once
//! into typed modifiers/predicates/providers (`env`), a frozen 3x3 snapshot of the world is read through `world`,
//! and `driver` mirrors the per-chunk decoration loop. Every failure (unknown type, invalid config, a read outside
//! the snapshot, a random bound that vanilla rejects, a resource budget) is an [`ExecError`] that declines the chunk;
//! nothing here panics on input and nothing silently truncates.

use core::fmt;

use super::pos::BlockPos;

pub mod blockfacts;
pub mod cfg;
pub mod diff;
pub mod disk;
pub mod driver;
pub mod env;
pub mod feature;
pub mod kernel;
pub mod kernel_trace;
pub mod ore;
pub mod placement;
pub mod placer;
pub mod predicate;
pub mod providers;
pub mod rng;
pub mod rule;
pub mod sculk;
pub mod sculk_ids;
pub mod sculk_multiface;
pub mod sculk_spread;
pub mod spring;
pub mod stats;
pub mod survive;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
pub mod testing_wp4;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_wp4_kernel;
#[cfg(test)]
mod tests_wp4_write;
#[cfg(test)]
mod tests_wp6s;
pub mod trace;
pub mod veg;
pub mod world;

// WP5 (trees)
pub mod tree;
pub mod trees;

pub use driver::{run_chunk, run_chunk_counted, run_chunk_with, ChunkRun, ChunkRunStats};
pub use env::{ExecEnv, StateId, StateInfo};
pub use placement::{Modifier, PlacedProgram, PlacementContext};
pub use placer::FeaturePlacer;
pub use rng::TracedRandom;
pub use stats::ExecStats;
pub use trace::{Trace, TraceSegment};
pub use world::{SnapshotWorld, WorldView};

/// Why a chunk (or one placed program) cannot be executed exactly. Any of these means "decline", never "guess".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecError {
    /// A read outside the nine-chunk snapshot (vanilla would throw for the region).
    Outside(BlockPos),
    /// A type, field or construct the kernel does not implement.
    Unsupported(String),
    /// A value tree that vanilla's codec would reject (or a malformed one).
    Config(String),
    /// A random bound or arithmetic result that vanilla rejects (`nextInt(bound <= 0)`, overflow).
    Bound(String),
    /// A resource budget (pops, outputs, nesting) was exceeded.
    Budget(&'static str),
    /// Data the baked image does not carry (tag, block, biome, heightmap predicate).
    Registry(String),
    /// A malformed or inconsistent snapshot frame.
    Snapshot(String),
    /// Structure claims that cannot be bound to the authoritative snapshot references.
    StructureReference(String),
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Outside(p) => write!(f, "read outside the snapshot at {} {} {}", p.x, p.y, p.z),
            Self::Unsupported(m) => write!(f, "unsupported: {m}"),
            Self::Config(m) => write!(f, "invalid config: {m}"),
            Self::Bound(m) => write!(f, "invalid bound: {m}"),
            Self::Budget(m) => write!(f, "budget exceeded: {m}"),
            Self::Registry(m) => write!(f, "registry: {m}"),
            Self::Snapshot(m) => write!(f, "snapshot: {m}"),
            Self::StructureReference(m) => write!(f, "FSN_STRUCTURE_REFERENCE_INVALID: {m}"),
        }
    }
}

impl std::error::Error for ExecError {}

pub type Res<T> = Result<T, ExecError>;

/// Vanilla `Heightmap.Types` ordinals (the order of the FSN1 heightmap mask bits).
pub const HM_WORLD_SURFACE_WG: u8 = 0;
pub const HM_WORLD_SURFACE: u8 = 1;
pub const HM_OCEAN_FLOOR_WG: u8 = 2;
pub const HM_OCEAN_FLOOR: u8 = 3;
pub const HM_MOTION_BLOCKING: u8 = 4;
pub const HM_MOTION_BLOCKING_NO_LEAVES: u8 = 5;
pub const HM_COUNT: usize = 6;

/// Hard budgets (vanilla has none; these bound work and memory so a bad config declines instead of aborting).
pub mod budget {
    /// Positions processed by one `FeaturePlacer` run (pops of the explicit stack).
    pub const PLACER_POPS: usize = 1 << 20;
    /// Positions emitted by a single modifier application.
    pub const MODIFIER_OUTPUTS: usize = 1 << 20;
    /// Maximum nesting depth of predicates and providers.
    pub const NESTING: usize = 32;
}
