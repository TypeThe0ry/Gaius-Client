//! The tree features of the FEATURES kernel (WP5): `TreeFeature` with its trunk, foliage and root placers and tree
//! decorators, `FallenTreeFeature` and the huge mushrooms. Registered through [`super::trees::register_wp5`].
//!
//! Hash set iteration order (`HashSet<BlockPos>` of `TreeFeature`, `TreeDecorator.Context`, fallen trees) is reproduced
//! with [`crate::features::jdkhash::JdkHashSet`]; a tie break of equal hashes declines the job.

pub mod decorator;
pub mod defaults;
pub mod fallen;
pub mod foliage;
#[cfg(test)]
mod fuzz;
pub mod mushroom;
pub mod place;
pub mod prov;
pub mod root;
pub mod shape;
pub mod shared;
pub mod shim;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
pub(super) mod tests;
#[cfg(test)]
mod tests_multiface;
#[cfg(test)]
mod tests_rules;
#[cfg(test)]
mod tests_structure_fixture;
pub mod trunk;
pub mod update;
