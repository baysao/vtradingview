# PAUL Handoff

**Date:** 2026-12-02T15:05:00+07:00
**Session:** session-reset (phase boundary)
**Status:** Phase 14 COMPLETE (transitioned, commit 7f5a4b9); milestone v0.4 fully done

---

## READ THIS FIRST

You have no prior context. This document tells you everything.

**Project:** vtradingview
**Core value:** Free multi-feed TradingView-style charts in a browser or desktop app, with each user's layouts and scripts kept in their Google account.

---

## Current State

**Version:** Milestone v0.4 complete (phases 11, 12, 13 + patch 14); PAUL manifest 0.3.0
**Phase:** 14 of 14 — MT5 chart color schemes — COMPLETE
**Loop:** closed (14-02 applied, owner-approved, unified, transitioned at commit `7f5a4b9`)

**Loop Position:**
```
PLAN ──▶ APPLY ──▶ UNIFY
  ✓        ✓        ✓     [Phase 14 closed; v0.4 milestone complete]
```

---

## What Was Done (phase 14, this session)

- 14-02 (corrective plan) applied end to end: the owner's two-level theme
  model (D-040). Three system themes restored as the hub-shell button row;
  the four MT5 schemes are a chart-canvas-only override dropdown with
  `none` (chart follows system); dual-field settings (`preset`/
  `chartPreset`) with 14-01 migration; fresh default Light + none.
- Brand integration (owner ask mid-apply): favicon links on all seven pages,
  theme-following bar icon, engine lockup logos replace the Vela/TV/
  klinecharts marks. `hub-core`'s `resolve()` serves `brand/<file>` (tests
  7/7, clippy clean, hub-server rebuilt).
- Gates: hub.html 8/8 green (fresh served receipts); the 21 engine failures
  are exactly DEBT-064/065's recorded rows. Must-not-break red/green pair
  beside the plan. Owner checkpoint approved; DEBT-066 discharged.
- Phase commit `7f5a4b9` (79 files) + bookkeeping commit; not pushed (R-12).

---

## What's In Progress

- Nothing. The loop is closed and the transition is complete.

---

## What's Next (Route B — the owner's choice)

Milestone v0.4 is 100% complete. Present the choice: next milestone, review,
or stop.

Carried items to surface when relevant (none block anything now):

- **Deploy of the 14-02 surface:** v0.3.12 on vtradingview.com still runs the
  superseded 14-01 grouped-dropdown UI. Deploying was out of scope for 14-02.
- DEBT-064/065 (engine gate failures, 2026-12-31), DEBT-047 (phase-09 exit,
  owner host run), DEBT-063 (FireAnt password rotation; validate-creation
  flags it vacuous), MIRROR_TOKEN rotation (owner call, 2026-11-28 handoff).

---

## Key Files

| File | Purpose |
|------|---------|
| `.paul/STATE.md` | Phase 14 complete; session continuity rewritten |
| `.paul/phases/14-mt5-chart-schemes/14-02-SUMMARY.md` | The authoritative phase-14 close record (AC table, gates, deviations, checkpoint) |
| `.paul/ROADMAP.md` | v0.4 fully done (11-14) |
| `.paul/DEBT.toml` | done=49, waiting=14, scheduled=2, open=0 |
| `hub/theme.js` | Dual-field settings + CHART_KEYS overlay + logo keys |

---

## Gotchas that live nowhere else

- Keep hub pages LF: CRLF on disk makes Chrome's inline-script CSP hash
  mismatch the server's (computed over raw bytes) and the page fails its own
  policy. After editing a hub page, restart hub-server (CSP scans at boot).
- The light preset's `accentInk` is now `#1a1407` (4.92:1 on the amber
  accent); do not revert to white (3.72:1 fails axe).
- `CHART_KEYS` in `hub/theme.js` is the overlay allowlist: an MT5 scheme must
  never copy shell keys (`bg`, `panel`, `text`, ...).
- The search field is 220px (`--q-w`) to keep the 1280px bar layout with the
  logo icon; D-019's sideways scroll still starts below 1280.
- Standing rule: do not re-propose the TradingView design system.

---

## Resume Instructions

1. Read `.paul/STATE.md` for the full position.
2. Present Route B: next milestone, review, or stop.

---

*Handoff created: 2026-12-02T15:05:00+07:00 (transition close)*
