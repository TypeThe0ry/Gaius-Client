//! WP4 starter-slice run entry of the FEATURES kernel: one `FSN1` frame in, one `FDF1` diff out.
//!
//! Kind `WORLDGEN_FAMILY | 0x07`, the number the design reserved for the run job. Payload: a generator reference carrying
//! the GFIR image (`job::write_ref`), `u8 mode` (0 = strict: the chunk declines unless every feature of its biome lists
//! is implemented; 1 = partial: unimplemented features are skipped, for the skip-list oracle; 2 = decode only, the reply
//! is the number of non-empty sections as a `u32`: a timing aid; 3 = strict with optional heightmap validation header), three bytes of padding,
//! `u32 frame length`, the FSN1 frame. The reply is the FDF1 frame. A chunk the kernel cannot execute exactly is
//! `BadPayload` with a `features-declined:` message (the Java suffix then runs); nothing partial is returned.
//!
//! The decoded world buffers of the previous job are reused (one world per instance), so a job allocates nothing
//! proportional to the 3x3 window after the first.

use std::cell::RefCell;

use gaius_kernel_abi::{kind, KernelError, Status};
use gaius_worldgen::features::exec::kernel::{Kernel, Mode};
use gaius_worldgen::features::exec::diff::{wrap_checked_diff, wrap_checked_heightmaps};
use gaius_worldgen::features::exec::SnapshotWorld;

use crate::features_job::environment;
use crate::job::{read_ref, Cursor};

/// `run_features` job kind.
pub const KIND_RUN_FEATURES: u16 = kind::WORLDGEN_FAMILY | 0x07;

thread_local! {
    static WORLD: RefCell<Option<SnapshotWorld>> = const { RefCell::new(None) };
}

fn bad(message: impl Into<String>) -> KernelError {
    KernelError::new(Status::BadPayload, message)
}

/// Runs the job and returns the diff frame.
pub fn run_features(payload: &[u8]) -> Result<Vec<u8>, KernelError> {
    let mut cursor = Cursor::new(payload);
    let reference = read_ref(&mut cursor)?;
    let wire_mode = cursor.u8()?;
    let mode = match wire_mode {
        0 | 3 | 4 => Some(Mode::Strict),
        1 => Some(Mode::Partial),
        2 => None,
        other => return Err(bad(format!("unknown features mode {other}"))),
    };
    cursor.take(3)?;
    let length = cursor.u32()? as usize;
    let frame = cursor.take(length)?;
    if cursor.remaining() != 0 {
        return Err(bad("trailing bytes after the snapshot frame"));
    }
    let env = environment(&reference)?;
    let world = WORLD.with(|w| w.borrow_mut().take());
    let mut kernel = Kernel::with_world(&env, world);
    let result = match mode {
        Some(mode) => kernel.run(frame, mode, false).map(|o| o.diff),
        None => kernel
            .decode_only(frame)
            .map(|sections| (sections as u32).to_le_bytes().to_vec()),
    };
    let world = kernel.take_world();
    let result = result.map(|diff| {
        if let Some(world) = world.as_ref() {
            if wire_mode == 4 {
                return wrap_checked_diff(diff, world);
            }
            if wire_mode == 3 {
                return wrap_checked_heightmaps(diff, world);
            }
        }
        diff
    });
    WORLD.with(|w| *w.borrow_mut() = world);
    result.map_err(|e| bad(format!("features-declined:{e}")))
}

