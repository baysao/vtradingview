// 15-20 Task 4, agent-run (owner delegated "auto test via playwright", 2026-12-04).
// Runs the plan's how-to-verify steps 1 to 5 on the served hub and takes the step 6 screenshots
// (light and dark, desktop and phone, menu open) for a visual read.
// node .paul/runs/15-20-owner-look.mjs [base]   ->  15-20-owner-look-shots.json + PNGs
import { writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { pathToFileURL } from "node:url";

const base = (process.argv[2] || "https://vtradingview.com").replace(/\/$/, "");
const DIR = ".paul/phases/15-mxv-smart-cache";
const { chromium } = await import(pathToFileURL(`${homedir()}/.agents/ux-ui-agent-skills/node_modules/playwright/index.mjs`).href);
const results = [];
let failed = 0;
const check = (step, name, ok, detail = "") => {
  results.push({ step, name, ok: !!ok, detail }); if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  [${step}] ${name}${detail ? "  (" + detail + ")" : ""}`);
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const browser = await chromium.launch({ channel: "chrome" });

async function newPage(viewport, preset, chartHub) {
  const ctx = await browser.newContext({ viewport, deviceScaleFactor: viewport.width < 500 ? 2 : 1 });
  await ctx.addInitScript(([pr, ch]) => {
    if (sessionStorage.getItem("seeded")) return;
    sessionStorage.setItem("seeded", "1");
    localStorage.setItem("chartHubTheme", JSON.stringify({ preset: pr }));
    if (ch) localStorage.setItem("chartHub", ch); else localStorage.removeItem("chartHub");
  }, [preset, chartHub]);
  const page = await ctx.newPage();
  page.errors = [];
  page.on("pageerror", (e) => page.errors.push(String(e)));
  await page.goto(base + "/hub.html", { waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => document.querySelector("#tfBtn .tf-short")?.textContent);
  return page;
}
const openMenu = async (p) => { if (!(await p.evaluate(() => document.getElementById("tfMenu").matches(":popover-open")))) await p.click("#tfBtn"); await p.waitForFunction(() => document.getElementById("tfMenu").matches(":popover-open")); };
const closeMenu = async (p) => { await p.keyboard.press("Escape"); await p.waitForFunction(() => !document.getElementById("tfMenu").matches(":popover-open")); };
const chips = (p) => p.$$eval("#tfFavs button", (bs) => bs.map((b) => b.textContent));
// The menu is either closed, or open with its trigger in view and the panel lined up under it.
const attached = (p) => p.evaluate(() => {
  const el = document.getElementById("tfMenu"), open = el.matches(":popover-open");
  const t = document.getElementById("tfBtn").getBoundingClientRect(), m = el.getBoundingClientRect();
  const hit = document.elementFromPoint(t.left + t.width / 2, t.top + t.height / 2);
  const visible = !!hit && document.getElementById("tfBtn").contains(hit);
  const wantL = Math.max(16, Math.min(t.left, innerWidth - m.width - 16));
  return { open, visible, ok: !open || (visible && Math.abs(m.left - wantL) <= 2 && m.top >= t.bottom), trig: Math.round(t.left), menuL: Math.round(m.left) };
});
const settled = (p) => p.waitForFunction(() => document.querySelector("#authSlot").children.length > 0, null, { timeout: 15000 }).then(() => p.waitForTimeout(500), () => {});
const chartLoaded = (p) => p.waitForFunction(() => document.getElementById("cover").hidden, null, { timeout: 30000 }).then(() => true, () => false);
const frameTf = (p) => p.evaluate(() => {
  const f = document.getElementById("frame"); const u = new URL(f.src, location.href);
  let shown = null; try { shown = f.contentWindow.labChart && f.contentWindow.labChart.tf ? f.contentWindow.labChart.tf : null; } catch (_) {}
  return { src: u.searchParams.get("tf"), saved: JSON.parse(localStorage.getItem("chartHub") || "{}").tf };
});

// ---- Steps 1 to 5, light theme, desktop
{
  const p = await newPage({ width: 1280, height: 800 }, "light", null);
  // 1. A short-label button with a chevron, and the chips 1m 5m 1H D.
  const label = await p.textContent("#tfBtn .tf-short");
  const chev = await p.$$eval("#tfBtn svg use", (u) => u.map((x) => x.getAttribute("href")));
  check(1, "button shows a short label with a chevron", /^(1m|5m|15m|30m|1H|4H|D)$/.test(label) && eq(chev, ["#i-chevron-down"]), `${label} ${chev}`);
  check(1, "chips are 1m 5m 1H D", eq(await chips(p), ["1m", "5m", "1H", "D"]), (await chips(p)).join(" "));
  check(1, "chart loads on first open", await chartLoaded(p));

  // 2. The menu shows MINUTES, HOURS, DAYS with the current row highlighted.
  await openMenu(p);
  const heads = await p.$$eval("#tfMenu .grp-h", (hs) => hs.map((h) => h.innerText.trim()));
  check(2, "menu headers MINUTES HOURS DAYS", eq(heads, ["MINUTES", "HOURS", "DAYS"]), heads.join(","));
  const cur = await p.evaluate(() => {
    const tf = JSON.parse(localStorage.getItem("chartHub") || "{}").tf || "M1";
    const row = document.querySelector('#tfMenu .row.cur');
    const bg = row && getComputedStyle(row).backgroundColor, panel = getComputedStyle(document.getElementById("tfMenu")).backgroundColor;
    return { tf, rowTf: row && row.dataset.tf, highlighted: !!row && bg !== panel, rows: document.querySelectorAll("#tfMenu .row.cur").length };
  });
  check(2, "exactly the current row is highlighted", cur.rows === 1 && cur.rowTf === cur.tf && cur.highlighted, JSON.stringify(cur));
  await p.screenshot({ path: `${DIR}/15-20-look-step2-light-1280.png` });

  // 3. Pick 15 minutes: the chart switches and the button reads 15m.
  await p.click('#tfMenu .pick[data-tf="M15"]');
  const loaded3 = await chartLoaded(p);
  await p.waitForTimeout(1500);   // let a late market echo land (DEBT-109) before reading
  const t3 = await frameTf(p);
  check(3, "pick 15 minutes: chart loaded", loaded3);
  check(3, "button reads 15m and chart tf is M15", (await p.textContent("#tfBtn .tf-short")) === "15m" && t3.saved === "M15", JSON.stringify(t3));
  await p.screenshot({ path: `${DIR}/15-20-look-step3-light-1280.png` });

  // 4. Star 4 hours: a 4H chip appears and survives a reload.
  await openMenu(p);
  await p.click('#tfMenu .row[data-tf="H4"] .star');
  await closeMenu(p);
  check(4, "star 4 hours adds a 4H chip", eq(await chips(p), ["1m", "5m", "1H", "4H", "D"]), (await chips(p)).join(" "));
  await p.reload({ waitUntil: "domcontentloaded" });
  await p.waitForFunction(() => document.querySelector("#tfBtn .tf-short")?.textContent);
  check(4, "4H chip still there after reload", eq(await chips(p), ["1m", "5m", "1H", "4H", "D"]), (await chips(p)).join(" "));

  // 5. Collapse MINUTES, close and reopen: it stays collapsed unless the chart is on a minutes tf.
  const head = '#tfMenu .grp-h[aria-controls="tfgrp-minutes"]';
  await openMenu(p); await p.click(head); await closeMenu(p); await openMenu(p);
  check(5, "on 15m (a minutes tf) MINUTES reopens expanded", (await p.getAttribute(head, "aria-expanded")) === "true");
  await p.click('#tfMenu .pick[data-tf="H1"]');
  await chartLoaded(p); await p.waitForTimeout(1500);
  await openMenu(p); await p.click(head); await closeMenu(p); await openMenu(p);
  const exp5 = await p.getAttribute(head, "aria-expanded"), vis5 = await p.isVisible('#tfMenu .pick[data-tf="M1"]');
  check(5, "on 1H MINUTES stays collapsed after close and reopen", exp5 === "false" && !vis5, `${exp5} rows visible=${vis5}`);
  await p.screenshot({ path: `${DIR}/15-20-look-step5-light-1280.png` });
  await closeMenu(p);
  check("1-5", "no page error", p.errors.length === 0, p.errors.join(" | ").slice(0, 200));
  await p.context().close();
}

// ---- Step 6 screenshots: light and dark, desktop and phone, menu open
for (const preset of ["light", "graphite"]) {
  for (const vp of [{ width: 1280, height: 800 }, { width: 390, height: 844 }]) {
    const p = await newPage(vp, preset, JSON.stringify({ tf: "M5", tfFavs: ["M1", "M5", "H1", "D1"] }));
    // Late layout (the account control loads after Google's script): open at once, wait, check.
    await openMenu(p);
    await p.waitForTimeout(3000);
    const early = await attached(p);
    check(6, `${preset} ${vp.width}px: menu opened during page load stays on its trigger or closes`, early.ok, JSON.stringify(early));
    if (early.open) await closeMenu(p);
    await chartLoaded(p); await settled(p);
    await openMenu(p);   // no pre-scroll: on a phone the click itself scrolls the bar to the button
    await p.mouse.move(vp.width - 5, vp.height - 5);
    await p.waitForTimeout(800);   // any late scroll event has landed
    const m = await p.evaluate(() => { const el = document.getElementById("tfMenu"), r = el.getBoundingClientRect(); return { open: el.matches(":popover-open"), l: r.left, t: r.top, r: r.right, b: r.bottom, w: r.width, vw: innerWidth, vh: innerHeight }; });
    check(6, `${preset} ${vp.width}px: menu still open after the tap`, m.open, JSON.stringify(m));
    const att = await attached(p);
    check(6, `${preset} ${vp.width}px: trigger visible and panel under it`, att.open && att.ok, JSON.stringify(att));
    check(6, `${preset} ${vp.width}px: menu inside the viewport`, m.w > 0 && m.l >= 0 && m.t >= 0 && m.r <= m.vw && m.b <= m.vh, JSON.stringify(m));
    const tag = preset === "light" ? "light" : "dark";
    await p.screenshot({ path: `${DIR}/15-20-look-${tag}-${vp.width}.png` });
    await p.context().close();
  }
}

await browser.close();
console.log(`\n${results.length - failed}/${results.length} checks passed`);
writeFileSync(`${DIR}/15-20-owner-look-shots.json`, JSON.stringify({ base, at: new Date().toISOString(), passed: results.length - failed, total: results.length, results }, null, 2));
process.exit(failed ? 1 : 0);
