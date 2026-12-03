---
phase: 15-mxv-smart-cache
plan: 12
status: APPLIED (not deployed, not committed, not unified)
description: "Every switch keeps the bars on screen and fetches new data on demand; partly met (see open items)"
---

# 15-12 SUMMARY: keep the bars on a switch

## Built
- `hub/lab.js`:
  - `barsCache` (Map): the last full load per source|symbol|tf, in memory for the page. A warm combination is answered at once from memory, and a fresh copy is fetched behind it (`history()`).
  - `window.keepLastGood(d)`: a `set` message no longer commits `LabURLSource` first. It fetches the target's bars; only when they are non-empty does it commit the source and call `labChart.setMarket`. Otherwise the chart and feed stay, and a note is posted (embedded pages only).
- Removed: the line that set `LabURLSource` before any data arrived.

## Acceptance criteria
| AC | Result | Evidence |
|---|---|---|
| AC-1 old bars stay during a switch | pass for symbol and timeframe switches; not for same-symbol source switch | measure file, "after" 2 and 3 (min bars never 0) |
| AC-2 new data on demand, updated in place | partly: Vela has no in-place setter, so the swap is a `setMarket` reload; same-symbol source switch does not reload | measure file, "after" 1 |
| AC-3 source commits after bars arrive | pass | measure file, "after" 1: LabURLSource changed only after the fetch |
| AC-4 empty source keeps old bars and says so | bars and feed kept: pass (forced empty). Note: not verified, it only posts inside an embedded frame | measure file, "after" 5 |
| AC-5 least waiting, cached draw at once | partly: cache answers the fetch at once; Vela's redraw takes about 0.5 s | "after" 4 |
| AC-6 cold start indicator | not done: cold start keeps Vela's own cover (unchanged) | n/a |
| AC-7 browser measurement | done, with the local proxy (no websocket) | measure file |
| AC-8 no deploy without go | held | n/a |

## Must-not-break
`grep -c 'if (!bars.length) throw new Error("no bars");' hub/lab.js` = 1; planted copy (guard deleted) = 0. The first draft of the check grepped the function name, which stayed present with the guard removed; revised in the plan.

## Measurements
- Before (live): no blank sample in 3 switches. Same-symbol source switch committed the feed to fireant at once with DNSE bars kept. The stuck "Loading..." was NOT reproduced.
- After (local): see `15-12-switch-measure.txt`.

## Deviations from the plan
- Vela exposes no in-place data setter (only setMarket, setTF, barCount and others), so "update in place" is a reload from the warm cache.
- Same-symbol source switch (FPT DNSE to FireAnt, same timeframe) does not reload. The feed now reads fireant while the chart shows DNSE bars until the next reload. This is the owner's original case and it is still open.

## Open items
1. Same-symbol source switch: needs a way to make Vela re-request history for the same symbol (not found in setMarket). Options: force a timeframe change and back (visible flicker), or a Vela-side hook. Owner decision needed on the trade-off.
2. Vela's redraw on a cached switch is about 0.5 s; not measured further.
3. The stuck "Loading..." is still not reproduced; the owner's exact steps are needed.
4. The note needs a framed check (hub frame with embed=1).

## Environment notes
- Obscura blocks 127.0.0.1 (SSRF guard); the browser run used Playwright for the local page (fallback allowed by CLAUDE.md).
- The local proxy does not upgrade websockets, so `/ws` errors appear in the console. Harness artifact.

## Files
- `hub/lab.js` (modified, uncommitted)
- `.paul/phases/15-mxv-smart-cache/15-12-switch-measure.txt`
- `.paul/phases/15-mxv-smart-cache/15-12-PLAN.md` (must-not-break check revised)
