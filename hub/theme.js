// VTradingView theme: presets + the user's own overrides (Settings panel), shared by the wrapper and all engines.
// Saved in localStorage "chartHubTheme" (same origin, so every engine iframe reads the same settings).
window.HubPresets = {
  graphite: { label: "Graphite & amber", mode: "dark",   // chosen 2026-11-02 (_design/concepts/A_graphite_amber_1.jpg)
    bg: "#151412", panel: "#1b1a17", raised: "#24221e", line: "#2f2c27", grid: "transparent",
    text: "#e6dfd2", dim: "#958c7e", faint: "#5e584f", accent: "#e3a33a", accentInk: "#1a1407",
    up: "#e3a33a", down: "#b4472f", ok: "#8fb36a", bad: "#c9553c" },
  black: { label: "Pure black", mode: "dark",
    bg: "#000000", panel: "#0b0b0b", raised: "#181818", line: "#262626", grid: "transparent",
    text: "#ececec", dim: "#8a8a8a", faint: "#4a4a4a", accent: "#e3a33a", accentInk: "#141005",
    up: "#e3a33a", down: "#b4472f", ok: "#8fb36a", bad: "#c9553c" },
  light: { label: "Light (white)", mode: "light",
    bg: "#ffffff", panel: "#f6f4f0", raised: "#ebe7e0", line: "#dcd6cc", grid: "transparent",
    text: "#1d1b18", dim: "#6f685e", faint: "#b3ab9f", accent: "#b8761a", accentInk: "#1a1407",
    up: "#1d1b18", down: "#c0442b", ok: "#4e7d2c", bad: "#c0442b" },
  // The four MT5 schemes (owner request 2026-12-01, MT5 color-settings captures).
  // Values are EXACT MT5 colors where MT5 defines one; panel/raised/line/dim/faint are
  // derived surfaces (MT5 has no chrome concept). Owner waiver: the Color-on-White teal
  // accent #26a69a is 2.997:1 on white as a non-text color (below the 3:1 UI bar) and is
  // kept verbatim by owner decision; only --link (a color MT5 never paints) is darkened
  // to #1d7d72 (4.97:1), same pattern as tradingview-light's link (not ported;
  // this comment records the origin).
  // Ceilings: bid/ask/last/stop price lines are not themed by the engines yet (stops ride
  // `bad`, the rest ride `lines`). Owner decision 2026-12-01: the 3 MT5 schemes
  // (Green on Black, Yellow on Black, Black on White) render the rising candle as a BORDER
  // candle (hollow body); every other preset fills it. The per-engine support lives in the
  // engine pages: vela bodyVisible/borderVisible, klinechart candle_up_stroke, lightweight
  // a transparent fill with a solid border. The `up` color stays the fill used by Color on
  // White and the stock presets; `upBody` (transparent) replaces the fill only when present.
  "mt5-green-on-black": { label: "MT5 Green on Black", mode: "dark",
    bg: "#000000", panel: "#0b0b0b", raised: "#181818", line: "#262626", grid: "transparent",
    text: "#ffffff", dim: "#8a8a8a", faint: "#4a4a4a", accent: "#00ff00", accentInk: "#000000",
    up: "#00ff00", upBody: "rgba(0,255,0,0)", down: "#00ff00", ok: "#32cd32", bad: "#ff0000",
    upVol: "#32cd32", downVol: "#32cd32", lines: ["#00ff00", "#778899", "#ff0000", "#00c000"] },
  "mt5-yellow-on-black": { label: "MT5 Yellow on Black", mode: "dark",
    bg: "#000000", panel: "#0b0b0b", raised: "#181818", line: "#262626", grid: "transparent",
    text: "#ffffff", dim: "#8a8a8a", faint: "#4a4a4a", accent: "#ffff00", accentInk: "#000000",
    up: "#ffff00", upBody: "rgba(255,255,0,0)", down: "#ffff00", ok: "#32cd32", bad: "#ff0000",
    upVol: "#32cd32", downVol: "#32cd32", lines: ["#ffff00", "#778899", "#ff0000", "#00c000"] },
  "mt5-black-on-white": { label: "MT5 Black on White", mode: "light",
    bg: "#ffffff", panel: "#f2f2f2", raised: "#ebebeb", line: "#dbdbdb", grid: "transparent",
    text: "#000000", dim: "#616161", faint: "#8c8c8c", accent: "#000000", accentInk: "#ffffff",
    up: "#000000", upBody: "rgba(255,255,255,0)", down: "#000000", ok: "#008000", bad: "#ff4500",
    upVol: "#008000", downVol: "#008000", lines: ["#000000", "#c0c0c0", "#c0c0c0", "#ff4500"] },
  "mt5-color-on-white": { label: "MT5 Color on White", mode: "light",
    bg: "#ffffff", panel: "#f2f2f2", raised: "#ebebeb", line: "#dbdbdb", grid: "transparent",
    text: "#000000", dim: "#616161", faint: "#8c8c8c", accent: "#26a69a", accentInk: "#000000",
    up: "#26a69a", down: "#ef5350", ok: "#26a69a", bad: "#ef5350", link: "#1d7d72",
    upVol: "#26a69a", downVol: "#26a69a", lines: ["#56ba84", "#26a69a", "#ef5350", "#9cbaf0"] },
};
// Font choices: the default system font plus smoother, rounder faces (loaded from Google Fonts when picked).
window.HubFonts = {
  system: { label: "Segoe UI (default)", css: '"Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif' },
  nunito: { label: "Nunito (rounded)", css: '"Nunito", "Segoe UI", sans-serif', gf: "Nunito:wght@400;600;700" },
  manrope: { label: "Manrope (soft)", css: '"Manrope", "Segoe UI", sans-serif', gf: "Manrope:wght@400;600;700" },
  quicksand: { label: "Quicksand (very round)", css: '"Quicksand", "Segoe UI", sans-serif', gf: "Quicksand:wght@400;600;700" },
  inter: { label: "Inter (neutral)", css: '"Inter", "Segoe UI", sans-serif', gf: "Inter:wght@400;600;700" },
};
window.HubThemeKeys = ["bg", "panel", "raised", "line", "grid", "text", "dim", "faint", "accent", "accentInk", "up", "down", "ok", "bad"];
// Chart-canvas keys an MT5 scheme may override. Shell chrome (bg/panel/text/...) is
// never in this list: it stays on the system preset.
const CHART_KEYS = ["up", "upBody", "down", "upVol", "downVol", "lines", "grid"];

