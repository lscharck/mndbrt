//! x86-64 AVX2 + FMA backend: two `__m256d` per value (eight lanes).
//!
//! A value of [`F64x4x2`] must only be created inside a function compiled
//! with `#[target_feature(enable = "avx2,fma")]` and reached only after
//! runtime detection; see [`crate::kernel`].

#![allow(unused_unsafe)]

use super::{LANES, Lanes};
use core::arch::x86_64::*;

#[derive(Clone, Copy)]
pub struct F64x4x2([__m256d; 2]);

impl Lanes for F64x4x2 {
    type Mask = [__m256d; 2];

    #[inline(always)]
    fn splat(v: f64) -> Self {
        let r = unsafe { _mm256_set1_pd(v) };
        F64x4x2([r, r])
    }
    #[inline(always)]
    fn load(src: &[f64; LANES]) -> Self {
        let p = src.as_ptr();
        // SAFETY: eight f64s, two unaligned loads of four.
        unsafe { F64x4x2([_mm256_loadu_pd(p), _mm256_loadu_pd(p.add(4))]) }
    }
    #[inline(always)]
    fn store(self, dst: &mut [f64; LANES]) {
        let p = dst.as_mut_ptr();
        // SAFETY: eight f64s, two unaligned stores of four.
        unsafe {
            _mm256_storeu_pd(p, self.0[0]);
            _mm256_storeu_pd(p.add(4), self.0[1]);
        }
    }
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        unsafe {
            F64x4x2([
                _mm256_add_pd(self.0[0], o.0[0]),
                _mm256_add_pd(self.0[1], o.0[1]),
            ])
        }
    }
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        unsafe {
            F64x4x2([
                _mm256_sub_pd(self.0[0], o.0[0]),
                _mm256_sub_pd(self.0[1], o.0[1]),
            ])
        }
    }
    #[inline(always)]
    fn mul(self, o: Self) -> Self {
        unsafe {
            F64x4x2([
                _mm256_mul_pd(self.0[0], o.0[0]),
                _mm256_mul_pd(self.0[1], o.0[1]),
            ])
        }
    }
    #[inline(always)]
    fn mul_add(self, b: Self, c: Self) -> Self {
        unsafe {
            F64x4x2([
                _mm256_fmadd_pd(self.0[0], b.0[0], c.0[0]),
                _mm256_fmadd_pd(self.0[1], b.0[1], c.0[1]),
            ])
        }
    }
    #[inline(always)]
    fn abs(self) -> Self {
        unsafe {
            let sign = _mm256_set1_pd(-0.0);
            F64x4x2([
                _mm256_andnot_pd(sign, self.0[0]),
                _mm256_andnot_pd(sign, self.0[1]),
            ])
        }
    }
    #[inline(always)]
    fn min(self, o: Self) -> Self {
        unsafe {
            F64x4x2([
                _mm256_min_pd(self.0[0], o.0[0]),
                _mm256_min_pd(self.0[1], o.0[1]),
            ])
        }
    }
    #[inline(always)]
    fn lt(self, o: Self) -> Self::Mask {
        unsafe {
            [
                _mm256_cmp_pd::<_CMP_LT_OQ>(self.0[0], o.0[0]),
                _mm256_cmp_pd::<_CMP_LT_OQ>(self.0[1], o.0[1]),
            ]
        }
    }
    #[inline(always)]
    fn and(a: Self::Mask, b: Self::Mask) -> Self::Mask {
        unsafe { [_mm256_and_pd(a[0], b[0]), _mm256_and_pd(a[1], b[1])] }
    }
    #[inline(always)]
    fn and_not(a: Self::Mask, b: Self::Mask) -> Self::Mask {
        // _mm256_andnot_pd(x, y) = !x & y
        unsafe { [_mm256_andnot_pd(b[0], a[0]), _mm256_andnot_pd(b[1], a[1])] }
    }
    #[inline(always)]
    fn any(m: Self::Mask) -> bool {
        unsafe { _mm256_movemask_pd(_mm256_or_pd(m[0], m[1])) != 0 }
    }
    #[inline(always)]
    fn select(m: Self::Mask, a: Self, b: Self) -> Self {
        unsafe {
            F64x4x2([
                _mm256_blendv_pd(b.0[0], a.0[0], m[0]),
                _mm256_blendv_pd(b.0[1], a.0[1], m[1]),
            ])
        }
    }
}
