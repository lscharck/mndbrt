//! Colouring: turn the kernel's per-pixel results into RGB.
//!
//! Most palettes start from the *continuous dwell* `nu`, the escape count
//! with the fractional part restored from how far past the escape radius
//! the orbit landed, so colours blend smoothly instead of in bands. Many
//! also use the *distance estimate*: how many pixels the point is from
//! the set, which brings out the thin filaments.

use std::f64::consts::{LN_2, TAU};

/// Squared escape radius used for every palette. A large radius makes the
/// continuous dwell and the distance estimate accurate; it costs only a
/// few extra iterations per pixel.
pub const BAILOUT2: f64 = 256.0 * 256.0;

/// Colour scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    /// Continuous dwell through a cosine gradient, darkened near the boundary.
    Smooth,
    /// The original program's scheme (after mrob.com): log-scaled dwell on
    /// ten colour wheels, alternating stripes, a checkerboard from the
    /// angle of z, and brightness from the distance estimate.
    #[default]
    Distance,
    /// Navy, sky blue, white, gold and black: the familiar fractal gradient.
    Classic,
    /// Black-body ramp from deep red to white heat.
    Fire,
    /// Neon filaments glowing on black.
    Electric,
    /// Binary decomposition: cells split by dwell bands and the sign of
    /// Im z, which shows the external rays as a tiled pattern.
    Tiles,
    /// Orbit trap (Pickover stalks): how close the orbit came to the axes.
    /// Colours the inside of the set too.
    Stalks,
    /// Black-and-white distance estimate: shows the filaments.
    Mono,
}

impl Palette {
    pub const ALL: [Palette; 8] = [
        Palette::Smooth,
        Palette::Distance,
        Palette::Classic,
        Palette::Fire,
        Palette::Electric,
        Palette::Tiles,
        Palette::Stalks,
        Palette::Mono,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Palette::Smooth => "smooth",
            Palette::Distance => "distance",
            Palette::Classic => "classic",
            Palette::Fire => "fire",
            Palette::Electric => "electric",
            Palette::Tiles => "tiles",
            Palette::Stalks => "stalks",
            Palette::Mono => "mono",
        }
    }

    /// Whether the kernel must record the orbit trap.
    pub fn needs_trap(self) -> bool {
        self == Palette::Stalks
    }
}

/// Everything the colouring needs about one pixel.
pub struct Sample {
    pub n: u32,
    pub zr: f64,
    pub zi: f64,
    pub dzr: f64,
    pub dzi: f64,
    /// Orbit trap, for palettes that ask for it.
    pub trap: f64,
}

pub struct ColorParams {
    pub palette: Palette,
    pub max_iter: u32,
    /// Width of one output pixel in the complex plane.
    pub pixel_spacing: f64,
    /// Shifts the colours, in turns of the colour cycle (0..1).
    pub offset: f64,
    /// Colour cycles per unit of dwell, relative to the palette's default.
    pub density: f64,
}

type Rgb = [f64; 3];

const BLACK: Rgb = [0.0, 0.0, 0.0];

pub fn colorize(s: &Sample, p: &ColorParams) -> [u8; 3] {
    let inside = s.n >= p.max_iter;
    let rgb = match p.palette {
        Palette::Stalks => stalks(s, p, inside),
        _ if inside => BLACK,
        Palette::Smooth => smooth(s, p),
        Palette::Distance => distance(s, p),
        Palette::Classic => classic(s, p),
        Palette::Fire => fire(s, p),
        Palette::Electric => electric(s, p),
        Palette::Tiles => tiles(s, p),
        Palette::Mono => mono(s, p),
    };
    rgb.map(to_u8)
}

// ---- shared quantities -------------------------------------------------------

/// Continuous dwell: `n + 1 - log2(log2 |z|)`. It is continuous across the
/// band edges, where `n` steps by one and `|z|` jumps to about its square.
fn dwell(s: &Sample) -> f64 {
    let r2 = s.zr * s.zr + s.zi * s.zi;
    let nu = s.n as f64 + 1.0 - (0.5 * r2.ln() / LN_2).ln() / LN_2;
    if nu.is_finite() { nu.max(0.0) } else { 0.0 }
}

/// Exterior distance estimate, `2 |z| ln|z| / |dz|`, in output pixels.
fn de_pixels(s: &Sample, spacing: f64) -> f64 {
    let r = s.zr.hypot(s.zi);
    let dr = s.dzr.hypot(s.dzi);
    let d = 2.0 * r * r.ln() / dr / spacing;
    if d.is_nan() { f64::INFINITY } else { d }
}

/// Position in a palette's colour cycle. The square root keeps the number
/// of cycles on screen reasonable at every depth, where dwell grows.
fn cycle(nu: f64, rate: f64, p: &ColorParams) -> f64 {
    nu.sqrt() * rate * p.density + p.offset
}

/// 0 on the boundary rising to 1 about a pixel away: darkens the thinnest
/// filaments so they stay visible against the gradient.
fn edge_shade(s: &Sample, p: &ColorParams) -> f64 {
    de_pixels(s, p.pixel_spacing).clamp(0.0, 1.0).powf(0.4)
}

