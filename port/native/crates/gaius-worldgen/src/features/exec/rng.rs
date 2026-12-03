//! The draw-recording random source used by the placement trace.
//!
//! mirror-of: net.minecraft.world.level.levelgen.WorldgenRandom

use super::trace::{application_hash_step, Event, FNV_OFFSET};
use crate::features::pos::BlockPos;
use crate::features::random::{BitRandom, MarsagliaPolarGaussian, RngTrace, WorldgenRandom};

/// Wraps the one `WorldgenRandom` of a decoration range and records, per feature segment, every `next(bits)` draw
/// (count and chained hash) and every application, like the JVM probe's `TraceRandom`/`FeaturesTrace263`.
pub struct TracedRandom<'a> {
    inner: &'a mut WorldgenRandom,
    pub draws: RngTrace,
    pub applications: u64,
    pub application_hash: u64,
    /// Chronological single events; `None` unless events were requested.
    pub events: Option<Vec<Event>>,
}

impl<'a> TracedRandom<'a> {
    pub fn new(inner: &'a mut WorldgenRandom, record_events: bool) -> Self {
        Self {
            inner,
            draws: RngTrace::default(),
            applications: 0,
            application_hash: FNV_OFFSET,
            events: record_events.then(Vec::new),
        }
    }

    /// Starts a new segment (the JVM `FeaturesTrace263.begin`): counters, hashes and events restart.
    pub fn begin_segment(&mut self) {
        self.draws = RngTrace::default();
        self.applications = 0;
        self.application_hash = FNV_OFFSET;
        if let Some(e) = &mut self.events {
            e.clear();
        }
    }

    /// Records one `Feature.place` call boundary (`FeaturesTrace263.application`).
    pub fn record_application(&mut self, pos: BlockPos) {
        self.applications += 1;
        self.application_hash = application_hash_step(self.application_hash, pos.x, pos.y, pos.z);
        if let Some(e) = &mut self.events {
            e.push(Event::Application(pos));
        }
    }

    pub fn inner(&mut self) -> &mut WorldgenRandom {
        self.inner
    }
}

impl BitRandom for TracedRandom<'_> {
    fn next_bits_raw(&mut self, bits: u32) -> i32 {
        let value = self.inner.next_bits_raw(bits);
        self.draws.record(bits, value);
        if let Some(e) = &mut self.events {
            e.push(Event::Draw { bits, value });
        }
        value
    }

    fn gaussian_state(&mut self) -> &mut MarsagliaPolarGaussian {
        self.inner.gaussian_state()
    }

    fn draw_count(&self) -> u64 {
        self.draws.draws
    }
}
