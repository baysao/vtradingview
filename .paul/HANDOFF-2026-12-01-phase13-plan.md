# PAUL Handoff

**Date:** 2026-12-01T19:25:00+07:00
**Session:** phase-13 planning (biquote feed)
**Status:** session-reset (planning): phase 13 planning (13-01) done

---

## READ THIS FIRST

You have no prior context. This document tells you everything.

**Project:** vtradingview
**Core value:** Free multi-feed TradingView-style charts in a browser or desktop app, with each user's
layouts and scripts kept in their Google account.

---

## Current State

**Version:** 0.3.0 (host runs v0.3.8; the repo version bump is 13-01 Task 6's)
**Phase:** 13 of v0.4 — Biquote feed
**Plan:** 13-01 — created, awaiting approval

**Loop Position:**
```
PLAN ──▶ APPLY ──▶ UNIFY
  ✓        ○        ○
```

---

## What Was Done

- Route B answered (2026-12-01): the owner chose the next phase — the
  biquote feed (https://biquote.io, REST-only OHLC, 2,093 symbols, no API key).
- /paul:discuss ran: facts measured live (the ohlc endpoint shape, the 1m..1d
  interval set, /api/symbols 2,093 rows, NO quote/ws endpoints, swagger absent
  — the nodeatom ref impl is the oracle); three owner decisions taken.
- `.paul/phases/13-biquote-feed/CONTEXT.md` written (the discuss handoff).
- `/paul:plan` ran: `.paul/phases/13-biquote-feed/13-01-PLAN.md` created
  (6 tasks: discovery+client, poller+cache write-through, ws/bars/symbols
  wiring, DEBT-057, DEBT-058, gates+deploy+checkpoint).
- STATE/ROADMAP/paul.toml/ledger synced; phase 13 registered in the roadmap.

---

## What's In Progress

Nothing mid-flight: this is a clean planning boundary. 13-01 is unapproved
and nothing is applied. The plan's surface (hub-core + hub-server + manager
scrub) is uncommitted (auto_commit false; the phase commit lands at close).

---

## What's Next

**Immediate:** review and approve 13-01, then
`/paul:apply .paul/phases/13-biquote-feed/13-01-PLAN.md`

**After that:** /paul:unify 13-01 → the phase-13 close.

---

## Key Files

| File | Purpose |
|------|---------|
| `.paul/STATE.md` | Live project state |
| `.paul/ROADMAP.md` | Phase overview (13 registered) |
| `.paul/phases/13-biquote-feed/13-01-PLAN.md` | The plan APPLY runs |
| `.paul/phases/13-biquote-feed/CONTEXT.md` | The discuss handoff (owner decisions + measured facts) |

---

## Session Gotchas (this session's, live nowhere else)

- ygrep takes a single query arg (no path arg): run it from the repo root,
  scope with nothing — the workspace index is per-cwd (measured).
- The upstream's `volume` is always 0; `tickVolume` carries data. The plan
  pins volume = tickVolume (AC-1).
- CI must never poll biquote.io (the phase-01 live-upstream rule): fixtures
  only; the rate-limit measurement runs from the dev box (Task 1).

---

## Resume Instructions

1. Read `.paul/STATE.md` for latest position
2. The loop is `✓○○` (planned): review 13-01, then `/paul:apply`

**Or simply run:** `/paul:resume`

---

*Handoff created: 2026-12-01T19:25:00+07:00*
*This file is the single entry point for fresh sessions*
