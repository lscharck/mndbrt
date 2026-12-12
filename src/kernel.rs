//! The escape-time iteration, `z -> z^2 + c`, with its derivative.
//!
//! For each pixel the kernel records how many iterations it took to escape,
//! and the final `z` and `dz/dc`. The colouring stage needs all three:
//! the count and `|z|` for the smooth dwell, the angle of `z` for the
//! checkerboard, and `|z| / |dz|` for the distance estimate.

use crate::simd::{Backend, LANES, Lanes};

/// Output of the kernel for one row of pixels (structure of arrays).
#[derive(Default, Clone)]
pub struct Row {
    /// Iterations before escape; equal to `max_iter` for points that never escaped.
    pub n: Vec<u32>,
    pub zr: Vec<f64>,
    pub zi: Vec<f64>,
    pub dzr: Vec<f64>,
    pub dzi: Vec<f64>,
}

impl Row {
    pub fn resize(&mut self, len: usize) {
        self.n.resize(len, 0);
        self.zr.resize(len, 0.0);
        self.zi.resize(len, 0.0);
        self.dzr.resize(len, 0.0);
        self.dzi.resize(len, 0.0);
    }
}

/// True when `c` lies in the main cardioid or the period-2 bulb. Those
/// points never escape, so skipping them saves `max_iter` iterations each,
/// a large share of the work in views that show the whole set.
#[inline(always)]
pub fn in_main_bulbs(cr: f64, ci: f64) -> bool {
    let ci2 = ci * ci;
    let xq = cr - 0.25;
    let q = xq * xq + ci2;
    if q * (q + xq) <= 0.25 * ci2 {
        return true;
    }
    let xp = cr + 1.0;
    xp * xp + ci2 <= 0.0625
}

