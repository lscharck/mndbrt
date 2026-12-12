//! Colouring: turn the kernel's per-pixel results into RGB.

use std::f64::consts::{PI, TAU};

/// Colour scheme. Each one sets its own escape radius, because the smooth
/// formulas need a large radius while `Distance` reproduces the original
/// C program, which escaped at `|z| = 2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    /// The original program's scheme: log-scaled dwell bands on a colour
    /// wheel, brightness from the distance estimate (after mrob.com).
    #[default]
    Distance,
    /// Continuous (normalized) iteration count through a cosine gradient,
    /// darkened near the boundary.
    Smooth,
    /// Black-and-white distance estimate: shows the filaments.
    Mono,
}

impl Palette {
    /// Squared escape radius used by the kernel for this palette.
    pub fn bailout2(self) -> f64 {
        match self {
            Palette::Distance => 4.0,
            Palette::Smooth | Palette::Mono => 256.0 * 256.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Palette::Distance => "distance",
            Palette::Smooth => "smooth",
            Palette::Mono => "mono",
        }
    }
}

/// Everything the colouring needs about one pixel.
pub struct Sample {
    pub n: u32,
    pub zr: f64,
    pub zi: f64,
    pub dzr: f64,
    pub dzi: f64,
}

pub struct ColorParams {
    pub palette: Palette,
    pub max_iter: u32,
    /// Width of one output pixel in the complex plane.
    pub pixel_spacing: f64,
    /// Shifts the hue, in turns of the colour cycle (0..1).
    pub offset: f64,
}

const INTERIOR: [u8; 3] = [0, 0, 0];

pub fn colorize(s: &Sample, p: &ColorParams) -> [u8; 3] {
    if s.n >= p.max_iter {
        return INTERIOR;
    }
    match p.palette {
        Palette::Distance => distance(s, p),
        Palette::Smooth => smooth(s, p),
        Palette::Mono => mono(s, p),
    }
}

/// Exterior distance estimate in units of pixels.
fn de_pixels(s: &Sample, spacing: f64) -> f64 {
    let r = s.zr.hypot(s.zi);
    let dr = s.dzr.hypot(s.dzi);
    if dr == 0.0 {
        return f64::INFINITY;
    }
    r * r.ln() / dr / spacing
}

/// Port of the C program's `put_color`.
fn distance(s: &Sample, p: &ColorParams) -> [u8; 3] {
    // Fixed scale for the log mapping of dwell to colour (C: UPPER).
    const UPPER: f64 = 100_000.0;

    let r = s.zr.hypot(s.zi);
    let d = s.n as f64 + r.log2().log2();
    let dwell = d.floor();
    let finalrad = d - dwell;
    let finalang = s.zi.atan2(s.zr);

    // Also catches NaN.
    if dwell.is_nan() || dwell >= p.max_iter as f64 {
        return INTERIOR;
    }

    // Distance estimate, mapped to brightness over 8 octaves.
    let dr = s.dzr.hypot(s.dzi);
    let dscale = ((r * r).log10() * r / dr / p.pixel_spacing).log2();
    let mut value = if dscale > 0.0 {
        1.0
    } else if dscale > -8.0 {
        (8.0 + dscale) / 8.0
    } else {
        0.0
    };

    // Log scaling of the dwell onto the colour wheel.
    let mut pp = dwell.max(1.0).log10() / UPPER.log10();
    let (mut angle, mut radius);
    if pp < 0.5 {
        pp = 1.0 - 1.5 * pp;
        angle = 1.0 - pp;
        radius = pp.sqrt();
    } else {
        pp = 1.5 * pp - 0.5;
        angle = pp;
        radius = pp.sqrt();
    }

    // Alternate stripes are a little darker.
    if dwell % 2.0 != 0.0 {
        value *= 0.85;
        radius *= 0.667;
    }

    // Kept as written in the C original: atan2 never exceeds pi, so this
    // checkerboard step never fires. Changing it would change the look.
    if finalang > PI {
        angle += 0.02;
    }

    // A slight gradient across each band.
    angle += 0.0001 * finalrad;

    // Ten full rainbows.
    let hue = (angle * 10.0 + p.offset).rem_euclid(1.0);
    let saturation = radius - radius.floor();
    hsv(hue, saturation, value)
}

/// Normalized iteration count through a cosine gradient.
fn smooth(s: &Sample, p: &ColorParams) -> [u8; 3] {
    let r2 = s.zr * s.zr + s.zi * s.zi;
    let nu = s.n as f64 + 1.0 - (0.5 * r2.ln()).ln() / std::f64::consts::LN_2;
    let t = nu.max(0.0).sqrt() * 0.18 + p.offset;

    // Gradient after Inigo Quilez: a + b * cos(2 pi (c t + d))
    let ch = |d: f64| 0.5 + 0.5 * (TAU * (t + d)).cos();
    let (r, g, b) = (ch(0.00), ch(0.10), ch(0.20));

    // Darken within a few pixels of the boundary so filaments show.
    let shade = de_pixels(s, p.pixel_spacing).clamp(0.0, 1.0).powf(0.4);
    let v = 0.15 + 0.85 * shade;
    [to_u8(r * v), to_u8(g * v), to_u8(b * v)]
}

fn mono(s: &Sample, p: &ColorParams) -> [u8; 3] {
    let v = (de_pixels(s, p.pixel_spacing) * 4.0)
        .clamp(0.0, 1.0)
        .powf(0.5);
    let g = to_u8(v);
    [g, g, g]
}

fn to_u8(x: f64) -> u8 {
    // `as` saturates and maps NaN to 0.
    (x * 255.0 + 0.5) as u8
}

fn hsv(h: f64, s: f64, v: f64) -> [u8; 3] {
    let c = v * s;
    let hp = 6.0 * h;
    let x = c * (1.0 - ((hp % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match hp {
        h if (0.0..1.0).contains(&h) => (c, x, 0.0),
        h if (1.0..2.0).contains(&h) => (x, c, 0.0),
        h if (2.0..3.0).contains(&h) => (0.0, c, x),
        h if (3.0..4.0).contains(&h) => (0.0, x, c),
        h if (4.0..5.0).contains(&h) => (x, 0.0, c),
        h if (5.0..6.0).contains(&h) => (c, 0.0, x),
        _ => (0.0, 0.0, 0.0),
    };
    // The C code truncated rather than rounded; keep that.
    [
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    ]
}
