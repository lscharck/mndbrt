//! Turn a view of the complex plane into an RGBA image, using every core.

use crate::color::{BAILOUT2, ColorParams, Palette, Sample, colorize};
use crate::kernel::{Options, Row, iterate_row};
use crate::simd::Backend;
use rayon::prelude::*;
use std::time::{Duration, Instant};

/// A rectangle of the complex plane sampled on a pixel grid.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Complex coordinate of the top-left pixel centre.
    pub re0: f64,
    pub im0: f64,
    /// Step per pixel to the right (positive) and down (normally negative).
    pub dre: f64,
    pub dim: f64,
    pub width: u32,
    pub height: u32,
}

impl View {
    /// Centred on `(cx, cy)` with `scale` complex units per pixel (square pixels).
    pub fn centered(cx: f64, cy: f64, scale: f64, width: u32, height: u32) -> Self {
        View {
            re0: cx - (width as f64 - 1.0) * 0.5 * scale,
            im0: cy + (height as f64 - 1.0) * 0.5 * scale,
            dre: scale,
            dim: -scale,
            width,
            height,
        }
    }

    /// The original C program's form: corners (x1, y1) top-left and
    /// (x2, y2) bottom-right, which map exactly to the corner pixels.
    pub fn from_corners(x1: f64, y1: f64, x2: f64, y2: f64, width: u32, height: u32) -> Self {
        View {
            re0: x1,
            im0: y1,
            dre: (x2 - x1) / (width.max(2) as f64 - 1.0),
            dim: (y2 - y1) / (height.max(2) as f64 - 1.0),
            width,
            height,
        }
    }