/// Drops the reusable world (native tests).
pub fn clear_world() {
    WORLD.with(|w| *w.borrow_mut() = None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::write_ref;
    use crate::placement_job::clear_cache;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/26.3/features/wp3");

    fn payload(image: &[u8], inline: bool, frame: &[u8], mode: u8) -> Vec<u8> {
        let mut p = Vec::new();
        write_ref(&mut p, 9, image, inline);
        p.extend_from_slice(&[mode, 0, 0, 0]);
        p.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        p.extend_from_slice(frame);
        p
    }

    fn keyed_payload(key: u32, image: &[u8], inline: bool, frame: &[u8], mode: u8) -> Vec<u8> {
        let mut payload = payload(image, inline, frame, mode);
        payload[..4].copy_from_slice(&key.to_le_bytes());
        payload
    }

    fn load(key: u32, image: &[u8]) {
        let mut reference = Vec::new();
        write_ref(&mut reference, key, image, true);
        crate::features_job::load_features(&reference).unwrap();
    }

    #[test]
    fn load_then_noninline_run_rejects_noncanonical_images_without_poisoning_cache() {
        clear_cache();
        clear_world();
        let image = std::fs::read(format!("{FIXTURES}/gfir-26.3.bin")).unwrap();
        crate::test_support::assert_canonical_gfir(&image);
        // Unknown sections are structurally valid, but their image hash is not production-canonical.
        let mut other = image.clone();
        let count = u32::from_le_bytes(other[8..12].try_into().unwrap());
        other[8..12].copy_from_slice(&(count + 1).to_le_bytes());
        other[12..16].copy_from_slice(&((image.len() + 8) as u32).to_le_bytes());
        other.extend_from_slice(b"XTRA");
        other.extend_from_slice(&0u32.to_le_bytes());
        gaius_worldgen::features::ir::refresh_digest(&mut other).unwrap();
        assert_ne!(crate::job::fnv1a64(&image), crate::job::fnv1a64(&other));
        let frame = std::fs::read(format!("{FIXTURES}/chunk-12345-0-0.fsn1")).unwrap();
        let missing = run_features(&keyed_payload(41, &image, false, &frame, 1)).unwrap_err();
        assert!(missing.message.starts_with("features-missing:"));
        load(41, &image);
        let actual = run_features(&keyed_payload(41, &image, false, &frame, 1)).unwrap();
        let inline = run_features(&keyed_payload(42, &image, true, &frame, 1)).unwrap();
        assert_eq!(actual, inline);
        assert!(run_features(&keyed_payload(43, &image, false, &frame, 1))
            .unwrap_err()
            .message
            .starts_with("features-missing:"));
        let rejected = run_features(&keyed_payload(41, &other, true, &frame, 2)).unwrap_err();
        assert_eq!(rejected.status, Status::BadPayload);
        assert!(
            rejected.message.contains("non-canonical 26.3 GFIR"),
            "{}",
            rejected.message
        );
        assert_eq!(
            run_features(&keyed_payload(41, &image, false, &frame, 1)).unwrap(),
            actual
        );
        // Reloading canonical content keeps the parsed image and its compiled execution view coherent.
        load(41, &image);
        assert_eq!(
            run_features(&keyed_payload(41, &image, false, &frame, 1)).unwrap(),
            actual
        );
        load(41, &image);
        assert_eq!(
            run_features(&keyed_payload(41, &image, false, &frame, 1)).unwrap(),
            actual
        );
        // Clearing either public test entry resets the same cache.
        crate::features_job::clear_cache();
        assert!(run_features(&keyed_payload(41, &image, false, &frame, 1))
            .unwrap_err()
            .message
            .starts_with("features-missing:"));
    }

    #[test]
    fn run_job_returns_the_diff_the_native_kernel_computes_and_reuses_the_world() {
        clear_cache();
        clear_world();
        let image = std::fs::read(format!("{FIXTURES}/gfir-26.3.bin")).unwrap();
        gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&image, "features job fixture");
        let frame = std::fs::read(format!("{FIXTURES}/chunk-12345-0-0.fsn1")).unwrap();
        let first = run_features(&payload(&image, true, &frame, 1)).unwrap();
        // the second job reuses both the image cache (no inline image) and the decoded world buffers
        let second = run_features(&payload(&image, false, &frame, 1)).unwrap();
        assert_eq!(first, second);
        assert!(first.len() > 1000);
        let strict = run_features(&payload(&image, false, &frame, 0)).unwrap();
        assert_eq!(strict, first);
        let hgv1 = run_features(&payload(&image, false, &frame, 3)).unwrap();
        assert_eq!(&hgv1[..4], b"HGV1");
        assert_eq!(&hgv1[12..], strict.as_slice());
        let hgv2 = run_features(&payload(&image, false, &frame, 4)).unwrap();
        assert_eq!(&hgv2[..4], b"HGV2");
        assert_eq!(u32::from_le_bytes(hgv2[12..16].try_into().unwrap()), 3);
        assert_eq!(&hgv2[16..], strict.as_slice());
        let e = run_features(&payload(&image, false, &frame[..frame.len() / 2], 1)).unwrap_err();
        assert!(format!("{e:?}").contains("features-declined"), "{e:?}");
        let e = run_features(&payload(&image, false, &frame, 7)).unwrap_err();
        assert!(format!("{e:?}").contains("unknown features mode"), "{e:?}");
    }

    #[cfg(feature = "features-kernel")]
    #[test]
    fn rejects_unregistered_valid_gfir_before_running_the_kernel() {
        clear_cache();
        clear_world();
        let image = crate::job::unregistered_valid_gfir();
        let frame = std::fs::read(format!("{FIXTURES}/chunk-12345-0-0.fsn1")).unwrap();
        let error = run_features(&payload(&image, true, &frame, 1)).unwrap_err();
        assert_eq!(error.status, gaius_kernel_abi::Status::BadPayload);
        assert!(error.message.contains("non-canonical 26.3 GFIR"), "{}", error.message);
    }
}
