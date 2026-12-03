//! WP3 placement entry of the FEATURES kernel: runs the per-chunk placement driver over one FSN1 frame.
//!
//! Kind `WORLDGEN_FAMILY | 0x08` (`0x07` stays reserved for the WP9 run job; this entry is the placement-only
//! smoke/diagnostic job and needs no host imports: the placement stage uses no host `Math`).
//!
//! Payload: a generator reference carrying the GFIR image (`job::write_ref`), `u8 flags` (bit 0 = record the single
//! `R`/`A` events), `u8 first decoration step` (the kernel runs 6), two bytes of padding, `u32 frame length`, the
//! FSN1 frame. The reply is the probe-format trace text of the chunk (UTF-8). A chunk the kernel cannot execute
//! exactly is `BadPayload` with a `placement-declined:` message; nothing partial is returned.

use gaius_kernel_abi::{kind, KernelError, Status};
use gaius_worldgen::features::exec::{run_chunk, SnapshotWorld, Trace};

pub(crate) use crate::features_job::environment;
use crate::job::{read_ref, Cursor};

/// `run_placement` job kind.
pub const KIND_RUN_PLACEMENT: u16 = kind::WORLDGEN_FAMILY | 0x08;

fn bad(message: impl Into<String>) -> KernelError {
    KernelError::new(Status::BadPayload, message)
}

fn declined(error: impl core::fmt::Display) -> KernelError {
    bad(format!("placement-declined:{error}"))
}

/// Runs the placement driver on one frame and returns the trace text.
pub fn run_placement(payload: &[u8]) -> Result<Vec<u8>, KernelError> {
    let mut cursor = Cursor::new(payload);
    let reference = read_ref(&mut cursor)?;
    let flags = cursor.u8()?;
    let from_step = usize::from(cursor.u8()?);
    cursor.take(2)?;
    let length = cursor.u32()? as usize;
    let frame = cursor.take(length)?;
    if cursor.remaining() != 0 {
        return Err(bad("trailing bytes after the snapshot frame"));
    }
    if flags & !1 != 0 {
        return Err(bad("unknown placement flags"));
    }
    let env = environment(&reference)?;
    let world = SnapshotWorld::decode(frame, &env).map_err(declined)?;
    let run = run_chunk(&env, &world, from_step, flags & 1 != 0).map_err(declined)?;
    let events = flags & 1 != 0;
    Ok(Trace {
        chunks: vec![run.trace],
    }
    .to_text(|_, _| events)
    .into_bytes())
}

/// Clears the per-instance image cache (native tests).
pub fn clear_cache() {
    crate::features_job::clear_cache();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::write_ref;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/26.3/features/wp3");

    fn payload(image: &[u8], inline: bool, frame: &[u8], flags: u8) -> Vec<u8> {
        let mut p = Vec::new();
        write_ref(&mut p, 9, image, inline);
        p.extend_from_slice(&[flags, 6, 0, 0]);
        p.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        p.extend_from_slice(frame);
        p
    }

    #[test]
    fn placement_job_reproduces_the_probe_trace_and_caches_the_image() {
        clear_cache();
        let image = std::fs::read(format!("{FIXTURES}/gfir-26.3.bin")).unwrap();
        gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&image, "placement job fixture");
        let frame = std::fs::read(format!("{FIXTURES}/chunk-12345-0-0.fsn1")).unwrap();
        let want = std::fs::read_to_string(format!("{FIXTURES}/expected-12345-0-0.trace")).unwrap();
        let first = run_placement(&payload(&image, true, &frame, 1)).unwrap();
        assert_eq!(String::from_utf8(first).unwrap(), want);
        // second job references the cached image without resending it; summary lines only
        let second = run_placement(&payload(&image, false, &frame, 0)).unwrap();
        let summary: String = want
            .lines()
            .filter(|l| !l.starts_with("R ") && !l.starts_with("A "))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(String::from_utf8(second).unwrap(), summary);
    }

    #[test]
    fn bad_frames_and_missing_images_are_errors() {
        clear_cache();
        let image = std::fs::read(format!("{FIXTURES}/gfir-26.3.bin")).unwrap();
        gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&image, "placement job error fixture");
        let frame = std::fs::read(format!("{FIXTURES}/chunk-12345-0-0.fsn1")).unwrap();
        assert!(run_placement(&payload(&image, false, &frame, 0))
            .unwrap_err()
            .message
            .starts_with("features-missing"));
        let e = run_placement(&payload(&image, true, &frame[..frame.len() / 2], 0)).unwrap_err();
        assert_eq!(e.status, Status::BadPayload);
        assert!(e.message.starts_with("placement-declined:"), "{}", e.message);
        let mut p = payload(&image, true, &frame, 0);
        p.push(0);
        assert!(run_placement(&p).is_err());
        assert!(run_placement(&payload(&image, true, &frame, 2)).is_err());
    }

    #[cfg(feature = "features-kernel")]
    #[test]
    fn rejects_unregistered_valid_gfir_with_a_clear_error() {
        clear_cache();
        let image = crate::job::unregistered_valid_gfir();
        let frame = std::fs::read(format!("{FIXTURES}/chunk-12345-0-0.fsn1")).unwrap();
        let error = run_placement(&payload(&image, true, &frame, 0)).unwrap_err();
        assert_eq!(error.status, Status::BadPayload);
        assert!(error.message.contains("non-canonical 26.3 GFIR"), "{}", error.message);
    }
}