    /// The same area sampled `factor` times more densely along each axis.
    fn supersampled(&self, factor: u32) -> Self {
        let f = factor as f64;
        // Subpixel centres sit symmetrically around each original pixel centre.
        let off = (f - 1.0) / (2.0 * f);
        View {
            re0: self.re0 - off * self.dre,
            im0: self.im0 - off * self.dim,
            dre: self.dre / f,
            dim: self.dim / f,
            width: self.width * factor,
            height: self.height * factor,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RenderParams {
    pub max_iter: u32,
    pub palette: Palette,
    /// Colour shift in turns of the palette's cycle.
    pub offset: f64,
    /// Colour cycling speed relative to the palette's default.
    pub density: f64,
    /// Supersampling factor per axis (1 = off).
    pub ssaa: u32,
    pub backend: Backend,
}

impl Default for RenderParams {
    fn default() -> Self {
        RenderParams {
            max_iter: 2048,
            palette: Palette::default(),
            offset: 0.0,
            density: 1.0,
            ssaa: 1,
            backend: Backend::best(),
        }
    }
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA, 4 bytes per pixel.
    pub rgba: Vec<u8>,
    pub elapsed: Duration,
}

/// Render `view`. `cancelled` is polled once per row; when it returns true
/// the render stops early and `None` is returned.
pub fn render(
    view: &View,
    p: &RenderParams,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Image> {
    let start = Instant::now();
    let ss = p.ssaa.clamp(1, 4);
    let fine = if ss > 1 { view.supersampled(ss) } else { *view };

    let colors = ColorParams {
        palette: p.palette,
        max_iter: p.max_iter,
        // Measured against output pixels so the look does not change with ssaa.
        pixel_spacing: view.dre.abs(),
        offset: p.offset,
        density: p.density,
    };
    let opts = Options {
        max_iter: p.max_iter,
        bailout2: BAILOUT2,
        trap: p.palette.needs_trap(),
    };
    let w = fine.width as usize;

    let mut rgba = vec![0u8; w * fine.height as usize * 4];
    let cr: Vec<f64> = (0..w).map(|x| fine.re0 + x as f64 * fine.dre).collect();

    // Rows are independent; rayon's work stealing balances the cheap rows
    // far from the set against the expensive ones near it.
    let finished =
        rgba.par_chunks_mut(w * 4)
            .enumerate()
            .try_for_each_init(Row::default, |row, (y, out)| {
                if cancelled() {
                    return Err(());
                }
                let ci = fine.im0 + y as f64 * fine.dim;
                iterate_row(p.backend, &cr, ci, opts, row);
                for (x, px) in out.chunks_exact_mut(4).enumerate() {
                    let s = Sample {
                        n: row.n[x],
                        zr: row.zr[x],
                        zi: row.zi[x],
                        dzr: row.dzr[x],
                        dzi: row.dzi[x],
                        trap: row.trap[x],
                    };
                    let [r, g, b] = colorize(&s, &colors);
                    px.copy_from_slice(&[r, g, b, 255]);
                }
                Ok(())
            });
    finished.ok()?;

    let rgba = if ss > 1 {
        downsample(&rgba, view.width, view.height, ss)
    } else {
        rgba
    };
    Some(Image {
        width: view.width,
        height: view.height,
        rgba,
        elapsed: start.elapsed(),
    })
}

/// Box-filter an image `ss` times larger per axis down to `width x height`.
fn downsample(src: &[u8], width: u32, height: u32, ss: u32) -> Vec<u8> {
    let (w, h, ss) = (width as usize, height as usize, ss as usize);
    let sw = w * ss;
    let n = (ss * ss) as u32;
    let mut out = vec![0u8; w * h * 4];
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let mut acc = [0u32; 3];
            for sy in 0..ss {
                let base = ((y * ss + sy) * sw + x * ss) * 4;
                for sx in 0..ss {
                    let p = &src[base + sx * 4..base + sx * 4 + 3];
                    acc[0] += p[0] as u32;
                    acc[1] += p[1] as u32;
                    acc[2] += p[2] as u32;
                }
            }
            row[x * 4..x * 4 + 4].copy_from_slice(&[
                ((acc[0] + n / 2) / n) as u8,
                ((acc[1] + n / 2) / n) as u8,
                ((acc[2] + n / 2) / n) as u8,
                255,
            ]);
        }
    });
    out
}

/// Encode as PNG (RGB, 8 bits per channel).
pub fn encode_png(img: &Image) -> Vec<u8> {
    let rgb: Vec<u8> = img
        .rgba
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, img.width, img.height);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc
            .write_header()
            .expect("PNG header to an in-memory buffer");
        w.write_image_data(&rgb)
            .expect("PNG data to an in-memory buffer");
    }
    buf
}

/// Encode as binary PPM (P6), the original program's output format.
pub fn encode_ppm(img: &Image) -> Vec<u8> {
    let mut buf = format!("P6\n{} {} 255\n", img.width, img.height).into_bytes();
    buf.extend(img.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_map_to_corner_pixels() {
        let v = View::from_corners(-2.0, 1.0, 1.0, -1.0, 301, 201);
        assert_eq!(v.re0 + 300.0 * v.dre, 1.0);
        assert_eq!(v.im0 + 200.0 * v.dim, -1.0);
    }

    #[test]
    fn centered_is_symmetric() {
        let v = View::centered(-0.5, 0.25, 0.01, 101, 51);
        assert!((v.re0 + 50.0 * v.dre - -0.5).abs() < 1e-12);
        assert!((v.im0 + 25.0 * v.dim - 0.25).abs() < 1e-12);
    }

    #[test]
    fn renders_and_cancels() {
        let v = View::centered(-0.5, 0.0, 3.0 / 160.0, 160, 120);
        let p = RenderParams {
            max_iter: 200,
            ssaa: 2,
            ..Default::default()
        };
        let img = render(&v, &p, &|| false).unwrap();
        assert_eq!(img.rgba.len(), 160 * 120 * 4);
        // Centre of the view (-0.5, 0) is inside the set: black.
        let i = (60 * 160 + 80) * 4;
        assert_eq!(&img.rgba[i..i + 3], &[0, 0, 0]);
        assert!(render(&v, &p, &|| true).is_none());
    }
}
