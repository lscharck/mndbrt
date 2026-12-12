# mndbrt
Repository for the Mandelbrot project.

## Mandelbrot ##
M = {c ∈ ℂ | lim Z_n (n -> ∞) ≠ ∞}

- Z_o = 0 + 0i
- Z_(n+1) = (Z_n)^2 + c

## Getting Started
mndbrt is written in Rust. Install a toolchain with [rustup](https://rustup.rs), then build in release mode (debug builds are many times slower):

```bash
cargo build --release
```

### Interactive viewer
```bash
cargo run --release -- serve
```
Then open <http://127.0.0.1:8080>. The server listens on localhost only; `--port` and `--host` change that.

- **Scroll or pinch** to zoom at the cursor, **drag** to pan, **double-click** to zoom in (**Shift** to zoom out).
- **Arrows** pan, **+ / -** zoom, **P / Shift+P** cycle palettes, **R** resets, **S** saves a PNG, **H** hides the panel.
- The panel picks the palette, iteration count (auto-scales with zoom by default), colour shift and density, resolution, preset locations and PNG export size (exports use 4x supersampling).
- The address bar holds the current view, so a link (or **Copy link**) reopens the same spot.

While you move, the page stretches the last image to the new view at once, asks for a low-resolution preview, then a full-resolution (Retina) frame once you stop. Renders for views you have already left are cancelled on the server.

### Render to a file
The original command line still works, with the image size and the top-left (x1, y1) and bottom-right (x2, y2) corners:
```bash
cargo run --release -- render 2560 1600 -0.7475 0.1345 -0.7395 0.1295 -o seahorse.png
```
Options: `-o` output file (`.ppm` writes PPM, anything else PNG), `-i` iterations (default 2048), `--palette NAME` (see below), `--offset` and `--density` to shift and stretch the colours, `--ssaa 2` for 2x2 supersampling.

### Benchmark
```bash
cargo run --release -- bench
```
Times every kernel available on the CPU on the same view. `--threads N` and `--backend NAME` work with every subcommand.

## Implementation
- `src/kernel.rs`: the escape-time loop, `z -> z^2 + c` with its derivative `dz -> 2 z dz + 1`, written once against a small SIMD trait. It skips points in the main cardioid and period-2 bulb, and runs 8 iterations between escape checks; when a lane escapes inside such a batch, the batch is redone step by step so the result is exact.
- `src/simd/`: the backends, each 8 `f64` lanes wide:
  - `neon`: Apple Silicon / AArch64, four `float64x2_t` per value so the M-series' four FP pipes always have independent work, with fused multiply-add (`fmla`).
  - `avx2`: x86-64 with AVX2 + FMA, chosen at runtime.
  - `portable`: plain arrays for any other CPU.
  - `scalar`: one pixel at a time, the reference the tests compare against.
- `src/render.rs`: splits the image into rows and spreads them over all cores with [rayon](https://docs.rs/rayon) (work stealing balances fast and slow rows), plus supersampling and PNG/PPM output.
- `src/color.rs`: the palettes. `distance` is a port of the original `put_color`, with fixes. The kernel can also track an orbit trap (the closest the orbit comes to the axes) for `stalks`; other palettes skip that work.
- `src/server.rs` and `web/`: the local viewer (axum). The page, script and styles are compiled into the binary.

Zoom is limited by 64-bit floating point to about 10^14x; the viewer warns when you get close.

## Coloring Schemes ##
| Palette | Look |
|---|---|
| `smooth` | Continuous dwell through a cosine gradient (copper and blue), darkened at the boundary. The viewer's default. |
| `distance` | The original scheme, based on the [distance algorithm](http://mrob.com/pub/muency/algorithms.html): log-scaled dwell on ten colour wheels, alternating stripes, a checkerboard, brightness from the distance estimate. The command line's default. |
| `classic` | Navy, sky blue, white and gold gradient. |
| `fire` | Deep red through orange to white heat. |
| `electric` | Neon blue and magenta filaments glowing on black. |
| `tiles` | Binary decomposition: dwell bands split by the sign of Im z into a tiled pattern that traces the external rays. |
| `stalks` | Orbit trap (Pickover stalks). Also colours the inside of the set. |
| `mono` | Black-and-white distance estimate. |

The `distance` palette now fixes three things in the C version: the dwell formula added the log term instead of subtracting it (a seam at every band edge), the checkerboard test could never fire because `carg` never exceeds pi, and the per-band gradient was too small to see. It also uses a large escape radius so the distance estimate is accurate.

A brief introduction to the various coloring schemes is presented below.
1. Classic Escape Algorithms
- Based on number of iterations until the point escapes the orbit
   - Black and White:
     - Uses only two colors
     - First color is for points inside the orbit
     - Second color is for points that escape the orbit 
   - Linear color function:
     - Uses a linear transformation to map iterations to a color 
     - Typically maps the single interation value into a rgb triplet
     - Usally an interpolating function is used to produce a linear gradient
     - Easy to understand and implement
     - Produces unfavorable wide "*bands*" when the iteration count changes slowly at low iteration values
     - Produces unfavorable rapid short "*bands*" when the iteration count changes rapidly at high iteration values
   - Polynomial color function:
     - Uses a polynomial to map iterations to a color.
     - Typically maps the single interation value into a rgb triplet
     - Usally an aproximating function is used to produce a changing color gradient
     - Easy to understant and implement
     - More variation in colors and more interesting
     - Produces unfavorable wide "*bands*" when the iteration count changes slowly at low iteration values
     - Produces unfavorable rapid short "*bands*" when the iteration count changes rapidly at high iteration values
   - Non linear color function:
     - Uses a non linear function to map iterations to a color.
     - Typically maps the single interation value into a rgb triplet
     - Usally an aproximating function of an exp form is used to produce a changing color gradient
     - Easy to understant and implement
     - More variation in colors and more interesting
     - Reduces unfavorable wide "*bands*" when the iteration count changes slowly at low iteration values
     - Reduces unfavorable rapid short "*bands*" when the iteration count changes rapidly at high iteration values
     - The nature of a exp function allows for smaller iterations to change more rapidly and larger iterations to change more slowly
   - Smooth escape function:
     - Uses a normalized iteration function
     - Smooths the iteration count
     - Reduces harsh "*banding*"
     - Much more complicated
    - Histogram:
      - Uses a histogram of iterations
      - Applies a linear color map to the histogram values from smallest iteration to largest iteration
      - smooth
      - Slow and annoying to implement
2. Distance Algorithm
- Based on the distance from neighboring points
  - Distance estimator algorithm:
    - Uses the derivative of the iteration function to produce the distance between dwell bands
    - Maps both the iteration and distance to a HB or HSB if the angle is calculated
    - More complicated
    - Much more visually pleasing
    - Utilizes hue saturation and brightness which *feels* more balanced
    - Better at displaying the filaments
    - This algorithm borrows ideas from this [website](http://mrob.com/pub/muency/algorithms.html)
