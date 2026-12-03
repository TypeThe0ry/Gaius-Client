//! mirror-of: java.lang.Math
//! Scalar host-math calls shared by native feature tests and the browser kernel.

/// Calls the browser host for transcendental operations in the wasm build and the
/// fdlibm-derived implementation in native builds.
pub trait HostMath {
    fn sin(value: f64) -> f64;
    fn cos(value: f64) -> f64;
    fn pow(base: f64, exponent: f64) -> f64;
    fn log(value: f64) -> f64;
    fn log1p(value: f64) -> f64;
    fn sqrt(value: f64) -> f64;
}

/// Zero-sized facade used by feature implementations without generic math plumbing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Math;

impl HostMath for Math {
    #[inline(always)]
    fn sin(value: f64) -> f64 {
        platform::sin(value)
    }

    #[inline(always)]
    fn cos(value: f64) -> f64 {
        platform::cos(value)
    }

    #[inline(always)]
    fn pow(base: f64, exponent: f64) -> f64 {
        platform::pow(base, exponent)
    }

    #[inline(always)]
    fn log(value: f64) -> f64 {
        platform::log(value)
    }

    #[inline(always)]
    fn log1p(value: f64) -> f64 {
        platform::log1p(value)
    }

    #[inline(always)]
    fn sqrt(value: f64) -> f64 {
        platform::sqrt(value)
    }
}

impl Math {
    #[inline(always)]
    pub fn sin(value: f64) -> f64 {
        <Self as HostMath>::sin(value)
    }
    #[inline(always)]
    pub fn cos(value: f64) -> f64 {
        <Self as HostMath>::cos(value)
    }
    #[inline(always)]
    pub fn pow(base: f64, exponent: f64) -> f64 {
        <Self as HostMath>::pow(base, exponent)
    }
    #[inline(always)]
    pub fn log(value: f64) -> f64 {
        <Self as HostMath>::log(value)
    }
    #[inline(always)]
    pub fn log1p(value: f64) -> f64 {
        <Self as HostMath>::log1p(value)
    }
    #[inline(always)]
    pub fn sqrt(value: f64) -> f64 {
        <Self as HostMath>::sqrt(value)
    }
}

#[cfg(all(target_arch = "wasm32", feature = "host-math"))]
mod platform {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        #[link_name = "math_sin"]
        fn host_sin(value: f64) -> f64;
        #[link_name = "math_cos"]
        fn host_cos(value: f64) -> f64;
        #[link_name = "math_pow"]
        fn host_pow(base: f64, exponent: f64) -> f64;
        #[link_name = "math_log"]
        fn host_log(value: f64) -> f64;
        #[link_name = "math_log1p"]
        fn host_log1p(value: f64) -> f64;
    }

    #[inline(always)]
    pub(super) fn sin(value: f64) -> f64 {
        unsafe { host_sin(value) }
    }
    #[inline(always)]
    pub(super) fn cos(value: f64) -> f64 {
        unsafe { host_cos(value) }
    }
    #[inline(always)]
    pub(super) fn pow(base: f64, exponent: f64) -> f64 {
        unsafe { host_pow(base, exponent) }
    }
    #[inline(always)]
    pub(super) fn log(value: f64) -> f64 {
        unsafe { host_log(value) }
    }
    #[inline(always)]
    pub(super) fn log1p(value: f64) -> f64 {
        unsafe { host_log1p(value) }
    }
    #[inline(always)]
    pub(super) fn sqrt(value: f64) -> f64 {
        crate::features::fdlibm::sqrt(value)
    }
}

#[cfg(not(all(target_arch = "wasm32", feature = "host-math")))]
mod platform {
    #[inline(always)]
    pub(super) fn sin(value: f64) -> f64 {
        crate::features::fdlibm::sin(value)
    }
    #[inline(always)]
    pub(super) fn cos(value: f64) -> f64 {
        crate::features::fdlibm::cos(value)
    }
    #[inline(always)]
    pub(super) fn pow(base: f64, exponent: f64) -> f64 {
        crate::features::fdlibm::pow(base, exponent)
    }
    #[inline(always)]
    pub(super) fn log(value: f64) -> f64 {
        crate::features::fdlibm::log(value)
    }
    #[inline(always)]
    pub(super) fn log1p(value: f64) -> f64 {
        crate::features::fdlibm::log1p(value)
    }
    #[inline(always)]
    pub(super) fn sqrt(value: f64) -> f64 {
        crate::features::fdlibm::sqrt(value)
    }
}

#[cfg(test)]
mod tests {
    use super::{HostMath, Math};

    #[test]
    fn facade_matches_fdlibm_in_native_tests() {
        for value in [-3.0, -0.0, 0.0, 0.25, 2.0, 100.0] {
            assert_eq!(
                Math::sin(value).to_bits(),
                crate::features::fdlibm::sin(value).to_bits()
            );
            assert_eq!(
                <Math as HostMath>::cos(value).to_bits(),
                crate::features::fdlibm::cos(value).to_bits()
            );
        }
        assert_eq!(Math::pow(2.0, 8.0), 256.0);
        assert_eq!(Math::log(1.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(Math::log1p(0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(Math::sqrt(4.0), 2.0);
    }
}
