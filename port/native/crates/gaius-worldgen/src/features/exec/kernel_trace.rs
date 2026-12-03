//! The per-feature trace of a write-stage job in the text format of the JVM fake kernel (`FeaturesTrace263` in write
//! mode), so that `tracediff.py` can name the first diverging feature of a job.
//!
//! Java side: `FeaturesTrace263`.

use core::fmt::Write;

use super::world::WriteEvent;

/// One chronological event of a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobEvent {
    Draw { bits: u32, value: i32 },
    Write(WriteEvent),
}

/// One placed feature of a job: its draws and block writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobSegment {
    pub step: usize,
    pub index: usize,
    pub name: String,
    pub draws: u64,
    pub draw_hash: u64,
    pub writes: u64,
    pub write_hash: u64,
    pub events: Vec<JobEvent>,
}

/// The segments of one job (`CHUNK x z` then one `F` line per placed feature).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobTrace {
    pub x: i32,
    pub z: i32,
    pub segments: Vec<JobSegment>,
}

impl JobTrace {
    /// The text of the job; the single events (`R`, `W`) follow their `F` line only when `full` is set.
    pub fn write_text(&self, out: &mut String, full: bool) {
        let _ = writeln!(out, "CHUNK {} {}", self.x, self.z);
        for s in &self.segments {
            let _ = writeln!(
                out,
                "F {} {} {} {} {:x} {} {:x}",
                s.step, s.index, s.name, s.draws, s.draw_hash, s.writes, s.write_hash
            );
            if full {
                for e in &s.events {
                    match e {
                        JobEvent::Draw { bits, value } => {
                            let _ = writeln!(out, "R {bits} {value}");
                        }
                        JobEvent::Write(w) => {
                            let _ = writeln!(out, "W {} {} {} {} {}", w.pos.x, w.pos.y, w.pos.z, w.state, w.flags);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::pos::BlockPos;

    #[test]
    fn text_matches_the_fake_kernel_format() {
        let seg = JobSegment {
            step: 6,
            index: 3,
            name: "minecraft:ore_test".into(),
            draws: 1,
            draw_hash: 0xabc,
            writes: 2,
            write_hash: 0xdef,
            events: vec![
                JobEvent::Draw { bits: 24, value: 5 },
                JobEvent::Write(WriteEvent {
                    pos: BlockPos::new(1, -2, 3),
                    state: 7,
                    flags: 0x1002,
                    at_draw: 1,
                }),
            ],
        };
        let trace = JobTrace {
            x: 2,
            z: -1,
            segments: vec![seg],
        };
        let mut full = String::new();
        trace.write_text(&mut full, true);
        assert_eq!(
            full,
            "CHUNK 2 -1\nF 6 3 minecraft:ore_test 1 abc 2 def\nR 24 5\nW 1 -2 3 7 4098\n"
        );
        let mut summary = String::new();
        trace.write_text(&mut summary, false);
        assert_eq!(summary, "CHUNK 2 -1\nF 6 3 minecraft:ore_test 1 abc 2 def\n");
    }
}
