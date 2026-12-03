// 15-20 must-not-break: the timeframe the selector shows is the timeframe the chart loads.
// Served hub only (never file://): node scripts/verify_tf_menu.mjs [base] [--out file.json]
// Cases: 1 every menu pick (7), 2 every default chip (4), 3 fresh defaults, 4 star round trip,
// 5 unknown id dropped, 6 market echo, 7 collapse + keyboard, 8 placement at 360 and 1280.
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

const TFS = { M1: ["1m", "1 minute"], M5: ["5m", "5 minutes"], M15: ["15m", "15 minutes"], M30: ["30m", "30 minutes"],
  H1: ["1H", "1 hour"], H4: ["4H", "4 hours"], D1: ["D", "1 day"] };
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
// Every frame records the last {cmd:"set"} the shell posts to it.
await ctx.addInitScript(() => {
  addEventListener("message", (e) => { if (e.data && e.data.cmd === "set") window.__set = e.data; });
});
const page = await ctx.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
page.on("console", (m) => { if (m.type() === "error" && !/Failed to load resource|WebSocket|net::/.test(m.text())) errors.push(m.text()); });

async function fresh(chartHub) {
  await page.goto(base + "/hub.html", { waitUntil: "domcontentloaded" });
  await page.evaluate((v) => { if (v === null) localStorage.removeItem("chartHub"); else localStorage.setItem("chartHub", v); }, chartHub);
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => document.querySelector("#tfBtn .tf-short")?.textContent && document.getElementById("frame")?.src);
  await page.addStyleTag({ content: "*{transition:none!important}" });
}
const chips = () => page.$$eval("#tfFavs button", (bs) => bs.map((b) => b.textContent));
const saved = () => page.evaluate(() => JSON.parse(localStorage.getItem("chartHub") || "{}"));
const menuOpen = () => page.evaluate(() => document.getElementById("tfMenu").matches(":popover-open"));
// The tf the chart was told to load: the last set message if one went out, else the frame src.
async function chartTf() {
  return page.evaluate(() => {
    const f = document.getElementById("frame");
    const s = f.contentWindow && f.contentWindow.__set;
    return s ? s.tf : new URL(f.src, location.href).searchParams.get("tf");
  });
}
const resetSet = () => page.evaluate(() => { const w = document.getElementById("frame").contentWindow; if (w) w.__set = null; });
async function assertShown(label, id) {
  await page.waitForTimeout(150);
  const shown = await page.textContent("#tfBtn .tf-short");
  const st = (await saved()).tf;
  const chart = await chartTf();
  check(`${label}: trigger, chartHub.tf and chart tf equal ${id}`, shown === TFS[id][0] && st === id && chart === id,
    `trigger=${shown} chartHub.tf=${st} chart=${chart}`);
}

// ---- case 3: fresh localStorage shows the default stars
await fresh(null);
check("case 3: fresh chips are 1m 5m 1H D", eq(await chips(), ["1m", "5m", "1H", "D"]), (await chips()).join(" "));

// ---- AC-1.1: exact headers and rows
await page.click("#tfBtn");
await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
const heads = await page.$$eval("#tfMenu .grp-h", (hs) => hs.map((h) => h.innerText.trim()));
const rows = await page.$$eval("#tfMenu .pick", (ps) => ps.map((p) => p.textContent));
check("AC-1.1: headers MINUTES HOURS DAYS", eq(heads, ["MINUTES", "HOURS", "DAYS"]), heads.join(","));
check("AC-1.1: seven rows in order", eq(rows, Object.values(TFS).map((v) => v[1])), rows.join(","));
const focusCur = await page.evaluate(() => document.activeElement?.classList.contains("pick") && document.activeElement.getAttribute("aria-current"));
check("open by click focuses the current row", focusCur === "true", String(focusCur));
await page.keyboard.press("Escape");

// ---- case 1: every timeframe picked from the menu
for (const id of Object.keys(TFS)) {
  await resetSet();
  await page.click("#tfBtn");
  await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
  await page.click(`#tfMenu .pick[data-tf="${id}"]`);
  await assertShown(`case 1 menu ${TFS[id][1]}`, id);
  check(`case 1 menu ${TFS[id][1]}: menu closed after pick`, !(await menuOpen()));
}

