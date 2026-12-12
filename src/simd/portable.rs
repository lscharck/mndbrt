//! Portable eight-lane backend on plain arrays.

use super::{LANES, Lanes};

#[derive(Clone, Copy)]
pub struct F64x8(pub [f64; LANES]);

#[inline(always)]
fn map2(a: [f64; LANES], b: [f64; LANES], f: impl Fn(f64, f64) -> f64) -> [f64; LANES] {
    std::array::from_fn(|i| f(a[i], b[i]))
}

impl Lanes for F64x8 {
    type Mask = [bool; LANES];

    #[inline(always)]
    fn splat(v: f64) -> Self {
        F64x8([v; LANES])
    }
    #[inline(always)]
    fn load(src: &[f64; LANES]) -> Self {
        F64x8(*src)
    }
    #[inline(always)]
    fn store(self, dst: &mut [f64; LANES]) {
        *dst = self.0;
    }
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        F64x8(map2(self.0, o.0, |a, b| a + b))
    }
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        F64x8(map2(self.0, o.0, |a, b| a - b))
    }
    #[inline(always)]
    fn mul(self, o: Self) -> Self {
        F64x8(map2(self.0, o.0, |a, b| a * b))
    }
    #[inline(always)]
    fn mul_add(self, b: Self, c: Self) -> Self {
        // Unfused on purpose: `f64::mul_add` becomes a libm call on CPUs
        // without FMA.
        self.mul(b).add(c)
    }
    #[inline(always)]
    fn abs(self) -> Self {
        F64x8(self.0.map(f64::abs))
    }
    #[inline(always)]
    fn min(self, o: Self) -> Self {
        F64x8(map2(self.0, o.0, |a, b| if a < b { a } else { b }))
    }
    #[inline(always)]
    fn lt(self, o: Self) -> Self::Mask {
        std::array::from_fn(|i| self.0[i] < o.0[i])
    }
    #[inline(always)]
    fn and(a: Self::Mask, b: Self::Mask) -> Self::Mask {
        std::array::from_fn(|i| a[i] & b[i])
    }
    #[inline(always)]
    fn and_not(a: Self::Mask, b: Self::Mask) -> Self::Mask {
        std::array::from_fn(|i| a[i] & !b[i])
    }
    #[inline(always)]
    fn any(m: Self::Mask) -> bool {
        m.iter().fold(false, |acc, &x| acc | x)
    }
    #[inline(always)]
    fn select(m: Self::Mask, a: Self, b: Self) -> Self {
        F64x8(std::array::from_fn(|i| if m[i] { a.0[i] } else { b.0[i] }))
    }
}
