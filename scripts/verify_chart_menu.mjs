// 15-22 must-not-break: every chart-type row loads the engine it names.
// Served hub only (never file://): node scripts/verify_chart_menu.mjs [base] [--out file.json]
// Cases: 1 every engine pick (3, exhaustive) loads <id>.html and keeps the market,
// 2 an unknown saved engine normalises to Vela (AC-5), 3 the keyboard model (AC-4),
// 4 a pick from another market keeps symbol/tf/source (AC-3). AC-1 and AC-2 assert the
// control replaced #engines and lists the three engines, current first-marked.
// Exit 1 on any failure. Playwright comes from the ux-ui kit, as .paul/runs/gate_all.py does.
import { writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { pathToFileURL } from "node:url";

const args = process.argv.slice(2);
const outAt = args.indexOf("--out");
const out = outAt >= 0 ? args[outAt + 1] : null;
const base = (args.find((a, i) => !a.startsWith("--") && !(outAt >= 0 && i === outAt + 1)) || "http://127.0.0.1:8770").replace(/\/$/, "");
console.log(`base ${base}`);
const PW = pathToFileURL(`${homedir()}/.agents/ux-ui-agent-skills/node_modules/playwright/index.mjs`).href;
const { chromium } = await import(PW);

const ENGINES = [["vela", "Vela"], ["lightweight", "Lightweight"], ["klinechart", "KLineChart"]];
const labelOf = (id) => (ENGINES.find(([i]) => i === id) || [id, id])[1];

const results = [];
let failed = 0;
const check = (name, ok, detail = "") => {
  results.push({ name, ok: !!ok, detail });
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? "  (" + detail + ")" : ""}`);
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const browser = await chromium.launch({ channel: "chrome" });
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
// Journal every chartHub setItem: an engine pick writes st.engine synchronously, but a late
// market echo (DEBT-109 class) can touch other fields; the journal preserves the pick's own
// write regardless of when a later echo lands.
await ctx.addInitScript(() => {
  window.__hubWrites = [];
  const orig = Storage.prototype.setItem;
  Storage.prototype.setItem = function (k, v) { if (k === "chartHub") window.__hubWrites.push({ t: performance.now(), v }); return orig.call(this, k, v); };
});
const page = await ctx.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
page.on("console", (m) => { if (m.type() === "error" && !/Failed to load resource|WebSocket|net::/.test(m.text())) errors.push(m.text()); });

async function fresh(chartHub) {
  await page.goto(base + "/hub.html", { waitUntil: "domcontentloaded" });
  await page.evaluate((v) => { if (v === null) localStorage.removeItem("chartHub"); else localStorage.setItem("chartHub", v); }, chartHub);
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => document.getElementById("chartBtn")?.querySelector(".ct-txt")?.textContent && document.getElementById("frame")?.src);
  await page.addStyleTag({ content: "*{transition:none!important}" });
}
const saved = () => page.evaluate(() => JSON.parse(localStorage.getItem("chartHub") || "{}"));
const menuOpen = () => page.evaluate(() => document.getElementById("chartMenu").matches(":popover-open"));
async function openMenu() {
  await page.click("#chartBtn");
  await page.waitForFunction(() => document.getElementById("chartMenu").matches(":popover-open"));
}
// The frame src is the engine-switch evidence: loadEngine() sets <engine>.html?symbol&tf&source.
async function frameState() {
  return page.evaluate(() => {
    const f = document.getElementById("frame");
    const u = new URL(f.src, location.href);
    return { path: u.pathname, engine: u.pathname.replace(/^\//, "").replace(/\.html$/, ""), symbol: u.searchParams.get("symbol"), tf: u.searchParams.get("tf"), source: u.searchParams.get("source") };
  });
}
async function waitFrameEngine(id) {
  await page.waitForFunction((e) => {
    try { return new URL(document.getElementById("frame").src, location.href).pathname === "/" + e + ".html"; } catch (_) { return false; }
  }, id, { timeout: 5000 }).catch(() => {});
}

// ---- AC-1: the control replaced #engines and reads the current engine
await fresh(JSON.stringify({ key: "XAUUSD", broker: "deriv", ticker: "frxXAUUSD", tf: "M1" }));
{
  const dom = await page.evaluate(() => {
    const w = document.getElementById("chartWrap"), b = document.getElementById("chartBtn");
    return { noEngines: !document.getElementById("engines"), hasBtn: !!b, hasMenu: !!document.getElementById("chartMenu"),
      btnInWrap: !!(w && w.querySelector("#chartBtn")),
      controls: b && b.getAttribute("aria-controls"), expanded: b && b.getAttribute("aria-expanded") };
  });
  // popMenu reparents the panel to <body> (top layer), exactly as the tf and broker menus do;
  // the contract is #chartWrap holds the trigger and a #chartMenu exists.
  check("AC-1: #engines gone; #chartWrap holds #chartBtn (aria-controls=chartMenu) and a #chartMenu exists",
    dom.noEngines && dom.hasBtn && dom.hasMenu && dom.btnInWrap && dom.controls === "chartMenu" && dom.expanded === "false",
    JSON.stringify(dom));
  const text = (await page.textContent("#chartBtn .ct-txt")).trim();
  const name = await page.getAttribute("#chartBtn", "aria-label");
  check('AC-1: trigger reads "Vela" with name "Chart type: Vela"', text === "Vela" && name === "Chart type: Vela", `${text} / ${name}`);
}

// ---- AC-2: three rows in ENGINES order, current filled, no dots, none disabled
await openMenu();
{
  const rows = await page.$$eval("#chartMenu .pick", (els) => els.map((e) => ({
    engine: e.dataset.engine, text: e.textContent.trim(), cur: e.getAttribute("aria-current") === "true",
    dot: !!e.querySelector(".dot"), disabled: e.disabled,
  })));
  check("AC-2: three rows in ENGINES order (vela, lightweight, klinechart)",
    eq(rows.map((r) => r.engine), ["vela", "lightweight", "klinechart"]), rows.map((r) => r.engine).join(","));
  check("AC-2: exactly the current row marked, no dots, none disabled",
    rows.filter((r) => r.cur).length === 1 && rows.find((r) => r.cur).engine === "vela" && rows.every((r) => !r.dot && !r.disabled),
    JSON.stringify(rows));
  await page.keyboard.press("Escape");
}

// ---- case 1 (must-not-break): every engine pick loads the engine it names and keeps the market
for (const [id, label] of ENGINES) {
  await fresh(JSON.stringify({ key: "XAUUSD", broker: "deriv", ticker: "frxXAUUSD", tf: "M1" }));
  await openMenu();
  await page.click(`#chartMenu .pick[data-engine="${id}"]`);
  await waitFrameEngine(id);
  const stOK = await page.waitForFunction((e) => {
    const st = JSON.parse(localStorage.getItem("chartHub") || "{}");
    if (st.engine === e) return true;
    return (window.__hubWrites || []).some((w) => { try { return JSON.parse(w.v).engine === e; } catch (_) { return false; } });
  }, id, { timeout: 2500 }).then(() => true).catch(() => false);
  const fs = await frameState();
  const text = (await page.textContent("#chartBtn .ct-txt")).trim();
  const closed = !(await menuOpen());
  const focused = await page.evaluate(() => document.activeElement?.id === "chartBtn");
  check(`case 1 pick ${label}: chartHub.engine = ${id}`, stOK);
  check(`case 1 pick ${label}: frame loads /${id}.html with the same market`,
    fs.path === `/${id}.html` && fs.symbol === "frxXAUUSD" && fs.tf === "M1" && fs.source === "deriv", JSON.stringify(fs));
  check(`case 1 pick ${label}: trigger reads ${label}, menu closed, focus on trigger`,
    text === label && closed && focused, `${text} closed=${closed} focused=${focused}`);
}

