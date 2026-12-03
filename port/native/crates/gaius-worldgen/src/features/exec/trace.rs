//! The placement trace in the exact text format of the JVM probe (`FeaturesTrace263`, placement-only mode), so the
//! output can be diffed with `port/scripts/worldgen-genorder/tracediff.py`.
//!
//! mirror-of: dev.gaius.browser.kernel.worldgen.FeaturesTrace263

use core::fmt::Write;

use crate::features::pos::BlockPos;

pub const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
pub const FNV_PRIME: u64 = 0x100_0000_01b3;

/// One chronological event of a segment (`R bits value` for a draw, `A x y z` for a `Feature.place` application).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Draw { bits: u32, value: i32 },
    Application(BlockPos),
}

/// One placed-feature application range: decoration step, global feature index, name, draws and applications.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceSegment {
    pub step: usize,
    pub index: usize,
    pub name: String,
    pub draws: u64,
    pub draw_hash: u64,
    pub applications: u64,
    pub application_hash: u64,
    pub events: Vec<Event>,
}

/// The segments of one chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkTrace {
    pub x: i32,
    pub z: i32,
    pub segments: Vec<TraceSegment>,
}

/// A trace over any number of chunks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trace {
    pub chunks: Vec<ChunkTrace>,
}

/// The chained application hash (`FeaturesTrace263.application`): each coordinate is sign-extended to `long`.
pub fn application_hash_step(hash: u64, x: i32, y: i32, z: i32) -> u64 {
    let mut h = hash;
    for v in [x, y, z] {
        h = (h ^ (i64::from(v) as u64)).wrapping_mul(FNV_PRIME);
    }
    h
}

impl ChunkTrace {
    /// The text of this chunk. Single events (`R`, `A`) are written only when `full` is set, like the JVM trace of a
    /// chunk listed in `gaius.features.trace.full`.
    pub fn write_text(&self, out: &mut String, full: bool) {
        let _ = writeln!(out, "CHUNK {} {}", self.x, self.z);
        for s in &self.segments {
            let _ = writeln!(
                out,
                "F {} {} {} {} {:x} {} {:x}",
                s.step, s.index, s.name, s.draws, s.draw_hash, s.applications, s.application_hash
            );
            if full {
                for e in &s.events {
                    match e {
                        Event::Draw { bits, value } => {
                            let _ = writeln!(out, "R {bits} {value}");
                        }
                        Event::Application(p) => {
                            let _ = writeln!(out, "A {} {} {}", p.x, p.y, p.z);
                        }
                    }
                }
            }
        }
    }
}

impl Trace {
    pub fn to_text(&self, full: impl Fn(i32, i32) -> bool) -> String {
        let mut out = String::new();
        for c in &self.chunks {
            c.write_text(&mut out, full(c.x, c.z));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_matches_the_probe_format() {
        let seg = TraceSegment {
            step: 6,
            index: 3,
            name: "minecraft:test".into(),
            draws: 2,
            draw_hash: 0xabc,
            applications: 1,
            application_hash: 0xdef,
            events: vec![
                Event::Draw { bits: 24, value: 5 },
                Event::Application(BlockPos::new(1, -2, 3)),
                Event::Draw { bits: 31, value: -7 },
            ],
        };
        let chunk = ChunkTrace {
            x: 2,
            z: -1,
            segments: vec![seg],
        };
        let mut text = String::new();
        chunk.write_text(&mut text, true);
        assert_eq!(
            text,
            "CHUNK 2 -1\nF 6 3 minecraft:test 2 abc 1 def\nR 24 5\nA 1 -2 3\nR 31 -7\n"
        );
        let mut summary = String::new();
        chunk.write_text(&mut summary, false);
        assert_eq!(summary, "CHUNK 2 -1\nF 6 3 minecraft:test 2 abc 1 def\n");
    }

    #[test]
    fn application_hash_sign_extends_coordinates() {
        // Java: applicationH = (applicationH ^ x) * prime with x an int promoted to long
        let mut expect = FNV_OFFSET;
        for v in [-1i64, 0, 5] {
            expect = (expect ^ (v as u64)).wrapping_mul(FNV_PRIME);
        }
        assert_eq!(application_hash_step(FNV_OFFSET, -1, 0, 5), expect);
        assert_ne!(
            application_hash_step(FNV_OFFSET, -1, 0, 5),
            application_hash_step(FNV_OFFSET, 0xffff_ffff_u32 as i32, 0, 4)
        );
    }
}
