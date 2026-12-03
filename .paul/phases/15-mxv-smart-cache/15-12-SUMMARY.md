---
phase: 15-mxv-smart-cache
plan: 12
subsystem: ui
tags: [vela, lab.js, shared-cache, source-switch]
completed: 2026-12-03
description: "Every symbol, source or timeframe switch keeps the bars on screen; a shared bars series across sources; a failed switch keeps the old chart"
type: Summary
about: "vtradingview"
---

# Phase 15 Plan 12: keep the bars on a switch — Summary

**Switches keep the bars on screen and load the new source on demand; a shared series per symbol and timeframe across sources; a failed switch leaves the chart and feed on what is shown. Committed on fix/15-12-keep-bars (bb00dde, a15608c, a64038c), not pushed, not deployed.**

## Performance

| Metric | Value |
|--------|-------|
| Tasks | 3 of 3 completed |
| Files modified | 1 code (hub/lab.js); 3 phase files |
| Commits | bb00dde, a15608c, a64038c |

## Acceptance Criteria Results

| Criterion | Status | Notes |
|-----------|--------|-------|
| AC-1: Old bars stay during any switch | Pass | Browser: symbol and timeframe switches never sampled an empty chart (min bars never 0). Same-symbol source switch covered by the timeframe flip (D-036) |
| AC-2: New data on demand, updated in place | Partial | No in-place setter in Vela; the swap is a `setMarket` reload from the warm series. Same-symbol switch reloads via the flip (browser: FireAnt prices drawn) |
| AC-3: Source commits after bars arrive | Pass | Browser: feed reads dnse until the FireAnt answer is non-empty, then fireant |
| AC-4: Empty source keeps old bars and says so | Pass (bars, feed); note not seen | Browser with FireAnt stubbed to empty: drawn 45.6 (DNSE), feed dnse. The note posts only in an embedded frame (DEBT-083) |
| AC-5: Least waiting, cached draw at once | Partial | Cached switch: fetch answered from memory; Vela's own redraw takes about 0.5 s (measure file) |
| AC-6: Cold start shows a visible state, not white | Not done | Cold start keeps Vela's own cover, unchanged. Not in this apply |
| AC-7: Browser measurement recorded | Pass | `15-12-switch-measure.txt` (before, after, judge-fix runs) |
| AC-8: No deploy without the owner's go | Held | Not deployed |

## Must Not Break

| Sentence | Kind | Level | Red run | Green run |
|----------|------|-------|---------|-----------|
| If a switch blanks a chart that still has bars, leaves the page white, or leaves the feed on a source with no bars, the owner stops trusting the charts. | main-flow | bounded | `15-12-mnb-red.txt`: planted guard deleted, count 0 vs expected 1, FAIL as intended | `15-12-mnb.txt`: node --check exit 0; guard count 1, PASS |

The check is a grep for the empty-bars guard line, so it proves the guard is present, not that it works. The browser runs prove the behaviour. The first draft of the check grepped the function name, which stayed present with the guard removed; it was revised during apply.

## Judge Rounds

1 round. Judge: an independent subagent on a different model (opus), read-only, reviewing the diff bb00dde..a15608c. Verified by reading the code paths, not by the harness. Findings: 8 accepted and fixed (1, 2, 3, 4, 5, 8, 9, 10), 0 rejected, 3 deferred (6, 7, 11 as DEBT-084, DEBT-086; the remainder of 5 as DEBT-085), 2 with no action (12, 13). Triage: `15-12-judge.md`.

Last verdict, quoted from the reviewer's report: "NOT READY: findings 1 and 2 put the wrong broker's prices and stale candles on screen as current, 3 and 4 are unguarded races, and 5 leaves the cover up on the exact failure keepLastGood exists to handle."

Outcome: unreviewed after the fixes. The fixes were tested in the browser for findings 1 and 5 only; findings 2, 3 and 4 were fixed by reading the code path and not run. A second judge round on a64038c would close this.

## Accomplishments

- Switches never blank the chart: the old bars stay until new ones arrive, verified in the browser for symbol and timeframe switches.
- One shared bars series per symbol and timeframe across sources, bounded at 60 keys of 10,000 bars.
- A failed source switch keeps the chart and feed on what is shown, and clears the hub's cover (browser-verified for the chart and feed; the hub cover not seen, page not framed).

## Task Commits

| Task | Commit | Type | Description |
|------|--------|------|-------------|
| Task 1: measure today's switch | (phase files) | docs | before-run in 15-12-switch-measure.txt |
| Task 2: keep the bars, load on demand | bb00dde | fix | keepLastGood, barsCache, source commit after bars |
| Task 3: browser run | (phase files) | docs | after-run in 15-12-switch-measure.txt |
| Shared series across sources | a15608c | fix | one series per symbol and timeframe; empty-source check on the source alone |
| Judge-round fixes | a64038c | fix | merge before draw, freshness gate, switch token, failure path, bounded cache |

## Files Created/Modified

