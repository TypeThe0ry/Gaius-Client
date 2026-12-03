//! WP6: the vegetation and decoration feature bodies of the FEATURES kernel (everything that is neither an ore-like
//! feature of WP4, a tree of WP5 nor a sculk feature of WP6S).
//!
//! Registration contract: [`handles`] says whether a configured-feature type belongs here and [`register_wp6`]
//! compiles one configured feature of that type. `Ok(Err(name))` means "not executable by the kernel" (a nested
//! feature of a type without a Rust body, a provider or block class that is not modelled): the placed feature is
//! then skipped in partial mode and counted as missing `name` by the coverage tool. `Err(_)` is an invalid
//! configuration (it declines the chunk). Nothing in here panics on input.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.Feature
// mirror-of: net.minecraft.world.level.levelgen.feature.NoOpFeature

use super::cfg::Cfg;
use super::env::ExecEnv;
use super::feature::FeatureCtx;
use super::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::BitRandom;

pub mod bamboo;
pub mod bsp;
pub mod carpet;
pub mod column;
pub mod common;
pub mod coral;
pub mod freeze;
#[cfg(test)]
mod fuzz_c;
pub mod magma;
pub mod multiface;
pub mod mushroom;
pub mod nested;
pub mod overlay;
pub mod root_system;
pub mod select;
pub mod simple_block;
pub mod speleothem;
pub mod survive;
pub mod tables;
#[cfg(test)]
mod tests_core;
#[cfg(test)]
mod tests_fuzz;
pub mod vegpatch;
pub mod vines;

pub use tables::VegTables;

/// The result of compiling one configured feature: the feature, or the name of what is missing.
pub type Compiled<T> = Result<T, String>;

/// Feature types (`minecraft:` namespace stripped) this module executes.
pub const TYPES: &[&str] = &[
    "no_op",
    "random_selector",
    "weighted_random_selector",
    "simple_random_selector",
    "random_boolean_selector",
    "sequence",
    "simple_block",
    "block_column",
    "multiface_growth",
    "freeze_top_layer",
    "underwater_magma",
    "vines",
    "speleothem",
    "speleothem_cluster",
    "root_system",
    "vegetation_patch",
    "waterlogged_vegetation_patch",
    "overlay",
    "bamboo",
    "coral_tree",
    "coral_claw",
    "huge_red_mushroom",
    "huge_brown_mushroom",
];

pub fn handles(ty: &str) -> bool {
    TYPES.contains(&ty)
}

/// A compiled WP6 feature.
#[derive(Clone, Debug)]
pub enum VegFeature {
    NoOp,
    Selector(select::Selector),
    SimpleBlock(simple_block::SimpleBlock),
    BlockColumn(column::BlockColumn),
    Multiface(multiface::Multiface),
    Freeze(freeze::Freeze),
    Magma(magma::Magma),
    Vines(vines::Vines),
    Speleothem(speleothem::Speleothem),
    RootSystem(Box<root_system::RootSystem>),
    VegPatch(Box<vegpatch::VegPatch>),
    Overlay(overlay::Overlay),
    Bamboo(bamboo::Bamboo),
    Coral(coral::Coral),
    Mushroom(mushroom::Mushroom),
}

/// Compiles one configured feature of a type for which [`handles`] is true.
pub fn register_wp6(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Res<Compiled<VegFeature>> {
    Ok(match ty {
        "no_op" => Ok(VegFeature::NoOp),
        "random_selector"
        | "weighted_random_selector"
        | "simple_random_selector"
        | "random_boolean_selector"
        | "sequence" => select::compile(env, ty, c)?.map(VegFeature::Selector),
        "simple_block" => simple_block::compile(env, c)?.map(VegFeature::SimpleBlock),
        "block_column" => column::compile(env, c)?.map(VegFeature::BlockColumn),
        "multiface_growth" => multiface::compile(env, ty, c)?.map(VegFeature::Multiface),
        "freeze_top_layer" => freeze::compile(env, ty, c)?.map(VegFeature::Freeze),
        "underwater_magma" => magma::compile(env, ty, c)?.map(VegFeature::Magma),
        "vines" => vines::compile(env, ty, c)?.map(VegFeature::Vines),
        "speleothem" | "speleothem_cluster" => speleothem::compile(env, ty, c)?.map(VegFeature::Speleothem),
        "root_system" => root_system::compile(env, ty, c)?.map(|f| VegFeature::RootSystem(Box::new(f))),
        "vegetation_patch" | "waterlogged_vegetation_patch" => {
            vegpatch::compile(env, ty, c)?.map(|f| VegFeature::VegPatch(Box::new(f)))
        }
        "overlay" => overlay::compile(env, ty, c)?.map(VegFeature::Overlay),
        "bamboo" => bamboo::compile(env, ty, c)?.map(VegFeature::Bamboo),
        "coral_tree" | "coral_claw" => coral::compile(env, ty, c)?.map(VegFeature::Coral),
        "huge_red_mushroom" | "huge_brown_mushroom" => mushroom::compile(env, ty, c)?.map(VegFeature::Mushroom),
        other => return Err(ExecError::Unsupported(format!("wp6 feature type {other}"))),
    })
}

impl VegFeature {
    /// `Feature.place(level, generator, random, pos)`.
    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        match self {
            Self::NoOp => Ok(true),
            Self::Selector(s) => s.place(ctx, rng, pos),
            Self::SimpleBlock(f) => f.place(ctx, rng, pos),
            Self::BlockColumn(f) => f.place(ctx, rng, pos),
            Self::Multiface(f) => f.place(ctx, rng, pos),
            Self::Freeze(f) => f.place(ctx, rng, pos),
            Self::Magma(f) => f.place(ctx, rng, pos),
            Self::Vines(f) => f.place(ctx, rng, pos),
            Self::Speleothem(f) => f.place(ctx, rng, pos),
            Self::RootSystem(f) => f.place(ctx, rng, pos),
            Self::VegPatch(f) => f.place(ctx, rng, pos),
            Self::Overlay(f) => f.place(ctx, rng, pos),
            Self::Bamboo(f) => f.place(ctx, rng, pos),
            Self::Coral(f) => f.place(ctx, rng, pos),
            Self::Mushroom(f) => f.place(ctx, rng, pos),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Self::NoOp => "no_op",
            Self::Selector(s) => s.type_name(),
            Self::SimpleBlock(_) => "simple_block",
            Self::BlockColumn(_) => "block_column",
            Self::Multiface(f) => f.type_name(),
            Self::Freeze(f) => f.type_name(),
            Self::Magma(f) => f.type_name(),
            Self::Vines(f) => f.type_name(),
            Self::Speleothem(f) => f.type_name(),
            Self::RootSystem(f) => f.type_name(),
            Self::VegPatch(f) => f.type_name(),
            Self::Overlay(f) => f.type_name(),
            Self::Bamboo(f) => f.type_name(),
            Self::Coral(f) => f.type_name(),
            Self::Mushroom(f) => f.type_name(),
        }
    }
}
