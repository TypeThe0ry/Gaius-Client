//! The per-chunk placement driver: `ChunkGenerator.applyBiomeDecoration` restricted to the feature steps of the
//! kernel (the transcribed `FeaturesDecorate263`), with `Feature.place` replaced by a callback.
//!
//! mirror-of: net.minecraft.world.level.chunk.ChunkGenerator
//! mirror-of: net.minecraft.world.level.levelgen.WorldgenRandom
//! mirror-of: net.minecraft.world.level.biome.FeatureSorter

use std::collections::BTreeSet;

use gaius_noise::random::RandomKind;

use super::env::ExecEnv;
use super::placement::PlacementContext;
use super::placer::FeaturePlacer;
use super::rng::TracedRandom;
use super::stats::ExecStats;
use super::trace::{ChunkTrace, TraceSegment};
use super::world::{SnapshotWorld, WorldView};
use super::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::WorldgenRandom;

/// What the driver reports besides the trace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkRunStats {
    pub features: usize,
    pub applications: u64,
    pub draws: u64,
}

/// The result of one chunk.
#[derive(Clone, Debug)]
pub struct ChunkRun {
    pub trace: ChunkTrace,
    pub stats: ChunkRunStats,
}

/// The first decoration step in the v1 handoff (steps 0..5 stay in Java).
pub const KERNEL_FROM_STEP: usize = 6;

/// Runs steps `from_step..` of the decoration of the snapshot's center chunk. For every placed feature in the sorted
/// per-step order `callback(random, program_index, pos)` stands in for `Feature.place`; the random source is the one
/// object of the whole range (a pending gaussian carries across features), reseeded per feature exactly as vanilla.
/// A v2 snapshot already contains steps 0 through 7, so its decoded cutoff is the earliest diagnostic step.
pub fn run_chunk_with(
    env: &ExecEnv,
    world: &SnapshotWorld,
    from_step: usize,
    record_events: bool,
    counters: Option<&ExecStats>,
    callback: &mut dyn FnMut(&mut TracedRandom<'_>, usize, BlockPos) -> Res<bool>,
) -> Res<ChunkRun> {
    let suffix_from = world.suffix_from();
    let from_step = if suffix_from > KERNEL_FROM_STEP {
        from_step.max(suffix_from)
    } else {
        from_step
    };
    let (cx, cz) = world.chunk();
    let origin = BlockPos::new(cx.wrapping_mul(16), world.min_y(), cz.wrapping_mul(16));
    let mut random = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 0);
    let decoration_seed = random.set_decoration_seed(world.seed(), origin.x, origin.z);

    // the distinct biomes of the 3x3 chunks (their quart containers), looked up in FBIO
    let mut biome_indices = BTreeSet::new();
    for id in world.distinct_biomes() {
        let bi = env
            .biome_index(id)
            .ok_or_else(|| ExecError::Registry(format!("biome {id} is not in FBIO")))?;
        biome_indices.insert(bi as usize);
    }

    let sequence = &env.ir.sequence;
    let mut traced = TracedRandom::new(&mut random, record_events);
    let mut segments = Vec::new();
    let mut stats = ChunkRunStats::default();
    for step in from_step..sequence.steps.len() {
        let mut indices: BTreeSet<u32> = BTreeSet::new();
        for &bi in &biome_indices {
            if let Some(list) = env.ir.biomes.biomes[bi].step_indices.get(step) {
                indices.extend(list.iter().copied());
            }
        }
        for index in indices {
            let program = sequence.steps[step]
                .get(index as usize)
                .copied()
                .flatten()
                .ok_or_else(|| ExecError::Config(format!("step {step} feature index {index} is not a program")))?
                as usize;
            traced
                .inner()
                .set_feature_seed(decoration_seed, index as i32, step as i32);
            traced.begin_segment();
            let compiled = env.program(program)?;
            let ctx = PlacementContext::new(env, world, Some(program)).with_stats(counters);
            FeaturePlacer::place(&ctx, &mut traced, compiled, origin, &mut |r, pos| {
                r.record_application(pos);
                callback(r, program, pos)
            })?;
            stats.features += 1;
            stats.applications += traced.applications;
            stats.draws += traced.draws.draws;
            segments.push(TraceSegment {
                step,
                index: index as usize,
                name: env.program_name(program).to_owned(),
                draws: traced.draws.draws,
                draw_hash: traced.draws.hash,
                applications: traced.applications,
                application_hash: traced.application_hash,
                events: traced.events.clone().unwrap_or_default(),
            });
        }
    }
    Ok(ChunkRun {
        trace: ChunkTrace { x: cx, z: cz, segments },
        stats,
    })
}

/// The placement-only run of the JVM probe: every application is recorded and nothing is placed.
pub fn run_chunk(env: &ExecEnv, world: &SnapshotWorld, from_step: usize, record_events: bool) -> Res<ChunkRun> {
    run_chunk_with(env, world, from_step, record_events, None, &mut |_, _, _| Ok(false))
}

/// [`run_chunk`] that also fills evaluation counters.
pub fn run_chunk_counted(
    env: &ExecEnv,
    world: &SnapshotWorld,
    from_step: usize,
    record_events: bool,
    stats: &ExecStats,
) -> Res<ChunkRun> {
    run_chunk_with(env, world, from_step, record_events, Some(stats), &mut |_, _, _| {
        Ok(false)
    })
}
