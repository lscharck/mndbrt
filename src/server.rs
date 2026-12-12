//! Local web viewer: serves the page and renders views on request.

use crate::color::Palette;
use crate::render::{RenderParams, View, encode_png, render};
use crate::simd::Backend;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");
const STYLE_CSS: &str = include_str!("../web/style.css");

/// Largest live view, in pixels (8K is 33 Mpx).
const MAX_VIEW_PIXELS: u64 = 40_000_000;
/// Largest export, counting supersampled pixels.
const MAX_EXPORT_PIXELS: u64 = 256_000_000;
const MAX_SIDE: u32 = 16_384;

#[derive(Clone)]
struct AppState {
    backend: Backend,
    /// Per browser tab: the newest view it asked for. A render of an older
    /// view stops as soon as a newer one arrives, so panning quickly never
    /// leaves the CPU busy with views nobody will see.
    latest: Arc<Mutex<HashMap<String, Arc<AtomicU64>>>>,
}

#[derive(Deserialize)]
struct ViewQuery {
    cx: f64,
    cy: f64,
    /// Complex units per pixel.
    scale: f64,
    w: u32,
    h: u32,
    #[serde(default = "default_iter")]
    iter: u32,
    #[serde(default)]
    palette: Palette,
    #[serde(default)]
    offset: f64,
    #[serde(default = "default_density")]
    density: f64,
    #[serde(default)]
    ssaa: Option<u32>,
    session: Option<String>,
    seq: Option<u64>,
}

fn default_iter() -> u32 {
    2048
}

fn default_density() -> f64 {
    1.0
}

impl ViewQuery {
    fn validate(&self, max_pixels: u64) -> Result<(), String> {
        if !(self.cx.is_finite()
            && self.cy.is_finite()
            && self.scale.is_finite()
            && self.scale > 0.0)
        {
            return Err("cx, cy and scale must be finite, and scale positive".into());
        }
        if self.w == 0 || self.h == 0 || self.w > MAX_SIDE || self.h > MAX_SIDE {
            return Err(format!("w and h must be between 1 and {MAX_SIDE}"));
        }
        let ss = self.ssaa.unwrap_or(1).clamp(1, 4) as u64;
        if self.w as u64 * self.h as u64 * ss * ss > max_pixels {
            return Err("image too large".into());
        }
        if !(self.offset.is_finite() && self.density.is_finite() && self.density > 0.0) {
            return Err("offset must be finite and density positive".into());
        }
        if self.iter == 0 || self.iter > 10_000_000 {
            return Err("iter must be between 1 and 10000000".into());
        }
        Ok(())
    }

    fn view(&self) -> View {
        View::centered(self.cx, self.cy, self.scale, self.w, self.h)
    }

    fn params(&self, backend: Backend) -> RenderParams {
        RenderParams {
            max_iter: self.iter,
            palette: self.palette,
            offset: self.offset,
            density: self.density,
            ssaa: self.ssaa.unwrap_or(1).clamp(1, 4),
            backend,
        }
    }
}

pub async fn serve(addr: SocketAddr, backend: Backend) -> std::io::Result<()> {
    let state = AppState {
        backend,
        latest: Arc::default(),
    };
    let app = Router::new()
        .route("/", get(|| async { Html(INDEX_HTML) }))
        .route(
            "/app.js",
            get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], APP_JS) }),
        )
        .route(
            "/style.css",
            get(|| async { ([(header::CONTENT_TYPE, "text/css")], STYLE_CSS) }),
        )
        .route("/api/info", get(info))
        .route("/api/render", get(render_view))
        .route("/api/export.png", get(export_png))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!(
        "mndbrt viewer on http://{}  (backend: {}, threads: {})",
        listener.local_addr()?,
        backend.name(),
        rayon::current_num_threads()
    );
    println!("Press Ctrl+C to stop.");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}

async fn info(State(st): State<AppState>) -> impl IntoResponse {
    let info: HashMap<&str, String> = HashMap::from([
        ("backend", st.backend.name().to_string()),
        ("threads", rayon::current_num_threads().to_string()),
    ]);
    Json(info)
}

fn bad_request(msg: String) -> Response {
    (StatusCode::BAD_REQUEST, msg).into_response()
}

/// Raw RGBA bytes for the browser to put straight into an `ImageData`.
async fn render_view(State(st): State<AppState>, Query(q): Query<ViewQuery>) -> Response {
    if let Err(e) = q.validate(MAX_VIEW_PIXELS) {
        return bad_request(e);
    }

    // Register this request as the newest for its tab.
    let seq = q.seq.unwrap_or(0);
    let latest = q.session.as_ref().map(|s| {
        let mut map = st.latest.lock().unwrap();
        if map.len() > 1024 {
            map.clear();
        }
        let slot = map.entry(s.clone()).or_default().clone();
        slot.fetch_max(seq, Ordering::Relaxed);
        slot
    });

    let (view, params) = (q.view(), q.params(st.backend));
    let result = tokio::task::spawn_blocking(move || {
        let stale = || {
            latest
                .as_ref()
                .is_some_and(|l| l.load(Ordering::Relaxed) > seq)
        };
        render(&view, &params, &stale)
    })
    .await;

    match result {
        Ok(Some(img)) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                (header::CACHE_CONTROL, "no-store".to_string()),
                (
                    header::HeaderName::from_static("x-render-ms"),
                    format!("{:.1}", img.elapsed.as_secs_f64() * 1e3),
                ),
            ],
            img.rgba,
        )
            .into_response(),
        // Superseded by a newer view.
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn export_png(State(st): State<AppState>, Query(q): Query<ViewQuery>) -> Response {
    if let Err(e) = q.validate(MAX_EXPORT_PIXELS) {
        return bad_request(e);
    }
    let (view, params) = (q.view(), q.params(st.backend));
    let result = tokio::task::spawn_blocking(move || {
        render(&view, &params, &|| false).map(|img| encode_png(&img))
    })
    .await;
    match result {
        Ok(Some(png)) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"mandelbrot.png\"",
                ),
            ],
            png,
        )
            .into_response(),
        Ok(None) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}
