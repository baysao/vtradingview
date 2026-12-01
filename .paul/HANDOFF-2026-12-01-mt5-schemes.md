# PAUL Handoff

**Date:** 2026-12-01T20:05:00+07:00
**Session:** session-reset (plan)
**Status:** session-reset (planning): phase 14 planning (14-01) done

---

## READ THIS FIRST

You have no prior context. This document tells you everything.

**Project:** vtradingview
**Core value:** Free multi-feed TradingView-style charts in a browser or desktop app, with each user's layouts and scripts kept in their Google account.

---

## Current State

**Version:** 0.4.0 (milestone v0.4 core complete; phase 14 = patch)
**Phase:** 14 of 14-listed — MT5 chart color schemes (patch on v0.4)
**Plan:** 14-01 — created, awaiting APPLY

**Loop Position:**
```
PLAN ──▶ APPLY ──▶ UNIFY
  ✓        ○        ○
```

---

## What Was Done

- /paul:discuss for phase 14: the 4 MT5 chart color schemes return as a
  FRESH PORT from branch commit 503917d (they shipped inside the rejected
  phase-14 TradingView design system and were reverted on main with it).
- Owner decisions: fresh port, not cherry-pick; patch on v0.4; preset
  picker becomes a grouped dropdown (white-background group first, then
  black); default preset = MT5 Color on White.
- 14-01-PLAN.md written (hub/theme.js presets + HubThemeApply override +
  default switch; hub.html grouped ARIA-listbox dropdown; gate sweep with
  re-stamped receipts; mnb red/green; owner human-verify checkpoint).
- STATE/ROADMAP/paul.toml/ledger synced.

---

## What's In Progress

- Nothing mid-flight. 14-01 is ready for APPLY.

---

## What's Next

**Immediate:** `/paul:apply .paul/phases/14-mt5-chart-schemes/14-01-PLAN.md`

**After that:** UNIFY 14-01, the phase commit, then Route B.

---

## Key Files

| File | Purpose |
|------|---------|
| `.paul/STATE.md` | Live project state |
| `.paul/ROADMAP.md` | Phase overview (phase 14 row added) |
| `.paul/phases/14-mt5-chart-schemes/CONTEXT.md` | Owner decisions + ceilings |
| `.paul/phases/14-mt5-chart-schemes/14-01-PLAN.md` | The executable plan |

---

## Resume Instructions

1. Read `.paul/STATE.md` for latest position
2. Run `/paul:apply .paul/phases/14-mt5-chart-schemes/14-01-PLAN.md`

---

## Gotchas that live nowhere else

- Source of truth for preset values: `git show 503917d:hub/theme.js` on
  branch `phase-14-design`. Copy ONLY the four mt5-* presets and the
  HubThemeApply upVol/lines override. The tradingview-light/dark presets in
  that file are the REJECTED direction; do not copy them.
- Standing owner rule: do not re-propose the TradingView design system.
- DEBT-064 (vela.html's own gate failures, scheduled 2026-12-31) is named
  out-of-scope in 14-01; its rows are the recorded waiver in the gate run.

---

*Handoff created: 2026-12-01T20:05:00+07:00*