// ---- case 2: every default chip
for (const id of ["M1", "M5", "H1", "D1"]) {
  await resetSet();
  await page.click(`#tfFavs button[data-id="${id}"]`);
  await assertShown(`case 2 chip ${TFS[id][0]}`, id);
  const on = await page.$$eval("#tfFavs button.on", (bs) => bs.map((b) => b.dataset.id));
  check(`case 2 chip ${TFS[id][0]}: only that chip is on`, eq(on, [id]), on.join(","));
}

// ---- case 4: star 15m, star click keeps tf and the menu open, reload keeps the chips
{
  const before = (await saved()).tf;
  await page.click("#tfBtn");
  await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
  await page.click('#tfMenu .row[data-tf="M15"] .star');
  check("case 4: star leaves the menu open", await menuOpen());
  check("case 4: star leaves the timeframe", (await saved()).tf === before, `${before} -> ${(await saved()).tf}`);
  const pressed = await page.getAttribute('#tfMenu .row[data-tf="M15"] .star', "aria-pressed");
  check("case 4: star aria-pressed true", pressed === "true", pressed);
  check("case 4: chips 1m 5m 15m 1H D", eq(await chips(), ["1m", "5m", "15m", "1H", "D"]), (await chips()).join(" "));
  check("case 4: chartHub.tfFavs exact", eq((await saved()).tfFavs, ["M1", "M5", "M15", "H1", "D1"]), JSON.stringify((await saved()).tfFavs));
  await page.keyboard.press("Escape");
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => document.querySelector("#tfBtn .tf-short")?.textContent);
  check("case 4: reload keeps the chips", eq(await chips(), ["1m", "5m", "15m", "1H", "D"]), (await chips()).join(" "));
}

// ---- unstar everything: only the trigger stays, and that survives a reload
{
  await page.click("#tfBtn");
  await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
  for (const id of ["M1", "M5", "M15", "H1", "D1"]) await page.click(`#tfMenu .row[data-tf="${id}"] .star`);
  await page.keyboard.press("Escape");
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => document.querySelector("#tfBtn .tf-short")?.textContent);
  check("unstar all: no chips after reload", (await chips()).length === 0, (await chips()).join(" "));
}

// ---- case 5: unknown id dropped, no console error
{
  errors.length = 0;
  await fresh(JSON.stringify({ tfFavs: ["M5", "X9"] }));
  check("case 5: chips are 5m only", eq(await chips(), ["5m"]), (await chips()).join(" "));
  check("case 5: no console error", errors.length === 0, errors.join(" | ").slice(0, 200));
}

// ---- case 6: market echo from the frame with tf H4
{
  await fresh(null);
  await page.waitForFunction(() => { try { return document.getElementById("frame").contentDocument.readyState !== "loading" && document.getElementById("frame").contentWindow.location.href.includes("embed=1"); } catch (_) { return false; } });
  const frame = await (await page.$("#frame")).contentFrame();
  const ticker = (await saved()).ticker || await page.evaluate(() => new URL(document.getElementById("frame").src, location.href).searchParams.get("symbol"));
  await frame.evaluate((sym) => parent.postMessage({ evt: "market", symbol: sym, tf: "H4" }, location.origin), ticker);
  await page.waitForTimeout(200);
  const text = await page.textContent("#tfBtn .tf-short");
  const name = await page.getAttribute("#tfBtn", "aria-label");
  check("case 6: market echo sets the trigger to 4H", text === "4H" && name === "Timeframe: 4 hours", `${text} / ${name}`);
}

