//! Mandelbrot set renderer: SIMD escape-time kernel, multithreaded
//! rendering, and a local web viewer.

pub mod color;
pub mod kernel;
pub mod render;
pub mod server;
pub mod simd;