function hexA(hex, a) { // "#rrggbb" + alpha -> rgba()
  const n = parseInt(hex.slice(1), 16);
  return `rgba(${(n >> 16) & 255},${(n >> 8) & 255},${n & 255},${a})`;
}
window.HubSettingsLoad = () => {
  let s = {};
  try { s = JSON.parse(localStorage.getItem("chartHubTheme") || "{}"); } catch (_) {}
  const known = (k) => Object.prototype.hasOwnProperty.call(HubPresets, k);
  let preset = s.preset, chartPreset = s.chartPreset;
  // 14-01 saved one combined preset: an mt5-* value there was both shell and chart.
  // Move it to the chart layer and restore the system preset from its mode.
  if (known(preset) && String(preset).startsWith("mt5-") && !chartPreset) {
    chartPreset = preset;
    preset = HubPresets[preset].mode === "light" ? "light" : "graphite";
  }
  if (!known(preset) || String(preset).startsWith("mt5-")) preset = "light";
  if (chartPreset !== "none" && !(known(chartPreset) && String(chartPreset).startsWith("mt5-"))) chartPreset = "none";
  return { preset, chartPreset, font: HubFonts[s.font] ? s.font : "system", overrides: s.overrides || {}, indicatorBars: !!s.indicatorBars };
};
window.HubSettingsSave = (s) => { try { localStorage.setItem("chartHubTheme", JSON.stringify(s)); } catch (_) {} };

// Build window.HubTheme from the saved settings and push it into CSS variables. Returns the theme.
window.HubThemeApply = () => {
  const s = HubSettingsLoad(), base = HubPresets[s.preset], f = HubFonts[s.font];
  const t = Object.assign({}, base, s.overrides);
  t.preset = s.preset; t.chartPreset = s.chartPreset; t.fontKey = s.font; t.font = f.css;
  t.mono = '"Cascadia Mono", Consolas, "SFMono-Regular", monospace';
  // A chart override restyles the canvas only: chart colours come from the MT5
  // preset, shell chrome stays on the system theme.
  if (s.chartPreset !== "none") {
    const cp = HubPresets[s.chartPreset];
    for (const k of CHART_KEYS) if (cp[k] !== undefined) t[k] = cp[k];
  }
  // Presets may carry exact volume colors (MT5 schemes); derive the translucent default otherwise.
  t.upVol = t.upVol || hexA(t.up, 0.42); t.downVol = t.downVol || hexA(t.down, 0.42);
  t.lines = t.lines || (t.mode === "light" ? ["#1d1b18", t.accent, "#8a7f6e", "#c0442b"] : [t.text, t.accent, "#9c8f7a", "#c97a4a"]);
  window.HubTheme = t;
  const st = document.documentElement.style;
  for (const k of HubThemeKeys) st.setProperty("--" + k, t[k]);
  st.setProperty("--font", t.font); st.setProperty("--mono", t.mono);
  document.documentElement.style.colorScheme = t.mode;
  if (f.gf && !document.getElementById("gf-" + s.font)) {
    const l = document.createElement("link"); l.id = "gf-" + s.font; l.rel = "stylesheet";
    l.href = `https://fonts.googleapis.com/css2?family=${f.gf}&display=swap`; document.head.appendChild(l);
  }
  // Brand marks follow the shell theme: dark wordmark on light themes, white on dark.
  // HubLogoIcon = the square mark for the hub bar; HubLogoLockup = icon + wordmark for the engines.
  window.HubLogoIcon = t.mode === "light" ? "brand/icon-light.png" : "brand/icon-dark.png";
  window.HubLogoLockup = t.mode === "light" ? "brand/logo-light.png" : "brand/logo-dark.png";
  document.querySelectorAll("img[data-hub-logo]").forEach((img) => { img.src = img.dataset.hubLogo === "lockup" ? window.HubLogoLockup : window.HubLogoIcon; });
  return t;
};
HubThemeApply();
