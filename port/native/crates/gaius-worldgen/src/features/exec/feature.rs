//! The feature layer of the write stage: configured features compiled from the GFIR, the set the kernel implements, and
//! the `Feature.place` call the driver makes for every placed position.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.Feature
// mirror-of: net.minecraft.world.level.levelgen.placement.PlacedFeature

use super::cfg::{cfg, type_name};
use super::disk::{place_disk, DiskCfg};
use super::env::{ExecEnv, StateId};
use super::ore::{place_ore, place_scattered_ore, OreCfg};
use super::placement::PlacementContext;
use super::spring::{place_spring, SpringCfg};
use super::trees::Wp5Feature;
use super::world::SnapshotWorld;
use super::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::BitRandom;
use crate::features::value::Value;

/// The feature types (`minecraft:` namespace stripped) this kernel executes.
pub const IMPLEMENTED_TYPES: &[&str] = &["ore", "scattered_ore", "disk", "spring_feature"];

/// What a feature body sees: the image, the mutable world and the read context the predicates use.
pub struct FeatureCtx<'a> {
    pub env: &'a ExecEnv,
    pub world: &'a SnapshotWorld,
    pub pctx: PlacementContext<'a>,
}

impl<'a> FeatureCtx<'a> {
    pub fn new(env: &'a ExecEnv, world: &'a SnapshotWorld, top_feature: Option<usize>) -> Self {
        Self {
            env,
            world,
            pctx: PlacementContext::new(env, world, top_feature),
        }
    }
}

impl FeatureCtx<'_> {
    /// `WorldGenLevel.setBlock(pos, state, flags)` (the region path), noting the draw clock for the trace.
    pub fn set_block(&self, rng: &impl BitRandom, pos: BlockPos, state: StateId, flags: i32) -> Res<bool> {
        self.world.set_clock(rng.draw_count());
        self.world.region_set_block(pos, state, flags)
    }

    /// `LevelChunkSection.setBlockState` of a section obtained through `BulkSectionAccess` (the direct path).
    pub fn set_section(&self, rng: &impl BitRandom, pos: BlockPos, state: StateId) -> Res<StateId> {
        self.world.set_clock(rng.draw_count());
        self.world.section_set_state(pos, state)
    }

    /// `ChunkAccess.markPosForPostProcessing`.
    pub fn mark_post_process(&self, pos: BlockPos) -> Res<()> {
        self.world.mark_post_process(pos)
    }
}

/// A configured feature with an exact implementation.
#[derive(Clone, Debug)]
pub enum Implemented {
    Ore(OreCfg),
    ScatteredOre(OreCfg),
    Disk(DiskCfg),
    Spring(SpringCfg),
    Wp5(Wp5Feature),
    /// A vegetation or decoration feature of WP6 (`exec::veg`).
    Veg(super::veg::VegFeature),
    /// The sculk package (WP6S): `sculk_patch` and the sculk sequences (`exec::sculk`).
    Wp6s(super::sculk::Wp6sFeature),
}

impl Implemented {
    /// `Feature.place(level, generator, random, pos)`.
    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        match self {
            Self::Ore(c) => place_ore(c, ctx, rng, pos),
            Self::ScatteredOre(c) => place_scattered_ore(c, ctx, rng, pos),
            Self::Disk(c) => place_disk(c, ctx, rng, pos),
            Self::Spring(c) => place_spring(c, ctx, rng, pos),
            Self::Wp5(f) => f.place(ctx, rng, pos),
            Self::Veg(f) => f.place(ctx, rng, pos),
            Self::Wp6s(f) => f.place(ctx, rng, pos),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Ore(_) => "ore",
            Self::ScatteredOre(_) => "scattered_ore",
            Self::Disk(_) => "disk",
            Self::Spring(_) => "spring_feature",
            Self::Wp5(f) => f.type_name(),
            Self::Veg(f) => f.type_name(),
            Self::Wp6s(f) => f.type_name(),
        }
    }
}

/// The outcome of compiling the feature of one placed program.
#[derive(Clone, Debug)]
pub enum FeatureSlot {
    Implemented(Implemented),
    /// A feature type without a Rust body (the type name).
    NotImplemented(String),
    /// An implemented type whose configuration is invalid or unsupported.
    Broken(ExecError),
}

impl FeatureSlot {
    /// Compiles one `Feature` value tree (`{type, ...config}`).
    pub fn compile(env: &ExecEnv, value: &Value) -> Self {
        let result = (|| -> Res<Result<Implemented, String>> {
            let c = cfg(value, "configured feature")?;
            let ty = type_name(&c)?;
            if let Some(r) = super::trees::register_wp5(env, ty, &c) {
                return r.map(|o| o.map(Implemented::Wp5));
            }
            if let Some(f) = super::sculk::register_wp6s(env, ty, &c)? {
                return Ok(Ok(Implemented::Wp6s(f)));
            }
            Ok(Ok(match ty {
                "ore" => Implemented::Ore(OreCfg::compile(env, &c)?),
                "scattered_ore" => Implemented::ScatteredOre(OreCfg::compile(env, &c)?),
                "disk" => Implemented::Disk(DiskCfg::compile(env, &c)?),
                "spring_feature" => Implemented::Spring(SpringCfg::compile(env, &c)?),
                ty if super::veg::handles(ty) => match super::veg::register_wp6(env, ty, &c)? {
                    Ok(f) => Implemented::Veg(f),
                    Err(missing) => return Ok(Err(missing)),
                },
                other => return Ok(Err(other.to_owned())),
            }))
        })();
        match result {
            Ok(Ok(f)) => Self::Implemented(f),
            Ok(Err(ty)) => Self::NotImplemented(ty),
            Err(e) => Self::Broken(e),
        }
    }
}
