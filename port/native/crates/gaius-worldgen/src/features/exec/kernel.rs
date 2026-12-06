//! The write-stage job: one `FSN1` frame in, one `FDF1` frame out. Decodes the window (reusing the previous job's
//! buffers), runs the decoded decoration suffix for the center chunk, and encodes what changed.
//!
// mirror-of: net.minecraft.world.level.chunk.ChunkGenerator
// mirror-of: net.minecraft.world.level.levelgen.WorldgenRandom
// mirror-of: net.minecraft.world.level.biome.FeatureSorter
//! Java side: `FeaturesDecorate263`.
//!
//! Selection of features: in [`Mode::Strict`] every suffix feature in the biome lists of the window must be implemented
//! (otherwise the whole chunk declines before anything runs); in [`Mode::Partial`] the features without a Rust body are
//! skipped silently (never seeded, never placed), which is what the oracle's skip list makes the Java side do too.

use std::collections::BTreeSet;

use gaius_noise::random::RandomKind;

use super::diff::DiffStats;
use super::env::ExecEnv;
use super::feature::{FeatureCtx, FeatureSlot};
use super::kernel_trace::{JobEvent, JobSegment, JobTrace};
use super::placement::PlacementContext;
use super::placer::FeaturePlacer;
use super::rng::TracedRandom;
use super::trace::Event;
use super::world::{SnapshotWorld, WorldView};
use super::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::WorldgenRandom;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Decline the chunk unless every suffix feature of its biome lists is implemented.
    Strict,
    /// Run the implemented features, skip the others.
    Partial,
}

/// Monotonic nanoseconds for the per-phase timings; always 0 on wasm32 (no clock without a host import).
#[cfg(not(target_arch = "wasm32"))]
fn now_ns() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(target_arch = "wasm32")]
fn now_ns() -> u64 {
    0
}

/// Wall time of the three phases of a job in nanoseconds (all 0 on wasm32).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhaseNs {
    pub decode: u64,
    pub run: u64,
    pub encode: u64,
}

/// What one job produced.
#[derive(Clone, Debug)]
pub struct JobOutcome {
    /// The `FDF1` frame.
    pub diff: Vec<u8>,
    pub trace: JobTrace,
    pub diff_stats: DiffStats,
    /// Placed features that ran / were skipped (partial mode) in this job.
    pub ran: usize,
    pub skipped: usize,
    pub applications: u64,
    pub draws: u64,
    pub phase_ns: PhaseNs,
}

/// A kernel instance: the environment of the image and the world buffers reused from job to job.
pub struct Kernel<'e> {
    env: &'e ExecEnv,
    world: Option<SnapshotWorld>,
}

impl<'e> Kernel<'e> {
    pub fn new(env: &'e ExecEnv) -> Self {
        Self { env, world: None }
    }

    /// A kernel that starts from the buffers of a previous kernel's world (the per-instance reuse of the wasm entry).
    pub fn with_world(env: &'e ExecEnv, world: Option<SnapshotWorld>) -> Self {
        Self { env, world }
    }

    /// Hands the reusable world buffers back to the caller.
    pub fn take_world(&mut self) -> Option<SnapshotWorld> {
        self.world.take()
    }

    /// Applies the same strict heightmap envelope as the browser worker.
    pub fn wrap_checked_heightmaps(&self, diff: Vec<u8>) -> Vec<u8> {
        match self.world.as_ref() {
            Some(world) => super::diff::wrap_checked_heightmaps(diff, world),
            None => diff,
        }
    }

    /// Applies the strict HGV2 envelope (heightmaps + FLR1 light-replay verification).
    pub fn wrap_checked_diff(&self, diff: Vec<u8>) -> Vec<u8> {
        match self.world.as_ref() {
            Some(world) => super::diff::wrap_checked_diff(diff, world),
            None => diff,
        }
    }

