# PAUL Handoff

**Date:** 2026-12-02T09:50:00+07:00
**Session:** session-reset (plan)
**Status:** session-reset (planning): phase 14 planning (14-01..14-02) done

---

## READ THIS FIRST

You have no prior context. This document tells you everything.

**Project:** vtradingview
**Core value:** Free multi-feed TradingView-style charts in a browser or desktop app, with each user's layouts and scripts kept in their Google account.

---

## Current State

**Version:** 0.4.0 (milestone v0.4 core complete; phase 14 = patch)
**Phase:** 14 of 14-listed — MT5 chart color schemes (patch on v0.4)
**Plan:** 14-02 — created, awaiting APPLY. 14-01 shipped but its UX is SUPERSEDED.

**Loop Position:**
```
PLAN ──▶ APPLY ──▶ UNIFY
  ✓        ○        ○
```

---

## What Was Done

- The owner reversed the shipped 14-01 direction at /paul-discuss on
  2026-12-02: system and chart are two independent levels. Captured in
  CONTEXT.md (SUPERSEDES 14-01 decisions 3 & 4) and as D-040 in DECISIONS.md.
- 14-01 is SUPERSEDED, not finished as-is: its grouped 7-preset dropdown,
  default MT5 Color on White, and shell-recoloring MT5 schemes are replaced.
- 14-02-PLAN.md written (corrective): three-button system row in hub.html;
  separate chart-only MT5 override dropdown with `none`; dual-field settings
  (`preset`/`chartPreset`) with migration; chart-level-only overlay in
  HubThemeApply; fresh default Light + none. 3 tasks + blocking owner checkpoint.
- R-7 probe recorded as a Fact: the must-not-break command exits 0 and is RED
  on the 14-01 tree (`{"up":"#1d1b18","bg":"#ffffff"}`, no chartPreset).
- STATE/DECISIONS/ROADMAP-deferred/paul.toml/ledger synced.

---

## What's In Progress

- Nothing mid-flight. 14-02 is ready for APPLY. Do NOT apply 14-01 (superseded).

---

## What's Next

**Immediate:** review 14-02-PLAN.md, then
`/paul:apply .paul/phases/14-mt5-chart-schemes/14-02-PLAN.md`

**After that:** UNIFY 14-02, then Route B. Do NOT touch 14-01's UNIFY — its
checkpoint is closed as overtaken (R-15), and DEBT-066 is re-anchored to 14-02.

---

## Key Files

| File | Purpose |
|------|---------|
| `.paul/STATE.md` | Live project state (top block + D-040 row) |
| `.paul/DECISIONS.md` | D-040 (two-level theme model) |
| `.paul/phases/14-mt5-chart-schemes/CONTEXT.md` | Revised owner decisions + ceilings |
| `.paul/phases/14-mt5-chart-schemes/14-02-PLAN.md` | The executable corrective plan |
| `.paul/phases/14-mt5-chart-schemes/14-01-SUMMARY.md` | Shipped 14-01 (superseded) |

---

## Resume Instructions

1. Read `.paul/STATE.md` for latest position
2. Run `/paul:apply .paul/phases/14-mt5-chart-schemes/14-02-PLAN.md`

---

## Gotchas that live nowhere else

- The four MT5 preset colour objects in `hub/theme.js` are the chart-colour
  source of truth — do not change them. `HubThemeKeys` and the CSS-variable
  push loop must stay shell-only; MT5 schemes must never copy `bg`/`panel`/
  `text` into the composed theme (that is the planted defect).
- Standing owner rule: do not re-propose the TradingView design system.
- No native `<select>` for either theme control — reuse the button-triggered
  ARIA listbox at `hub.html:483-528`, full keyboard parity.
- Obscura blocks loopback; use Playwright MCP for the served browser pass.
- Engines (vela/lightweight/klinechart) read chart colours off HubTheme and
  need no edit. DEBT-064 (vela) + DEBT-065 (lightweight/klinechart) gate
  failures are scheduled 2026-12-31 and out of scope.
- DEBT-066 (owner visual UAT) is re-anchored by 14-02 Task 3 to
  14-02-SUMMARY.md; it is owner-only and cannot be self-discharged (R-11).
- v0.3.12 stays live; no deploy/version bump in 14-02.

---

*Handoff created: 2026-12-02T09:50:00+07:00*
