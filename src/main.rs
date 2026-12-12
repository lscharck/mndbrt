use clap::{Parser, Subcommand};
use mndbrt::color::Palette;
use mndbrt::render::{RenderParams, View, encode_png, encode_ppm, render};
use mndbrt::simd::Backend;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about = "Render and explore the Mandelbrot set")]
struct Cli {
    /// Worker threads (default: one per CPU core).
    #[arg(long, global = true)]
    threads: Option<usize>,
    /// Kernel implementation (default: the fastest this CPU supports).
    /// One of: scalar, portable, neon (AArch64), avx2 (x86-64).
    #[arg(long, global = true)]
    backend: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Start the interactive viewer at http://127.0.0.1:PORT
    Serve {
        #[arg(short, long, default_value_t = 8080)]
        port: u16,
        /// Address to listen on. Keep the default to stay local-only.
        #[arg(long, default_value = "127.0.0.1")]
        host: IpAddr,
    },
    /// Render one image to a PNG or PPM file.
    ///
    /// The corners follow the original program: (X1, Y1) is the top-left
    /// and (X2, Y2) the bottom-right, so X1 < X2 and Y1 > Y2.
    #[command(allow_negative_numbers = true)]
    Render {
        width: u32,
        height: u32,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        /// Output file; .ppm writes PPM, anything else PNG.
        #[arg(short, long, default_value = "mandelbrot.png")]
        output: PathBuf,
        #[arg(short, long, default_value_t = 2048)]
        iter: u32,
        #[arg(long, value_enum, default_value_t = Palette::Distance)]
        palette: Palette,
        /// Shift the palette's colours, in turns (0-1).
        #[arg(long, default_value_t = 0.0)]
        offset: f64,
        /// Colour cycling speed; 2 cycles twice as fast.
        #[arg(long, default_value_t = 1.0)]
        density: f64,
        /// Supersampling per axis, 1-4 (2 = 4 samples per pixel).
        #[arg(long, default_value_t = 1)]
        ssaa: u32,
    },
    /// Time every available backend on the same view.
    Bench {
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(short, long, default_value_t = 4096)]
        iter: u32,
        /// Repetitions per backend; the fastest is reported.
        #[arg(short, long, default_value_t = 3)]
        runs: u32,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    if let Some(n) = cli.threads {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build_global()
            .map_err(|e| e.to_string())?;
    }
    let backend = match &cli.backend {
        None => Backend::best(),
        Some(name) => Backend::from_name(name).ok_or_else(|| {
            let names: Vec<_> = Backend::available().iter().map(|b| b.name()).collect();
            format!(
                "unknown or unsupported backend '{name}' (available: {})",
                names.join(", ")
            )
        })?,
    };

    match cli.cmd {
        Cmd::Serve { port, host } => {
            let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
            rt.block_on(mndbrt::server::serve(SocketAddr::new(host, port), backend))
                .map_err(|e| e.to_string())
        }
        Cmd::Render {
            width,
            height,
            x1,
            y1,
            x2,
            y2,
            output,
            iter,
            palette,
            offset,
            density,
            ssaa,
        } => {
            if width < 2 || height < 2 {
                return Err("width and height must be at least 2".into());
            }
            if !(x1 < x2 && y2 < y1) || ![x1, y1, x2, y2].iter().all(|v| v.is_finite()) {
                return Err("improper bounding box: need X1 < X2 and Y1 > Y2".into());
            }
            if iter == 0 {
                return Err("iter must be at least 1".into());
            }
            if !(offset.is_finite() && density.is_finite() && density > 0.0) {
                return Err("offset must be finite and density positive".into());
            }
            let view = View::from_corners(x1, y1, x2, y2, width, height);
            let params = RenderParams {
                max_iter: iter,
                palette,
                offset,
                density,
                ssaa,
                backend,
            };
            let img = render(&view, &params, &|| false).expect("render is never cancelled");
            println!(
                "Wall time: {:.3} s ({} backend, {} threads)",
                img.elapsed.as_secs_f64(),
                backend.name(),
                rayon::current_num_threads()
            );
            let is_ppm = output
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("ppm"));
            let bytes = if is_ppm {
                encode_ppm(&img)
            } else {
                encode_png(&img)
            };
            std::fs::write(&output, bytes)
                .map_err(|e| format!("writing {}: {e}", output.display()))?;
            println!("Wrote {}", output.display());
            Ok(())
        }
        Cmd::Bench {
            width,
            height,
            iter,
            runs,
        } => {
            // Seahorse valley: a busy region with little interior to skip.
            let view = View::centered(-0.7435, 0.1314, 0.003 / width as f64, width, height);
            println!(
                "{width}x{height}, {iter} iterations, {} threads",
                rayon::current_num_threads()
            );
            let backends = if cli.backend.is_some() {
                vec![backend]
            } else {
                Backend::available()
            };
            let mut baseline = None;
            for b in backends {
                let params = RenderParams {
                    max_iter: iter,
                    backend: b,
                    ..Default::default()
                };
                let best = (0..runs.max(1))
                    .map(|_| {
                        render(&view, &params, &|| false)
                            .unwrap()
                            .elapsed
                            .as_secs_f64()
                    })
                    .fold(f64::INFINITY, f64::min);
                let base = *baseline.get_or_insert(best);
                println!(
                    "  {:<9} {:>8.1} ms   {:>5.2}x",
                    b.name(),
                    best * 1e3,
                    base / best
                );
            }
            Ok(())
        }
    }
}