| File | Change | Purpose |
|------|--------|---------|
| `hub/lab.js` | Modified | switch path, shared series, failure path |
| `.paul/phases/15-mxv-smart-cache/15-12-PLAN.md` | Created | plan (must-not-break check revised during apply) |
| `.paul/phases/15-mxv-smart-cache/15-12-switch-measure.txt` | Created | browser measurements, before and after |
| `.paul/phases/15-mxv-smart-cache/15-12-mnb.txt`, `15-12-mnb-red.txt` | Created | must-not-break green and red runs |
| `.paul/phases/15-mxv-smart-cache/15-12-judge.md` | Created | judge-round triage |
| `.paul/phases/15-mxv-smart-cache/15-12-SUMMARY.md` | Created | this file |

## Decisions Made

| Decision | Rationale | Impact |
|----------|-----------|--------|
| Same-symbol source switch is forced through a timeframe flip (M1 to M5 to M1) | Vela ignores setMarket for an unchanged symbol and timeframe; owner chose this over a per-source symbol key and over a Vela bundle edit (D-036) | Brief visible flicker on source-only switches |
| One shared bars series per symbol and timeframe across sources | Owner direction 2026-12-03: earlier data from any source should be kept and shared | Reverses the earlier CONTEXT.md rule "do not merge bars from two sources" (CONTEXT.md not yet updated). Overlapping times take the source asked last. Anchor mismatch risk: DEBT-084 |
| Cache served only while its newest bar is recent (two bar periods) | Vela's gap fill must get the missing candles, not a stale copy | Old series wait for the network on a switch |

## Deviations from Plan

### Summary

| Type | Count | Impact |
|------|-------|--------|
| Auto-fixed | 1 | Must-not-break check revised: the first grep could not fail |
| Scope additions | 2 | Shared series across sources; judge-round fixes (8 findings) |
| Deferred | 4 | DEBT-083 to DEBT-086 |

**Total impact:** The plan's "no in-place update" and "cold start indicator" items are open. The shared-series direction came from the owner mid-plan.

### Deferred Items

| Debt row | What is deferred | Trigger | Check |
|----------|------------------|---------|-------|
| DEBT-082 | Same-symbol source switch (done via D-036) | `event:owner-decision-source-switch` | `text_present` DECISIONS.md (passes) |
| DEBT-083 | Empty-source note only shows in an embedded frame; verify framed | `event:15-12-framed-check` | `text_present` measure file "framed" |
| DEBT-084 | Sources anchoring D1/H4 bars differently could duplicate candles; owner decision on sharing | `event:owner-decision-shared-series` | `file_exists` 15-12-anchor-check.txt |
| DEBT-085 | After a failed same-symbol switch, the hub still saves the failed broker | `event:15-12-hub-broker` | `file_exists` 15-12-hub-broker.txt |
| DEBT-086 | Timeframe flip echoes market events (double save); double network call on a stale switch | `event:15-12-perf` | `file_exists` 15-12-perf.txt |

## Issues Encountered

| Issue | Resolution |
|-------|------------|
| Obscura blocks 127.0.0.1 (SSRF guard) | Playwright for local runs (fallback case in CLAUDE.md) |
| Local proxy does not upgrade websockets (`/ws` errors in console) | Harness artifact; not a code failure |
| Disk full (C: at 100%, 0 free) during the judge-fix round; one navigation failed with ENOSPC, then worked | Free space returned between checks (cause not identified); commit a64038c succeeded |
| The live FireAnt and DNSE FPT prices converged | Browser tests scale FireAnt by 1.05 to tell the sources apart |
| "Stuck Loading" not reproduced in any run | Owner's exact steps needed |

## Next Phase Readiness

**Ready:**
- Shared series and failure path are on the branch and tested for the main switches.

**Concerns:**
- AC-2 and AC-5 partial; AC-6 not done.
- Judge fixes not re-reviewed.
- Not pushed; not deployed.
- `.paul/CONTEXT.md` still says "do not merge bars from two sources"; needs update to match the owner's decision.
- DEBT-083 to DEBT-086 open.

**Blockers:**
- None for the branch. Deploy needs the owner's go (AC-8).

## Reflect and RSI

- reflect: deferred to phase close (reflect: pstack) — this is not the last plan of phase 15 (15-13 is planned, not applied)
- instruction edits proposed: none
- rsi: deferred to phase close (reflect: pstack)

---
*Phase: 15-mxv-smart-cache, Plan: 12*
*Completed: 2026-12-03*

## Deployment

Deployed 2026-12-03 on owner go. Served revision: `0441a23` (includes `4941c15` and the hub label fix on `fix/15-12-hub-label`). Evidence: `15-12-deploy.txt`.
- Host edits (8 uncommitted files) were backed up and stashed, not restored: decision open.
- One incident: a hub.html change needs a `vtv.service` restart (CSP hashes computed at start). Live hub broke until restart; fixed.
- Live checks: same-symbol switch clears the cover; failed source switch keeps the chart and reverts the hub label. Gap fill, race ordering and framed note not checked live.
