"use strict";

// The server renders each view; this page handles input, shows the last
// image right away (stretched to the new view) and swaps in a sharper one
// when it arrives: first a low-resolution preview, then full resolution.

const HOME = { cx: -0.75, cy: 0, width: 3.5 };

// `width` is how much of the real axis spans the window.
const LOCATIONS = [
  { name: "Whole set", cx: -0.75, cy: 0, width: 3.5 },
  { name: "Seahorse valley", cx: -0.7435, cy: 0.1314, width: 0.003 },
  { name: "Elephant valley", cx: 0.285, cy: 0.012, width: 0.016 },
  { name: "Triple spiral", cx: -0.0886, cy: 0.6555, width: 0.006 },
  { name: "Mini Mandelbrot", cx: -1.758, cy: 0, width: 0.05 },
  { name: "Deep spiral", cx: -0.743643887037158, cy: 0.131825904205312, width: 2.5e-10 },
];

const PALETTES = ["smooth", "distance", "classic", "fire", "electric", "tiles", "stalks", "mono"];

const PREVIEW_QUALITY = 0.3; // image pixels per CSS pixel while moving
const FULL_DELAY_MS = 140; // quiet time before the full-resolution render
const MIN_REL_SCALE = 1e-15; // stop zooming here: f64 has ~16 digits
const WARN_REL_SCALE = 2e-14;

const $ = (id) => document.getElementById(id);
const canvas = $("view");
const ctx = canvas.getContext("2d");
const session = Math.random().toString(36).slice(2);

const state = {
  cx: HOME.cx,
  cy: HOME.cy,
  scale: 0, // complex units per CSS pixel
  iter: 2048,
  autoIter: true,
  palette: "smooth",
  offset: 0,
  density: 1, // colour cycles relative to the palette default
  quality: "device",
};

let cssW = 0, cssH = 0, dpr = 1;
let seq = 0;
let shown = null; // { bmp, cx, cy, s, w, h, seq, q }
let previewBusy = false, previewDirty = false, fullTimer = 0, fullPending = false;
let homeScale = 1;

// ---- view maths ---------------------------------------------------------

function toComplex(px, py) {
  return [state.cx + (px - cssW / 2) * state.scale, state.cy - (py - cssH / 2) * state.scale];
}

function clampScale(s) {
  const mag = Math.max(1, Math.abs(state.cx), Math.abs(state.cy));
  return Math.min(Math.max(s, MIN_REL_SCALE * mag), 1);
}

function zoomAt(px, py, factor) {
  const [re, im] = toComplex(px, py);
  state.scale = clampScale(state.scale * factor);
  state.cx = re - (px - cssW / 2) * state.scale;
  state.cy = im + (py - cssH / 2) * state.scale;
  viewChanged();
}

function panBy(dx, dy) {
  state.cx -= dx * state.scale;
  state.cy += dy * state.scale;
  viewChanged();
}

