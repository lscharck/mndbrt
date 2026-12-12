//! A small SIMD abstraction for the escape-time kernel.
//!
//! The kernel in [`crate::kernel`] is written once against the [`Lanes`]
//! trait. Each backend gives it eight `f64` lanes:
//!
//! * [`neon`]: Apple Silicon and other AArch64 CPUs. Four 128-bit
//!   `float64x2_t` registers per value, so each step has four independent
//!   dependency chains to fill the wide FP pipelines.
//! * [`avx2`]: x86-64 with AVX2 and FMA, picked at runtime. Two `__m256d` per value.
//! * [`portable`]: plain `[f64; 8]` arrays. The compiler auto-vectorizes them.
//!
//! [`Backend::best`] picks the fastest backend the running CPU supports.

pub mod portable;

#[cfg(target_arch = "aarch64")]
pub mod neon;

#[cfg(target_arch = "x86_64")]
pub mod avx2;

/// Number of pixels processed together by every backend.
pub const LANES: usize = 8;

/// Eight `f64` lanes plus the operations the Mandelbrot kernel needs.
///
/// All methods are `#[inline(always)]` in the implementations so that the
/// generic kernel collapses into straight-line vector code.
pub trait Lanes: Copy {
    type Mask: Copy;

    fn splat(v: f64) -> Self;
    fn load(src: &[f64; LANES]) -> Self;
    fn store(self, dst: &mut [f64; LANES]);

    fn add(self, o: Self) -> Self;
    fn sub(self, o: Self) -> Self;
    fn mul(self, o: Self) -> Self;
    /// `self * b + c`, fused where the hardware supports it.
    fn mul_add(self, b: Self, c: Self) -> Self;
    fn abs(self) -> Self;
    fn min(self, o: Self) -> Self;

    fn lt(self, o: Self) -> Self::Mask;
    fn and(a: Self::Mask, b: Self::Mask) -> Self::Mask;
    /// `a & !b`
    fn and_not(a: Self::Mask, b: Self::Mask) -> Self::Mask;
    fn any(m: Self::Mask) -> bool;
    /// Per lane: `m ? a : b`.
    fn select(m: Self::Mask, a: Self, b: Self) -> Self;
}

/// Which implementation of the escape-time loop to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// One pixel at a time, no explicit SIMD. Used as a reference and baseline.
    Scalar,
    /// Eight lanes on plain arrays, auto-vectorized.
    Portable,
    #[cfg(target_arch = "aarch64")]
    Neon,
    #[cfg(target_arch = "x86_64")]
    Avx2,
}

impl Backend {
    /// The fastest backend available on this CPU.
    pub fn best() -> Self {
        #[cfg(target_arch = "aarch64")]
        {
            // NEON (Advanced SIMD) is mandatory on AArch64.
            Backend::Neon
        }
        #[cfg(target_arch = "x86_64")]
        {
            if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
                return Backend::Avx2;
            }
            Backend::Portable
        }
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        {
            Backend::Portable
        }
    }

    /// Every backend this CPU can run, fastest last.
    pub fn available() -> Vec<Self> {
        let mut v = vec![Backend::Scalar, Backend::Portable];
        #[cfg(target_arch = "aarch64")]
        v.push(Backend::Neon);
        #[cfg(target_arch = "x86_64")]
        if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
            v.push(Backend::Avx2);
        }
        v
    }

    pub fn name(self) -> &'static str {
        match self {
            Backend::Scalar => "scalar",
            Backend::Portable => "portable",
            #[cfg(target_arch = "aarch64")]
            Backend::Neon => "neon",
            #[cfg(target_arch = "x86_64")]
            Backend::Avx2 => "avx2",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::available().into_iter().find(|b| b.name() == s)
    }
}
