//! AArch64 NEON backend (Apple M-series, Graviton, ...).
//!
//! One value is four `float64x2_t` registers (eight lanes). Apple's
//! performance cores have four 128-bit FP/SIMD pipes with a latency of
//! about 3-4 cycles, so four independent chains per operation keep them
//! busy, where a single `float64x2_t` would stall on its own dependencies.
//!
//! NEON is part of the AArch64 baseline, so no runtime detection is needed.

#![allow(unused_unsafe)]

use super::{LANES, Lanes};
use core::arch::aarch64::*;

#[derive(Clone, Copy)]
pub struct F64x2x4([float64x2_t; 4]);

#[derive(Clone, Copy)]
pub struct MaskX4([uint64x2_t; 4]);

macro_rules! lanewise {
    ($f:ident, $a:expr, $b:expr) => {{
        let (a, b) = ($a, $b);
        unsafe {
            [
                $f(a[0], b[0]),
                $f(a[1], b[1]),
                $f(a[2], b[2]),
                $f(a[3], b[3]),
            ]
        }
    }};
}

impl Lanes for F64x2x4 {
    type Mask = MaskX4;

    #[inline(always)]
    fn splat(v: f64) -> Self {
        let r = unsafe { vdupq_n_f64(v) };
        F64x2x4([r; 4])
    }
    #[inline(always)]
    fn load(src: &[f64; LANES]) -> Self {
        let p = src.as_ptr();
        // SAFETY: `src` holds exactly eight f64s; each load reads two.
        unsafe {
            F64x2x4([
                vld1q_f64(p),
                vld1q_f64(p.add(2)),
                vld1q_f64(p.add(4)),
                vld1q_f64(p.add(6)),
            ])
        }
    }
    #[inline(always)]
    fn store(self, dst: &mut [f64; LANES]) {
        let p = dst.as_mut_ptr();
        // SAFETY: `dst` holds exactly eight f64s; each store writes two.
        unsafe {
            vst1q_f64(p, self.0[0]);
            vst1q_f64(p.add(2), self.0[1]);
            vst1q_f64(p.add(4), self.0[2]);
            vst1q_f64(p.add(6), self.0[3]);
        }
    }
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        F64x2x4(lanewise!(vaddq_f64, self.0, o.0))
    }
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        F64x2x4(lanewise!(vsubq_f64, self.0, o.0))
    }
    #[inline(always)]
    fn mul(self, o: Self) -> Self {
        F64x2x4(lanewise!(vmulq_f64, self.0, o.0))
    }
    #[inline(always)]
    fn mul_add(self, b: Self, c: Self) -> Self {
        // vfmaq_f64(a, b, c) = a + b * c
        let (s, b, c) = (self.0, b.0, c.0);
        unsafe {
            F64x2x4([
                vfmaq_f64(c[0], s[0], b[0]),
                vfmaq_f64(c[1], s[1], b[1]),
                vfmaq_f64(c[2], s[2], b[2]),
                vfmaq_f64(c[3], s[3], b[3]),
            ])
        }
    }
    #[inline(always)]
    fn abs(self) -> Self {
        let s = self.0;
        unsafe {
            F64x2x4([
                vabsq_f64(s[0]),
                vabsq_f64(s[1]),
                vabsq_f64(s[2]),
                vabsq_f64(s[3]),
            ])
        }
    }
    #[inline(always)]
    fn min(self, o: Self) -> Self {
        F64x2x4(lanewise!(vminq_f64, self.0, o.0))
    }
    #[inline(always)]
    fn lt(self, o: Self) -> MaskX4 {
        MaskX4(lanewise!(vcltq_f64, self.0, o.0))
    }
    #[inline(always)]
    fn and(a: MaskX4, b: MaskX4) -> MaskX4 {
        MaskX4(lanewise!(vandq_u64, a.0, b.0))
    }
    #[inline(always)]
    fn and_not(a: MaskX4, b: MaskX4) -> MaskX4 {
        // vbicq_u64(x, y) = x & !y
        MaskX4(lanewise!(vbicq_u64, a.0, b.0))
    }
    #[inline(always)]
    fn any(m: MaskX4) -> bool {
        unsafe {
            let o = vorrq_u64(vorrq_u64(m.0[0], m.0[1]), vorrq_u64(m.0[2], m.0[3]));
            vmaxvq_u32(vreinterpretq_u32_u64(o)) != 0
        }
    }
    #[inline(always)]
    fn select(m: MaskX4, a: Self, b: Self) -> Self {
        let (m, a, b) = (m.0, a.0, b.0);
        unsafe {
            F64x2x4([
                vbslq_f64(m[0], a[0], b[0]),
                vbslq_f64(m[1], a[1], b[1]),
                vbslq_f64(m[2], a[2], b[2]),
                vbslq_f64(m[3], a[3], b[3]),
            ])
        }
    }
}
