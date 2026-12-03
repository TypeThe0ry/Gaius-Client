//! wasm32 entry points for `gaius-worldgen`, framed by `gaius-kernel-abi`.
//!
//! Exports (wasm32 only): `memory`, `alloc`, `dealloc`, `release`,
//! `gaius_abi_version`, and one `run_<kind>` per job:
//!
//! | export               | job kind | payload (see [`job`])                     |
//! | -------------------- | -------- | ----------------------------------------- |
//! | `run_load_generator` | `0x0401` | generator IR, memory budget               |
//! | `run_biomes`         | `0x0402` | chunk position                            |
//! | `run_terrain`        | `0x0403` | chunk position, flags, beardifier inputs, neighbour biomes |
//! | `run_surface`        | `0x0404` | a filled chunk to run the surface rules on, neighbour biomes |
//!
//! Generators stay loaded in the instance between jobs; `reset` is not
//! exported, so the kernel worker keeps the instance (and the generators) alive.
//! Two builds exist (`port/native/build-worldgen-wasm.sh`): `simd128` and a
//! baseline without it; the page picks one by feature detection.

#[cfg(feature = "features-kernel")]
pub mod features_job;
pub mod job;
pub mod ore_job;
#[cfg(feature = "features-kernel")]
pub mod placement_job;
#[cfg(feature = "features-kernel")]
pub mod run_features_job;

#[cfg(any(target_arch = "wasm32", feature = "native-host"))]
mod exports {
    use super::job;
    use gaius_kernel_abi::{job_bytes, run_kernel};

    gaius_kernel_abi::export_runtime!();

    /// # Safety
    /// The buffer must be an allocation returned by this runtime.
    #[no_mangle]
    pub unsafe extern "C" fn run_ore(ptr: *const u8, len: u32) -> *mut u8 {
        let bytes = unsafe { job_bytes(ptr, len) };
        run_kernel(bytes, gaius_kernel_abi::kind::ORE, super::ore_job::run)
    }

    /// # Safety
    /// `ptr` and `len` must describe a job buffer obtained from `alloc`.
    #[cfg(feature = "features-kernel")]
    #[no_mangle]
    pub unsafe extern "C" fn run_load_features(ptr: *const u8, len: u32) -> *mut u8 {
        // SAFETY: forwarded from the caller.
        let bytes = unsafe { job_bytes(ptr, len) };
        run_kernel(
            bytes,
            gaius_kernel_abi::kind::LOAD_FEATURES,
            super::features_job::load_features,
        )
    }

    /// # Safety
    /// `ptr` and `len` must describe a job buffer obtained from `alloc`.
    #[cfg(feature = "features-kernel")]
    #[no_mangle]
    pub unsafe extern "C" fn run_placement(ptr: *const u8, len: u32) -> *mut u8 {
        // SAFETY: forwarded from the caller.
        let bytes = unsafe { job_bytes(ptr, len) };
        run_kernel(
            bytes,
            super::placement_job::KIND_RUN_PLACEMENT,
            super::placement_job::run_placement,
        )
    }

    /// # Safety
    /// `ptr` and `len` must describe a job buffer obtained from `alloc`.
    #[cfg(feature = "features-kernel")]
    #[no_mangle]
    pub unsafe extern "C" fn run_features(ptr: *const u8, len: u32) -> *mut u8 {
        // SAFETY: forwarded from the caller.
        let bytes = unsafe { job_bytes(ptr, len) };
        run_kernel(
            bytes,
            super::run_features_job::KIND_RUN_FEATURES,
            super::run_features_job::run_features,
        )
    }

    /// # Safety
    /// `ptr` and `len` must describe a job buffer obtained from `alloc`.
    #[no_mangle]
    pub unsafe extern "C" fn run_load_generator(ptr: *const u8, len: u32) -> *mut u8 {
        // SAFETY: forwarded from the caller.
        let bytes = unsafe { job_bytes(ptr, len) };
        run_kernel(bytes, job::KIND_LOAD_GENERATOR, job::load_generator)
    }

    /// # Safety
    /// `ptr` and `len` must describe a job buffer obtained from `alloc`.
    #[no_mangle]
    pub unsafe extern "C" fn run_biomes(ptr: *const u8, len: u32) -> *mut u8 {
        // SAFETY: forwarded from the caller.
        let bytes = unsafe { job_bytes(ptr, len) };
        run_kernel(bytes, job::KIND_BIOMES, job::biomes)
    }

    /// # Safety
    /// `ptr` and `len` must describe a job buffer obtained from `alloc`.
    #[no_mangle]
    pub unsafe extern "C" fn run_terrain(ptr: *const u8, len: u32) -> *mut u8 {
        // SAFETY: forwarded from the caller.
        let bytes = unsafe { job_bytes(ptr, len) };
        run_kernel(bytes, job::KIND_TERRAIN, job::terrain)
    }

    /// # Safety
    /// `ptr` and `len` must describe a job buffer obtained from `alloc`.
    #[no_mangle]
    pub unsafe extern "C" fn run_surface(ptr: *const u8, len: u32) -> *mut u8 {
        // SAFETY: forwarded from the caller.
        let bytes = unsafe { job_bytes(ptr, len) };
        run_kernel(bytes, job::KIND_SURFACE, job::surface)
    }
}

#[cfg(all(test, feature = "features-kernel"))]
pub(crate) mod test_support {
    use std::io::Write;
    use std::process::{Command, Stdio};

    pub fn assert_canonical_gfir(bytes: &[u8]) {
        let mut child = Command::new("sha256sum")
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("sha256sum is required to verify the canonical GFIR fixture");
        child
            .stdin
            .take()
            .expect("hash stdin")
            .write_all(bytes)
            .expect("write GFIR bytes");
        let output = child.wait_with_output().expect("wait for sha256sum");
        assert!(output.status.success(), "sha256sum failed");
        let actual = String::from_utf8(output.stdout).expect("sha256sum output is UTF-8");
        assert_eq!(
            actual.split_whitespace().next(),
            Some("4925c953056aa02e10642d94ed0bd9a6286f0d59d310dcbd304e3c64c45b1117"),
            "canonical GFIR changed; regenerate it from vanilla and update the expected hash"
        );
    }
}