// ---- palettes ------------------------------------------------------------------

fn smooth(s: &Sample, p: &ColorParams) -> Rgb {
    let t = cycle(dwell(s), 0.18, p);
    // Gradient after Inigo Quilez: a + b * cos(2 pi (c t + d))
    let ch = |d: f64| 0.5 + 0.5 * (TAU * (t + d)).cos();
    let v = 0.15 + 0.85 * edge_shade(s, p);
    scale([ch(0.00), ch(0.10), ch(0.20)], v)
}

/// The original `put_color`, with three fixes:
/// * the dwell uses `n + 1 - log2(log2|z|)` (the C code added the log term,
///   which put a seam at every band edge) and a large escape radius, so
///   the bands follow smooth curves;
/// * the checkerboard now fires: C's `carg` returns (-pi, pi], so the
///   test `angle > pi` (written for a [0, 2pi) angle) was never true;
/// * the gradient across each band is strong enough to see, as the
///   original comment intended.
fn distance(s: &Sample, p: &ColorParams) -> Rgb {
    // Dwell that maps to the far end of the log scale (C: UPPER).
    const UPPER: f64 = 100_000.0;

    let d = dwell(s);
    let band = d.floor();
    let frac = d - band;

    // Distance estimate mapped to brightness over 8 octaves.
    let dscale = de_pixels(s, p.pixel_spacing).log2();
    let mut value = ((8.0 + dscale) / 8.0).clamp(0.0, 1.0);

    // Log scaling of the dwell onto the colour wheel.
    let mut pp = band.max(1.0).log10() / UPPER.log10();
    let mut angle;
    if pp < 0.5 {
        pp = 1.0 - 1.5 * pp;
        angle = 1.0 - pp;
    } else {
        pp = 1.5 * pp - 0.5;
        angle = pp;
    }
    let mut radius = pp.sqrt();

    // Alternate stripes are a little darker and paler.
    if band % 2.0 != 0.0 {
        value *= 0.85;
        radius *= 0.667;
    }

    // Split each stripe into squares by the half-plane z escaped into.
    if s.zi < 0.0 {
        angle += 0.006;
    }

    // A rainbow gradient across each square.
    angle += 0.003 * frac;

    // Ten full rainbows.
    let hue = (angle * 10.0 * p.density + p.offset).rem_euclid(1.0);
    let saturation = radius.fract();
    hsv(hue, saturation, value)
}

fn classic(s: &Sample, p: &ColorParams) -> Rgb {
    const STOPS: [Rgb; 5] = [
        [0.000, 0.027, 0.392],
        [0.125, 0.420, 0.796],
        [0.929, 1.000, 1.000],
        [1.000, 0.667, 0.000],
        [0.000, 0.008, 0.000],
    ];
    let t = cycle(dwell(s), 0.30, p);
    scale(gradient(&STOPS, t), 0.2 + 0.8 * edge_shade(s, p))
}

fn fire(s: &Sample, p: &ColorParams) -> Rgb {
    const STOPS: [Rgb; 6] = [
        [0.02, 0.00, 0.00],
        [0.35, 0.00, 0.04],
        [0.78, 0.12, 0.00],
        [1.00, 0.47, 0.00],
        [1.00, 0.82, 0.24],
        [1.00, 1.00, 0.88],
    ];
    // Ramp up and back down so the cycle has no seam.
    let t = cycle(dwell(s), 0.22, p).rem_euclid(1.0);
    let tri = 1.0 - (1.0 - 2.0 * t).abs();
    scale(ramp(&STOPS, tri), 0.25 + 0.75 * edge_shade(s, p))
}

fn electric(s: &Sample, p: &ColorParams) -> Rgb {
    let de = de_pixels(s, p.pixel_spacing);
    // Bright core on the filaments, fading over a few pixels.
    let glow = 1.0 / (1.0 + 0.8 * de);
    let core = 0.9 * glow.powi(10);
    let halo = glow.powf(2.2);
    // Hue swings between electric blue and magenta with the dwell.
    let t = cycle(dwell(s), 0.12, p);
    let tint = hsv(0.68 + 0.14 * (TAU * t).sin(), 0.9, 1.0);
    // A faint wash of the same hue far from the set so it is not pure black.
    let base = 0.04 * (1.0 - glow);
    [0, 1, 2].map(|i| (tint[i] * (halo + base) + core).min(1.0))
}

fn tiles(s: &Sample, p: &ColorParams) -> Rgb {
    const STOPS: [Rgb; 4] = [
        [0.10, 0.22, 0.45],
        [0.20, 0.62, 0.60],
        [0.95, 0.85, 0.55],
        [0.80, 0.30, 0.30],
    ];
    let nu = dwell(s);
    let band = nu.floor();
    let upper = s.zi >= 0.0;
    let odd = band % 2.0 != 0.0;
    let t = cycle(nu, 0.15, p);
    let base = gradient(&STOPS, t);
    // Bevel each cell: lighter towards the outer edge of its band.
    let bevel = 0.7 + 0.3 * (nu - band);
    let tone = if upper != odd { 1.0 } else { 0.45 };
    scale(base, tone * bevel * (0.2 + 0.8 * edge_shade(s, p)))
}

