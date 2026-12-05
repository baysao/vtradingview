// DEBT-110 check (15-20 Task 1 step 1): every layout listbox item is clickable at 1280 and 360 px on the served hub.
import { homedir } from "node:os"; import { pathToFileURL } from "node:url";
const { chromium } = await import(pathToFileURL(`${homedir()}/.agents/ux-ui-agent-skills/node_modules/playwright/index.mjs`).href);
const b = await chromium.launch({ channel: "chrome" }); const res = {};
for (const w of [1280, 360]) {
  const p = await (await b.newContext({ viewport: { width: w, height: 740 } })).newPage();
  await p.goto("http://127.0.0.1:8770/hub.html"); await p.waitForFunction(() => document.querySelector("#tfBtn .tf-short").textContent);
  await p.evaluate(() => document.getElementById("layout").scrollIntoView({ inline: "center" }));
  await p.click("#layout"); await p.waitForTimeout(200);
  res[w] = await p.evaluate(() => {
    const l = document.getElementById("layoutList"), r = l.getBoundingClientRect(), bar = document.getElementById("barScroll").getBoundingClientRect();
    const items = [...l.querySelectorAll("li")];
    const hit = items.map((li) => { const q = li.getBoundingClientRect(); const e = document.elementFromPoint(q.left + 5, q.top + q.height / 2); return !!e && li.contains(e); });
    return { listTop: r.top, listBottom: r.bottom, barBottom: bar.bottom, items: items.length, visibleItems: hit.filter(Boolean).length };
  });
  
}
console.log(JSON.stringify(res)); await b.close();
const ok = Object.values(res).every((r) => r.visibleItems === r.items);
console.log(ok ? "layout-clip-ok" : "layout-clipped"); process.exit(ok ? 0 : 1);