function goTo(loc, animate = true) {
  const target = { cx: loc.cx, cy: loc.cy, scale: loc.width / cssW };
  if (!animate) {
    Object.assign(state, target);
    viewChanged();
    return;
  }
  // Interpolate the centre in screen space and the scale in log space so
  // the motion looks even at every depth.
  const from = { cx: state.cx, cy: state.cy, scale: state.scale };
  const ls0 = Math.log(from.scale), ls1 = Math.log(target.scale);
  const dist = Math.abs(ls1 - ls0);
  const ms = Math.min(2500, 300 + dist * 90);
  const t0 = performance.now();
  const step = (now) => {
    const t = Math.min(1, (now - t0) / ms);
    const e = t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
    state.scale = Math.exp(ls0 + (ls1 - ls0) * e);
    // Weight the centre by how zoomed-in we are so the target stays in frame.
    const w = from.scale === target.scale ? e
      : (from.scale - state.scale) / (from.scale - target.scale);
    const k = Math.min(1, Math.max(0, isFinite(w) ? w : e));
    state.cx = from.cx + (target.cx - from.cx) * k;
    state.cy = from.cy + (target.cy - from.cy) * k;
    viewChanged();
    if (t < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

function effectiveIter() {
  if (!state.autoIter) return state.iter;
  const zoom = Math.max(1, homeScale / state.scale);
  return Math.round(Math.min(1e6, Math.max(256, 200 * Math.pow(1 + Math.log10(zoom), 1.6))));
}

// ---- drawing ------------------------------------------------------------

function resize() {
  dpr = window.devicePixelRatio || 1;
  const oldW = cssW;
  cssW = window.innerWidth;
  cssH = window.innerHeight;
  canvas.width = Math.round(cssW * dpr);
  canvas.height = Math.round(cssH * dpr);
  homeScale = Math.max(HOME.width / cssW, 2.6 / cssH);
  if (!state.scale) state.scale = homeScale;
  else if (oldW) state.scale = clampScale(state.scale); // keep zoom on resize
  viewChanged();
}

function draw() {
  ctx.fillStyle = "#000";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  if (shown) {
    // Where the last image's corners land in the current view.
    const k = shown.s / state.scale; // CSS px per image px
    const left = (shown.cx - (shown.w / 2) * shown.s - state.cx) / state.scale + cssW / 2;
    const top = (state.cy - (shown.cy + (shown.h / 2) * shown.s)) / state.scale + cssH / 2;
    ctx.imageSmoothingEnabled = k < 1 || shown.q < 1;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(shown.bmp, left * dpr, top * dpr, shown.w * k * dpr, shown.h * k * dpr);
  }
  updateStats();
}

let drawQueued = false;
function scheduleDraw() {
  if (drawQueued) return;
  drawQueued = true;
  requestAnimationFrame(() => { drawQueued = false; draw(); });
}

// ---- rendering requests ---------------------------------------------------

function fullQuality() {
  return state.quality === "device" ? dpr : parseFloat(state.quality);
}

function viewChanged() {
  seq++;
  scheduleDraw();
  previewDirty = true;
  pumpPreview();
  clearTimeout(fullTimer);
  fullPending = true;
  setBusy(true);
  fullTimer = setTimeout(() => {
    fetchFrame(fullQuality()).finally(() => { fullPending = false; setBusy(false); });
  }, FULL_DELAY_MS);
  saveHashSoon();
}

// At most one preview in flight; when it lands, send another if the view moved.
function pumpPreview() {
  if (previewBusy || !previewDirty) return;
  previewDirty = false;
  const q = Math.min(PREVIEW_QUALITY, fullQuality());
  previewBusy = true;
  fetchFrame(q).finally(() => { previewBusy = false; pumpPreview(); });
}

async function fetchFrame(q) {
  const mySeq = seq;
  const w = Math.max(1, Math.round(cssW * q));
  const h = Math.max(1, Math.round(cssH * q));
  const s = (state.scale * cssW) / w;
  const params = new URLSearchParams({
    cx: state.cx, cy: state.cy, scale: s, w, h,
    iter: effectiveIter(), palette: state.palette, offset: state.offset,
    density: state.density, session, seq: mySeq,
  });
  const frame = { cx: state.cx, cy: state.cy, s, w, h, seq: mySeq, q };
  try {
    const res = await fetch("/api/render?" + params);
    if (res.status === 204) return; // superseded on the server
    if (!res.ok) throw new Error(await res.text());
    const ms = res.headers.get("x-render-ms");
    const buf = await res.arrayBuffer();
    // A newer frame may have landed while this one downloaded.
    if (shown && (mySeq < shown.seq || (mySeq === shown.seq && q < shown.q))) return;
    frame.bmp = await createImageBitmap(new ImageData(new Uint8ClampedArray(buf), w, h));
    if (shown && (mySeq < shown.seq || (mySeq === shown.seq && q < shown.q))) return;
    if (shown) shown.bmp.close();
    shown = frame;
    $("timing").textContent = `${ms} ms @ ${w}×${h}`;
    scheduleDraw();
  } catch (e) {
    toast("Render failed: " + e.message);
  }
}

function setBusy(on) {
  $("busy").hidden = !on;
}

// ---- UI ---------------------------------------------------------------------

function fmtZoom(z) {
  if (z < 1e4) return z.toPrecision(3).replace(/\.?0+$/, "") + "×";
  const e = Math.floor(Math.log10(z));
  return (z / 10 ** e).toFixed(2) + "e" + e + "×";
}

function digitsFor(scale) {
  return Math.min(17, Math.max(4, Math.ceil(-Math.log10(scale)) + 2));
}

function fmtC(re, im) {
  const d = digitsFor(state.scale);
  return `${re.toFixed(d)} ${im < 0 ? "−" : "+"} ${Math.abs(im).toFixed(d)}i`;
}

function updateStats() {
  $("center").textContent = fmtC(state.cx, state.cy);
  $("zoom").textContent = fmtZoom(homeScale / state.scale);
  const mag = Math.max(1, Math.abs(state.cx), Math.abs(state.cy));
  $("warning").hidden = state.scale > WARN_REL_SCALE * mag;
  if (state.autoIter) $("iter").value = effectiveIter();
}

let toastTimer = 0;
function toast(msg) {
  const t = $("toast");
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.hidden = true; }, 3000);
}

let hashTimer = 0;
function saveHashSoon() {
  clearTimeout(hashTimer);
  hashTimer = setTimeout(() => history.replaceState(null, "", "#" + hashString()), 300);
}

function hashString() {
  const p = new URLSearchParams({
    re: state.cx, im: state.cy, w: state.scale * cssW,
    pal: state.palette, it: state.autoIter ? "auto" : state.iter, hue: state.offset,
    dens: state.density,
  });
  return p.toString();
}

function loadHash() {
  const p = new URLSearchParams(location.hash.slice(1));
  const num = (k) => (p.has(k) && isFinite(parseFloat(p.get(k))) ? parseFloat(p.get(k)) : null);
  const re = num("re"), im = num("im"), w = num("w");
  if (re !== null && im !== null && w !== null && w > 0) {
    state.cx = re;
    state.cy = im;
    state.scale = w / window.innerWidth;
  }
  if (PALETTES.includes(p.get("pal"))) state.palette = p.get("pal");
  const it = p.get("it");
  if (it && it !== "auto" && parseInt(it) > 0) { state.autoIter = false; state.iter = parseInt(it); }
  if (num("hue") !== null) state.offset = num("hue");
  if (num("dens") > 0) state.density = num("dens");
}

function exportPng() {
  const sel = $("exportSize").value;
  let w, h;
  if (sel === "window") { w = Math.round(cssW * 2); h = Math.round(cssH * 2); }
  else [w, h] = sel.split("x").map(Number);
  // Keep the visible width; the height follows the chosen aspect ratio.
  const s = (state.scale * cssW) / w;
  const params = new URLSearchParams({
    cx: state.cx, cy: state.cy, scale: s, w, h,
    iter: effectiveIter(), palette: state.palette, offset: state.offset,
    density: state.density, ssaa: 2,
  });
  toast(`Rendering ${w}×${h} with 4× supersampling…`);
  const a = document.createElement("a");
  a.href = "/api/export.png?" + params;
  a.download = "mandelbrot.png";
  document.body.appendChild(a);
  a.click();
  a.remove();
}

function setPanel(visible) {
  $("panel").hidden = !visible;
  $("expand").hidden = visible;
}

function bindUi() {
  const locSel = $("location");
  locSel.add(new Option("Go to…", ""));
  LOCATIONS.forEach((l, i) => locSel.add(new Option(l.name, i)));
  locSel.onchange = () => {
    if (locSel.value !== "") goTo(LOCATIONS[+locSel.value]);
    locSel.value = "";
    canvas.focus();
  };

  $("palette").value = state.palette;
  $("palette").onchange = (e) => { state.palette = e.target.value; viewChanged(); };

  const iter = $("iter"), auto = $("autoiter");
  auto.checked = state.autoIter;
  iter.disabled = state.autoIter;
  iter.value = state.autoIter ? effectiveIter() : state.iter;
  auto.onchange = () => {
    state.autoIter = auto.checked;
    iter.disabled = auto.checked;
    if (!auto.checked) state.iter = parseInt(iter.value) || 2048;
    viewChanged();
  };
  iter.onchange = () => {
    const v = parseInt(iter.value);
    if (v > 0) { state.iter = Math.min(v, 1000000); viewChanged(); }
  };

  const off = $("offset");
  off.value = state.offset;
  $("offsetOut").textContent = (+state.offset).toFixed(2);
  off.oninput = () => {
    state.offset = parseFloat(off.value);
    $("offsetOut").textContent = state.offset.toFixed(2);
    viewChanged();
  };

  // The slider is log2 of the density, so the middle is 1x.
  const dens = $("density");
  const showDens = () => { $("densityOut").textContent = state.density.toFixed(2) + "\u00d7"; };
  dens.value = Math.log2(state.density);
  showDens();
  dens.oninput = () => {
    state.density = Math.pow(2, parseFloat(dens.value));
    showDens();
    viewChanged();
  };
  dens.ondblclick = () => { dens.value = 0; dens.oninput(); };

  $("quality").onchange = (e) => { state.quality = e.target.value; viewChanged(); };
  $("save").onclick = exportPng;
  $("reset").onclick = () => goTo(HOME);
  $("copy").onclick = async () => {
    history.replaceState(null, "", "#" + hashString());
    try {
      await navigator.clipboard.writeText(location.href);
      toast("Link copied");
    } catch {
      toast("Copy failed; the address bar has the link");
    }
  };
  $("collapse").onclick = () => setPanel(false);
  $("expand").onclick = () => setPanel(true);

  fetch("/api/info").then((r) => r.json()).then((i) => {
    $("engine").textContent = `${i.backend} SIMD, ${i.threads} threads`;
  }).catch(() => {});
}

// ---- input ---------------------------------------------------------------------

function bindInput() {
  const pointers = new Map();
  let pinchDist = 0;

  canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    let dy = e.deltaY;
    if (e.deltaMode === 1) dy *= 16;
    else if (e.deltaMode === 2) dy *= cssH;
    // macOS trackpad pinch arrives as a wheel event with ctrlKey set.
    const speed = e.ctrlKey ? 0.01 : 0.0015;
    zoomAt(e.offsetX, e.offsetY, Math.exp(Math.max(-1, Math.min(1, dy * speed))));
  }, { passive: false });

  canvas.addEventListener("pointerdown", (e) => {
    canvas.setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, { x: e.offsetX, y: e.offsetY });
    canvas.classList.add("dragging");
    if (pointers.size === 2) {
      const [a, b] = [...pointers.values()];
      pinchDist = Math.hypot(a.x - b.x, a.y - b.y);
    }
  });

  canvas.addEventListener("pointermove", (e) => {
    const [re, im] = toComplex(e.offsetX, e.offsetY);
    $("cursor").textContent = fmtC(re, im);
    const prev = pointers.get(e.pointerId);
    if (!prev) return;
    const cur = { x: e.offsetX, y: e.offsetY };
    if (pointers.size === 1) {
      pointers.set(e.pointerId, cur);
      panBy(cur.x - prev.x, cur.y - prev.y);
    } else if (pointers.size === 2) {
      pointers.set(e.pointerId, cur);
      const [a, b] = [...pointers.values()];
      const d = Math.hypot(a.x - b.x, a.y - b.y);
      // Pan by half this finger's motion (the midpoint moves that much),
      // then zoom about the midpoint.
      panBy((cur.x - prev.x) / 2, (cur.y - prev.y) / 2);
      if (pinchDist > 0 && d > 0) zoomAt((a.x + b.x) / 2, (a.y + b.y) / 2, pinchDist / d);
      pinchDist = d;
    }
  });

  const end = (e) => {
    pointers.delete(e.pointerId);
    if (pointers.size < 2) pinchDist = 0;
    if (pointers.size === 0) canvas.classList.remove("dragging");
  };
  canvas.addEventListener("pointerup", end);
  canvas.addEventListener("pointercancel", end);
  canvas.addEventListener("pointerleave", () => { $("cursor").textContent = "–"; });

  canvas.addEventListener("dblclick", (e) => {
    const [re, im] = toComplex(e.offsetX, e.offsetY);
    const f = e.shiftKey ? 2.5 : 0.4;
    goTo({ cx: re, cy: im, width: clampScale(state.scale * f) * cssW });
  });

  window.addEventListener("keydown", (e) => {
    if (e.target.matches("input, select, textarea") || e.metaKey || e.ctrlKey || e.altKey) return;
    const step = 0.15;
    switch (e.key) {
      case "ArrowLeft": panBy(cssW * step, 0); break;
      case "ArrowRight": panBy(-cssW * step, 0); break;
      case "ArrowUp": panBy(0, cssH * step); break;
      case "ArrowDown": panBy(0, -cssH * step); break;
      case "+": case "=": zoomAt(cssW / 2, cssH / 2, 0.6); break;
      case "-": case "_": zoomAt(cssW / 2, cssH / 2, 1 / 0.6); break;
      case "r": case "R": goTo(HOME); break;
      case "s": case "S": exportPng(); break;
      case "h": case "H": setPanel($("panel").hidden); break;
      case "p": case "P": case "[": case "]": {
        const back = e.key === "[" || e.key === "P";
        const i = PALETTES.indexOf(state.palette);
        state.palette = PALETTES[(i + (back ? -1 : 1) + PALETTES.length) % PALETTES.length];
        $("palette").value = state.palette;
        toast(`Palette: ${$("palette").selectedOptions[0].text}`);
        viewChanged();
        break;
      }
      default: return;
    }
    e.preventDefault();
  });

  window.addEventListener("resize", resize);
  // A window moved to a screen with another pixel ratio.
  matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`).addEventListener?.("change", resize);
}

loadHash();
bindUi();
bindInput();
resize();
canvas.focus();