fn stalks(s: &Sample, p: &ColorParams, inside: bool) -> Rgb {
    // `trap` is in units of z, so the stalk width stays the same at every zoom.
    let m = s.trap.max(1e-300);
    let stalk = (-m * 70.0).exp();
    let hue =
        (-m.ln() * 0.12 * p.density + p.offset + if inside { 0.45 } else { 0.0 }).rem_euclid(1.0);
    let color = hsv(hue, 0.55 + 0.35 * (1.0 - stalk), 1.0);
    let back = if inside {
        [0.01, 0.01, 0.03]
    } else {
        let t = cycle(dwell(s), 0.18, p);
        let v = 0.06 + 0.05 * (TAU * t).cos();
        [v * 0.6, v * 0.7, v]
    };
    let shade = if inside { 1.0 } else { edge_shade(s, p) };
    [0, 1, 2].map(|i| (back[i] * (1.0 - stalk) + color[i] * stalk) * (0.3 + 0.7 * shade))
}

fn mono(s: &Sample, p: &ColorParams) -> Rgb {
    let v = (de_pixels(s, p.pixel_spacing) * 2.0).clamp(0.0, 1.0).sqrt();
    [v, v, v]
}

// ---- colour helpers --------------------------------------------------------------

fn to_u8(x: f64) -> u8 {
    // `as` saturates and maps NaN to 0.
    (x * 255.0 + 0.5) as u8
}

fn scale(c: Rgb, v: f64) -> Rgb {
    c.map(|x| x * v)
}

/// Cyclic Catmull-Rom spline through `stops`; `t` wraps every 1.0.
fn gradient(stops: &[Rgb], t: f64) -> Rgb {
    let n = stops.len();
    let x = t.rem_euclid(1.0) * n as f64;
    let i = (x.floor() as usize).min(n - 1);
    let f = x - i as f64;
    let at = |k: usize| stops[(i + n + k - 1) % n];
    catmull_rom(at(0), at(1), at(2), at(3), f)
}

/// Non-cyclic Catmull-Rom spline through `stops` for `t` in 0..=1.
fn ramp(stops: &[Rgb], t: f64) -> Rgb {
    let n = stops.len();
    let x = t.clamp(0.0, 1.0) * (n - 1) as f64;
    let i = (x.floor() as usize).min(n - 2);
    let f = x - i as f64;
    let at = |k: isize| stops[(i as isize + k).clamp(0, n as isize - 1) as usize];
    catmull_rom(at(-1), at(0), at(1), at(2), f)
}

fn catmull_rom(p0: Rgb, p1: Rgb, p2: Rgb, p3: Rgb, t: f64) -> Rgb {
    let (t2, t3) = (t * t, t * t * t);
    [0, 1, 2].map(|i| {
        let v = 0.5
            * (2.0 * p1[i]
                + (p2[i] - p0[i]) * t
                + (2.0 * p0[i] - 5.0 * p1[i] + 4.0 * p2[i] - p3[i]) * t2
                + (3.0 * p1[i] - p0[i] - 3.0 * p2[i] + p3[i]) * t3);
        v.clamp(0.0, 1.0)
    })
}

fn hsv(h: f64, s: f64, v: f64) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dwell_is_continuous_across_band_edges() {
        // Just past the escape radius after n steps vs. its square after n + 1.
        let r = BAILOUT2.sqrt() * 1.0001;
        let a = Sample {
            n: 10,
            zr: r,
            zi: 0.0,
            dzr: 1.0,
            dzi: 0.0,
            trap: 1.0,
        };
        let b = Sample {
            n: 9,
            zr: r.sqrt(),
            zi: 0.0,
            dzr: 1.0,
            dzi: 0.0,
            trap: 1.0,
        };
        // b is one step earlier: squaring its z gives a's.
        let (da, db) = (dwell(&a), dwell(&b));
        assert!((da - db).abs() < 1e-3, "{da} vs {db}");
    }

    #[test]
    fn every_palette_handles_extremes() {
        let samples = [
            Sample {
                n: 3,
                zr: 300.0,
                zi: -5.0,
                dzr: 40.0,
                dzi: 2.0,
                trap: 0.3,
            },
            Sample {
                n: 900,
                zr: 1e10,
                zi: 1e10,
                dzr: 1e300,
                dzi: 1e300,
                trap: 1e-12,
            },
            Sample {
                n: 1000,
                zr: 0.1,
                zi: 0.2,
                dzr: 0.0,
                dzi: 0.0,
                trap: 1e300,
            },
            Sample {
                n: 0,
                zr: f64::NAN,
                zi: f64::INFINITY,
                dzr: 0.0,
                dzi: 0.0,
                trap: 0.0,
            },
        ];
        for palette in Palette::ALL {
            let p = ColorParams {
                palette,
                max_iter: 1000,
                pixel_spacing: 1e-3,
                offset: 0.3,
                density: 1.0,
            };
            for s in &samples {
                colorize(s, &p); // must not panic
            }
        }
    }
}