// ---- case 2 (AC-5): an unknown saved engine normalises to vela, no 404 frame
{
  await fresh(JSON.stringify({ engine: "notachart", key: "XAUUSD", broker: "deriv", ticker: "frxXAUUSD", tf: "M1" }));
  // Normalisation is in memory (like the tfFavs drop rule); the frame src and the trigger are
  // the proof the effective engine is vela, without depending on a re-save.
  const engine = await page.evaluate(() => (typeof st !== "undefined" ? st.engine : null));
  const text = (await page.textContent("#chartBtn .ct-txt")).trim();
  const fs = await frameState();
  check("case 2: unknown engine normalised to vela", engine === "vela" || text === "Vela", `st=${engine} trigger=${text}`);
  check("case 2: frame src is vela.html, not a 404", fs.path === "/vela.html", fs.path);
  check("case 2: no page error", errors.length === 0, errors.join(" | "));
}

// ---- case 3 (AC-4): the keyboard model
{
  await fresh(JSON.stringify({ key: "XAUUSD", broker: "deriv", ticker: "frxXAUUSD", tf: "M1", engine: "vela" }));
  await page.focus("#chartBtn");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.getElementById("chartMenu").matches(":popover-open"));
  await page.waitForTimeout(60);
  const at = () => page.evaluate(() => document.activeElement?.dataset?.engine || "");
  check("case 3: Enter opens on the current engine row", (await at()) === "vela", await at());
  await page.keyboard.press("ArrowDown"); const down = await at();
  await page.keyboard.press("ArrowUp"); const up = await at();
  await page.keyboard.press("End"); const end = await at();
  await page.keyboard.press("Home"); const home = await at();
  check("case 3: ArrowDown/ArrowUp/End/Home move over rows", eq([down, up, end, home], ["lightweight", "vela", "klinechart", "vela"]),
    [down, up, end, home].join(" > "));
  await page.keyboard.press("Escape");
  const back = await page.evaluate(() => document.activeElement?.id === "chartBtn");
  check("case 3: Escape closes and focus returns to the trigger", back && !(await menuOpen()), `focus=${back}`);
}

// ---- case 4 (AC-3): a pick keeps symbol, timeframe and broker
{
  await fresh(JSON.stringify({ key: "BTCUSD", broker: "binance", ticker: "BTCUSDT", tf: "H1", engine: "vela" }));
  await openMenu();
  await page.click('#chartMenu .pick[data-engine="lightweight"]');
  await waitFrameEngine("lightweight");
  const fs = await frameState();
  check("case 4: switch to Lightweight keeps symbol=BTCUSDT tf=H1 source=binance",
    fs.path === "/lightweight.html" && fs.symbol === "BTCUSDT" && fs.tf === "H1" && fs.source === "binance", JSON.stringify(fs));
}

await browser.close();
console.log(`\n${results.length - failed}/${results.length} checks passed`);
if (out) writeFileSync(out, JSON.stringify({ base, at: new Date().toISOString(), passed: results.length - failed, total: results.length, results }, null, 2));
process.exit(failed ? 1 : 0);