/// Iterate one row of pixels sharing the imaginary part `ci`.
///
/// `bailout2` is the squared escape radius.
pub fn iterate_row(
    backend: Backend,
    cr: &[f64],
    ci: f64,
    max_iter: u32,
    bailout2: f64,
    out: &mut Row,
) {
    out.resize(cr.len());
    match backend {
        Backend::Scalar => scalar_row(cr, ci, max_iter, bailout2, out),
        Backend::Portable => {
            generic_row::<crate::simd::portable::F64x8>(cr, ci, max_iter, bailout2, out)
        }
        #[cfg(target_arch = "aarch64")]
        Backend::Neon => generic_row::<crate::simd::neon::F64x2x4>(cr, ci, max_iter, bailout2, out),
        #[cfg(target_arch = "x86_64")]
        Backend::Avx2 => {
            assert!(std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma"));
            // SAFETY: the CPU features were checked just above.
            unsafe { avx2_row(cr, ci, max_iter, bailout2, out) }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn avx2_row(cr: &[f64], ci: f64, max_iter: u32, bailout2: f64, out: &mut Row) {
    generic_row::<crate::simd::avx2::F64x4x2>(cr, ci, max_iter, bailout2, out)
}

/// One pixel at a time: the reference the SIMD backends are tested against.
fn scalar_row(cr: &[f64], ci: f64, max_iter: u32, bailout2: f64, out: &mut Row) {
    for (i, &cr) in cr.iter().enumerate() {
        let (mut zr, mut zi, mut dzr, mut dzi) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut n = 0;
        if in_main_bulbs(cr, ci) {
            n = max_iter;
        }
        while n < max_iter && zr * zr + zi * zi < bailout2 {
            // dz' = 2 z dz + 1
            let ndzr = 2.0 * (zr * dzr - zi * dzi) + 1.0;
            let ndzi = 2.0 * (zr * dzi + zi * dzr);
            // z' = z^2 + c
            let nzr = zr * zr - zi * zi + cr;
            let nzi = 2.0 * zr * zi + ci;
            (zr, zi, dzr, dzi) = (nzr, nzi, ndzr, ndzi);
            n += 1;
        }
        out.n[i] = n;
        out.zr[i] = zr;
        out.zi[i] = zi;
        out.dzr[i] = dzr;
        out.dzi[i] = dzi;
    }
}

#[inline(always)]
fn generic_row<L: Lanes>(cr: &[f64], ci: f64, max_iter: u32, bailout2: f64, out: &mut Row) {
    let len = cr.len();
    let mut start = 0;
    while start < len {
        let take = LANES.min(len - start);
        // Pad the last chunk with copies of its final pixel.
        let mut c = [cr[len - 1]; LANES];
        c[..take].copy_from_slice(&cr[start..start + take]);

        let r = chunk::<L>(&c, ci, max_iter, bailout2);

        for k in 0..take {
            out.n[start + k] = r.n[k] as u32;
            out.zr[start + k] = r.zr[k];
            out.zi[start + k] = r.zi[k];
            out.dzr[start + k] = r.dzr[k];
            out.dzi[start + k] = r.dzi[k];
        }
        start += take;
    }
}

struct ChunkOut {
    n: [f64; LANES],
    zr: [f64; LANES],
    zi: [f64; LANES],
    dzr: [f64; LANES],
    dzi: [f64; LANES],
}

/// Iterations run between escape checks on the fast path.
const BATCH: u32 = 8;

#[derive(Clone, Copy)]
struct State<L> {
    zr: L,
    zi: L,
    dzr: L,
    dzi: L,
}

/// One unmasked step for every lane: `dz' = 2 z dz + 1`, `z' = z^2 + c`.
#[inline(always)]
fn step<L: Lanes>(s: State<L>, cr: L, ci: L, one: L, two: L) -> State<L> {
    let tr = s.zr.mul(s.dzr).sub(s.zi.mul(s.dzi));
    let ti = s.zr.mul_add(s.dzi, s.zi.mul(s.dzr));
    State {
        dzr: two.mul_add(tr, one),
        dzi: two.mul(ti),
        zr: s.zr.mul(s.zr).sub(s.zi.mul(s.zi)).add(cr),
        zi: s.zr.add(s.zr).mul_add(s.zi, ci),
    }
}

#[inline(always)]
fn select<L: Lanes>(m: L::Mask, a: State<L>, b: State<L>) -> State<L> {
    State {
        zr: L::select(m, a.zr, b.zr),
        zi: L::select(m, a.zi, b.zi),
        dzr: L::select(m, a.dzr, b.dzr),
        dzi: L::select(m, a.dzi, b.dzi),
    }
}

#[inline(always)]
fn radius2<L: Lanes>(s: &State<L>) -> L {
    s.zr.mul(s.zr).add(s.zi.mul(s.zi))
}

/// Iterate eight pixels to escape or `max_iter`.
///
/// Fast path: run `BATCH` steps with no per-step masking, then check. Once
/// `|z|` passes the escape radius (at least 2) it never comes back, so a
/// lane that is inside after the batch was inside at every step of it. If
/// any lane escaped during the batch, the batch is discarded and redone one
/// masked step at a time to find the exact escape iteration and final `z`.
/// Lanes that escaped earlier still compute in the batch (and may overflow
/// to inf or NaN), but their saved values are kept by the final select.
#[inline(always)]
fn chunk<L: Lanes>(c: &[f64; LANES], ci: f64, max_iter: u32, bailout2: f64) -> ChunkOut {
    let maxf = max_iter as f64;

    // Points inside the main bulbs start "finished" with n = max_iter.
    let mut n0 = [0.0; LANES];
    for k in 0..LANES {
        if in_main_bulbs(c[k], ci) {
            n0[k] = maxf;
        }
    }

    let cr = L::load(c);
    let ci = L::splat(ci);
    let one = L::splat(1.0);
    let zero = L::splat(0.0);
    let two = L::splat(2.0);
    let batch = L::splat(BATCH as f64);
    let b2 = L::splat(bailout2);

    let mut n = L::load(&n0);
    let mut active = n.lt(L::splat(maxf));
    let mut s = State {
        zr: zero,
        zi: zero,
        dzr: zero,
        dzi: zero,
    };

    let mut i = 0;
    'outer: while i < max_iter {
        if !L::any(active) {
            break;
        }

        if max_iter - i >= BATCH {
            let mut t = s;
            for _ in 0..BATCH {
                t = step(t, cr, ci, one, two);
            }
            let inside = radius2(&t).lt(b2);
            if !L::any(L::and_not(active, inside)) {
                s = select(active, t, s);
                n = L::select(active, n.add(batch), n);
                i += BATCH;
                continue;
            }
        }

        // Slow path: one masked step at a time.
        for _ in 0..BATCH.min(max_iter - i) {
            active = L::and(active, radius2(&s).lt(b2));
            if !L::any(active) {
                break 'outer;
            }
            s = select(active, step(s, cr, ci, one, two), s);
            n = n.add(L::select(active, one, zero));
            i += 1;
        }
    }

    let mut o = ChunkOut {
        n: [0.0; LANES],
        zr: [0.0; LANES],
        zi: [0.0; LANES],
        dzr: [0.0; LANES],
        dzi: [0.0; LANES],
    };
    n.store(&mut o.n);
    s.zr.store(&mut o.zr);
    s.zi.store(&mut o.zi);
    s.dzr.store(&mut o.dzr);
    s.dzi.store(&mut o.dzi);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(backend: Backend, ci: f64, max_iter: u32) -> Row {
        let cr: Vec<f64> = (0..203).map(|i| -2.2 + i as f64 * 0.0141).collect();
        let mut r = Row::default();
        iterate_row(backend, &cr, ci, max_iter, 4.0, &mut r);
        r
    }

    #[test]
    fn backends_agree_with_scalar() {
        for backend in Backend::available() {
            // Portable does the same operations in the same order as the
            // scalar loop, so it must match bit for bit. NEON and AVX2 use
            // fused multiply-add, which rounds differently; near the
            // boundary the orbit is chaotic and that difference can grow,
            // so for those allow a small share of pixels to differ.
            let exact = backend == Backend::Portable;
            let (mut total, mut differ) = (0, 0);
            for j in 0..60 {
                let ci = -1.3 + j as f64 * 0.0437;
                let a = row(Backend::Scalar, ci, 500);
                let b = row(backend, ci, 500);
                for k in 0..a.n.len() {
                    total += 1;
                    let tol = if exact {
                        0.0
                    } else {
                        1e-9 * (1.0 + a.zr[k].abs() + a.zi[k].abs())
                    };
                    let same = a.n[k] == b.n[k]
                        && (a.zr[k] - b.zr[k]).abs() <= tol
                        && (a.zi[k] - b.zi[k]).abs() <= tol;
                    if !same {
                        assert!(!exact, "{backend:?} differs at row {j}, pixel {k}");
                        differ += 1;
                    }
                }
            }
            assert!(
                differ * 100 < total,
                "{backend:?}: {differ}/{total} pixels differ"
            );
            println!("{backend:?}: {differ}/{total} pixels differ from scalar");
        }
    }

    #[test]
    fn known_points() {
        for backend in Backend::available() {
            let mut r = Row::default();
            // 0 and -1 are in the set; 1 goes 0, 1, 2 and stops once |z| reaches 2.
            iterate_row(backend, &[0.0, -1.0, 1.0, 0.3], 0.0, 100, 4.0, &mut r);
            assert_eq!(r.n[0], 100, "{backend:?}");
            assert_eq!(r.n[1], 100, "{backend:?}");
            assert_eq!(r.n[2], 2, "{backend:?}");
            assert!(r.n[3] < 100, "{backend:?}");
        }
    }
}
