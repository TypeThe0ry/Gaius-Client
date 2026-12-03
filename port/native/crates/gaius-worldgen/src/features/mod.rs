//! FEATURES kernel module tree (v0.4.1). Work packages and contracts: out/chunkload/featdesign/codex-briefs/INDEX.md.
//! WP1 owns the GFIR data path and coverage model; later work packages extend
//! feature execution without taking ownership of these parsers.

// WP1
pub mod biomes;
pub mod blocks;
pub mod coverage;
pub mod example;
pub mod ir;
pub mod program;
mod sha256;
pub mod tags;
pub mod value;
pub mod verify;

// WP2
pub mod biome_noise;
pub mod dir;
pub mod fdlibm;
pub mod hostmath;
pub mod jdkhash;
pub mod mth;
pub mod pos;
pub mod random;
pub mod util;

// WP3
pub mod exec;

// WP4..WP6, WP9 append below, each in its own section.