    /// The placed programs of the image whose feature type this kernel does not implement, by registry name (the
    /// oracle's skip list: the Java side leaves exactly these features out).
    pub fn unimplemented_names(env: &ExecEnv) -> Vec<String> {
        let mut out = Vec::new();
        for (i, node) in env.ir.programs.nodes.iter().enumerate() {
            if matches!(env.feature(i), Some(FeatureSlot::NotImplemented(_))) {
                if let Some(name) = &node.name {
                    out.push(name.clone());
                }
            }
        }
        out.sort();
        out
    }

    /// Decodes a frame into the reusable world and stops there (the decode phase alone, for timing). Returns the
    /// number of non-empty sections of the window.
    pub fn decode_only(&mut self, frame: &[u8]) -> Res<usize> {
        let env = self.env;
        match self.world.as_mut() {
            Some(world) => world.decode_into(frame, env)?,
            None => self.world = Some(SnapshotWorld::decode(frame, env)?),
        }
        let world = self
            .world
            .as_ref()
            .ok_or_else(|| ExecError::Snapshot("world vanished".into()))?;
        Ok(world.non_empty_sections())
    }

    /// The feature types of the chunk's biome lists that have no Rust body, with the placed features that need them
    /// (`type -> count`); empty means a strict-mode job would run. Decodes the frame's biomes only through the reusable world.
    pub fn missing_types(&mut self, frame: &[u8]) -> Res<std::collections::BTreeMap<String, usize>> {
        let env = self.env;
        self.decode_only(frame)?;
        let world = self
            .world
            .as_ref()
            .ok_or_else(|| ExecError::Snapshot("world vanished".into()))?;
        let mut biome_indices = BTreeSet::new();
        for id in world.distinct_biomes() {
            biome_indices.insert(
                env.biome_index(id)
                    .ok_or_else(|| ExecError::Registry(format!("biome {id} is not in FBIO")))? as usize,
            );
        }
        let sequence = &env.ir.sequence;
        let mut missing = std::collections::BTreeMap::new();
        for step in world.suffix_from()..sequence.steps.len() {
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
                match env.feature(program) {
                    Some(FeatureSlot::NotImplemented(ty)) => *missing.entry(ty.clone()).or_default() += 1,
                    Some(FeatureSlot::Broken(e)) => return Err(e.clone()),
                    _ => {}
                }
            }
        }
        Ok(missing)
    }

    /// Runs one job. Any error means "decline the chunk": nothing partial is returned.
    pub fn run(&mut self, frame: &[u8], mode: Mode, record_events: bool) -> Res<JobOutcome> {
        let env = self.env;
        let t0 = now_ns();
        match self.world.as_mut() {
            Some(world) => world.decode_into(frame, env)?,
            None => self.world = Some(SnapshotWorld::decode(frame, env)?),
        }
        let t1 = now_ns();
        let world = self
            .world
            .as_ref()
            .ok_or_else(|| ExecError::Snapshot("world vanished".into()))?;
        let mut outcome = Self::execute(env, world, mode, record_events)?;
        outcome.phase_ns.decode = t1 - t0;
        Ok(outcome)
    }

    fn execute(env: &ExecEnv, world: &SnapshotWorld, mode: Mode, record_events: bool) -> Res<JobOutcome> {
        let t_start = now_ns();
        if world.has_lit_chunk() && !world.light_replay_supported() {
            return Err(ExecError::Unsupported(
                "a chunk of the window is at or after INITIALIZE_LIGHT".into(),
            ));
        }
        let (cx, cz) = world.chunk();
        let origin = BlockPos::new(cx.wrapping_mul(16), world.min_y(), cz.wrapping_mul(16));
        let sequence = &env.ir.sequence;
        // the distinct biomes of the 3x3 window and their per-step feature lists, merged ascending like vanilla's IntArraySet
        let mut biome_indices = BTreeSet::new();
        for id in world.distinct_biomes() {
            let bi = env
                .biome_index(id)
                .ok_or_else(|| ExecError::Registry(format!("biome {id} is not in FBIO")))?;
            biome_indices.insert(bi as usize);
        }
        let mut plan: Vec<(usize, u32, usize)> = Vec::new();
        for step in world.suffix_from()..sequence.steps.len() {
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
                plan.push((step, index, program));
            }
        }
        if mode == Mode::Strict {
            for &(_, _, program) in &plan {
                match env.feature(program) {
                    Some(FeatureSlot::Implemented(_)) => {}
                    Some(FeatureSlot::NotImplemented(ty)) => {
                        return Err(ExecError::Unsupported(format!(
                            "feature type {ty} of {}",
                            env.program_name(program)
                        )))
                    }
                    Some(FeatureSlot::Broken(e)) => return Err(e.clone()),
                    None => {
                        return Err(ExecError::Registry(format!(
                            "program {program} is not a placed feature"
                        )))
                    }
                }
            }
        }
        let mut random = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 0);
        let decoration_seed = random.set_decoration_seed(world.seed(), origin.x, origin.z);
        let mut traced = TracedRandom::new(&mut random, record_events);
        let mut segments = Vec::new();
        let (mut ran, mut skipped, mut applications, mut draws) = (0usize, 0usize, 0u64, 0u64);
        for (step, index, program) in plan {
            let implemented = match env.feature(program) {
                Some(FeatureSlot::Implemented(f)) => f,
                Some(FeatureSlot::NotImplemented(_)) => {
                    skipped += 1;
                    continue;
                }
                Some(FeatureSlot::Broken(e)) => return Err(e.clone()),
                None => {
                    return Err(ExecError::Registry(format!(
                        "program {program} is not a placed feature"
                    )))
                }
            };
            traced
                .inner()
                .set_feature_seed(decoration_seed, index as i32, step as i32);
            traced.begin_segment();
            world.begin_write_trace(record_events);
            world.set_clock(0);
            let compiled = env.program(program)?;
            let pctx = PlacementContext::new(env, world, Some(program));
            let fctx = FeatureCtx::new(env, world, None);
            FeaturePlacer::place(&pctx, &mut traced, compiled, origin, &mut |r, pos| {
                r.record_application(pos);
                implemented.place(&fctx, r, pos)
            })?;
            let writes = world
                .take_write_trace()
                .ok_or_else(|| ExecError::Config("write trace vanished".into()))?;
            ran += 1;
            applications += traced.applications;
            draws += traced.draws.draws;
            let mut events = Vec::new();
            if let (Some(draw_events), Some(write_events)) = (traced.events.as_ref(), writes.events.as_ref()) {
                let mut w = write_events.iter().peekable();
                let mut seen = 0u64;
                for e in draw_events {
                    if let Event::Draw { bits, value } = e {
                        while let Some(we) = w.next_if(|we| we.at_draw <= seen) {
                            events.push(JobEvent::Write(*we));
                        }
                        events.push(JobEvent::Draw {
                            bits: *bits,
                            value: *value,
                        });
                        seen += 1;
                    }
                }
                events.extend(w.map(|we| JobEvent::Write(*we)));
            }
            segments.push(JobSegment {
                step,
                index: index as usize,
                name: env.program_name(program).to_owned(),
                draws: traced.draws.draws,
                draw_hash: traced.draws.hash,
                writes: writes.count,
                write_hash: writes.hash,
                events,
            });
        }
        let t_run = now_ns();
        let (diff, diff_stats) = world.encode_diff(i64::try_from(draws).unwrap_or(i64::MAX))?;
        let t_end = now_ns();
        Ok(JobOutcome {
            diff,
            trace: JobTrace { x: cx, z: cz, segments },
            diff_stats,
            ran,
            skipped,
            applications,
            draws,
            phase_ns: PhaseNs {
                decode: 0,
                run: t_run - t_start,
                encode: t_end - t_run,
            },
        })
    }
}