// ---- case 7: collapse (AC-1.2), keyboard (AC-1.3), collapse survives reload (AC-2.6)
{
  await fresh(JSON.stringify({ tf: "H1" }));
  await page.click("#tfBtn");
  await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
  const head = '#tfMenu .grp-h[aria-controls="tfgrp-minutes"]';
  await page.click(head);
  const exp1 = await page.getAttribute(head, "aria-expanded");
  const vis1 = await page.isVisible('#tfMenu .pick[data-tf="M1"]');
  check("AC-1.2: header click collapses (aria-expanded false, rows hidden)", exp1 === "false" && !vis1, `${exp1} visible=${vis1}`);
  await page.click(head);
  const exp2 = await page.getAttribute(head, "aria-expanded");
  const vis2 = await page.isVisible('#tfMenu .pick[data-tf="M1"]');
  check("AC-1.2: second click restores both", exp2 === "true" && vis2, `${exp2} visible=${vis2}`);
  await page.click(head);  // leave MINUTES collapsed
  await page.keyboard.press("Escape");
  const closed = !(await menuOpen());
  const backOnTrigger = await page.evaluate(() => document.activeElement?.id === "tfBtn");
  check("AC-1.3: Escape closes and focus returns to the trigger", closed && backOnTrigger, `closed=${closed} focus=${backOnTrigger}`);

  await page.focus("#tfBtn");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
  await page.waitForTimeout(50);
  const at = () => page.evaluate(() => document.activeElement?.dataset?.tf || document.activeElement?.id || "");
  const seq = [await at()];
  for (let i = 0; i < 3; i++) { await page.keyboard.press("ArrowDown"); seq.push(await at()); }
  check("AC-1.3: Enter opens on the current row; ArrowDown skips the collapsed group", eq(seq, ["H1", "H4", "D1", "H1"]), seq.join(" > "));
  await page.keyboard.press("End"); const end = await at();
  await page.keyboard.press("Home"); const home = await at();
  check("Home and End reach first and last visible rows", home === "H1" && end === "D1", `${home} ${end}`);
  await page.keyboard.press("ArrowDown");
  await resetSet();
  await page.keyboard.press("Enter");
  await assertShown("AC-1.3: Enter picks 4 hours", "H4");
  const focusBack = await page.evaluate(() => document.activeElement?.id === "tfBtn");
  check("AC-1.3: after a pick focus is on the trigger", focusBack);

  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => document.querySelector("#tfBtn .tf-short")?.textContent);
  await page.click("#tfBtn");
  await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
  check("AC-2.6: MINUTES stays collapsed after reload", (await page.getAttribute(head, "aria-expanded")) === "false");
  await page.keyboard.press("Escape");
  // D-proposed-6: with the chart on a minutes tf, the group opens on open.
  await page.click('#tfFavs button[data-id="M5"]');
  await page.click("#tfBtn");
  await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
  check("D-proposed-6: the current tf's group opens", (await page.getAttribute(head, "aria-expanded")) === "true");
  await page.keyboard.press("Escape");
}

// ---- case 8 (AC-1.4): the open panel lies inside the viewport and below the bar, at 1280 and 360
for (const w of [1280, 360]) {
  await page.setViewportSize({ width: w, height: 740 });
  await fresh(null);
  if (w === 360) await page.evaluate(() => { const b = document.getElementById("tfBtn"); b.scrollIntoView({ inline: "start" }); });
  await page.click("#tfBtn");
  await page.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open"));
  const m = await page.evaluate(() => {
    const p = document.getElementById("tfMenu").getBoundingClientRect(), bar = document.getElementById("barScroll").getBoundingClientRect();
    return { l: p.left, t: p.top, r: p.right, b: p.bottom, h: p.height, sh: document.getElementById("tfMenu").scrollHeight, vw: innerWidth, vh: innerHeight, barBottom: bar.bottom };
  });
  const inside = m.l >= 0 && m.t >= 0 && m.r <= m.vw && m.b <= m.vh;
  check(`AC-1.4 ${w}px: panel inside the viewport`, inside, JSON.stringify(m));
  check(`AC-1.4 ${w}px: panel extends past the bar (not clipped)`, m.b > m.barBottom + 20, `bottom=${m.b} bar=${m.barBottom}`);
  await page.screenshot({ path: `.paul/phases/15-mxv-smart-cache/15-20-tfmenu-${w}.png` });
  await page.keyboard.press("Escape");
}

await browser.close();
console.log(`\n${results.length - failed}/${results.length} checks passed`);
if (out) writeFileSync(out, JSON.stringify({ base, at: new Date().toISOString(), passed: results.length - failed, total: results.length, results }, null, 2));
process.exit(failed ? 1 : 0);
