# PAUL Handoff

**Date:** 2026-12-01T05:55:00+07:00
**Session:** phase-13 apply + unify + transition (milestone v0.4 close)
**Status:** session-reset (phase): phase 13 closed; milestone v0.4 complete

---

## READ THIS FIRST

You have no prior context. This document tells you everything.

**Project:** vtradingview
**Core value:** Free multi-feed TradingView-style charts in a browser or desktop app, with each user's
layouts and scripts kept in their Google account.

---

## Current State

**Version:** 0.3.0 (host runs v0.3.11)
**Milestone:** v0.4 Commodity feed — COMPLETE (phases 11, 12, 13)
**Phase:** 13 (Biquote feed) — closed
**Loop:** ✓✓✓ (IDLE; Route B pending the owner's choice)

---

## What Was Done

- 13-01 applied end to end and deployed (hub v0.3.11 live on
  vtradingview.com): the biquote source — REST client, pinned 2,093-symbol
  catalog, 5 s poller through the phase-12 cache, ws + /api/bars +
  /api/symbols + instruments wiring, the Biquote picker chip + status
  lights, lab.js normalization.
- The owner checkpoint APPROVED (after two mid-checkpoint fixes: the
  offline dot — /api/status lacked mxv/biquote blocks — and the symbol
  list answer: the shared instrument search).
- UNIFY + transition done: SUMMARY (8 deviations), Reflect/RSI lines
  (lite: reflect none, rsi no candidate), debt gate phase-13-exit clear,
  PROJECT/ROADMAP/STATE evolved, phase commit 61ca73e (not pushed; R-12).
- DEBT-057 + DEBT-058 discharged; DEBT-064 filed (vela.html's pre-existing
  gate failures — it has never passed a gate set).
- Disk cleanup (owner ask): 16.6 GB freed (cargo clean 11.9, target-zigbuild
  1.3, registry/src 3.0). C: now 19 GB free. Next build recompiles from
  scratch.

---

## What's Next (Route B — the owner's pick)

Milestone v0.4 is complete. The choice is the owner's:
[1] start the next milestone, [2] review accomplishments, [3] stop.

Standing items regardless: DEBT-047 (phase-09 owner gate, due 2026-12-04),
the FireAnt password rotation (DEBT-063), the MIRROR_TOKEN rotation owner
call, the push of the two unpushed phase commits (R-12: CI-unproven).

---

## Key Files

| File | Purpose |
|------|---------|
| `.paul/STATE.md` | Live project state (milestone complete) |
| `.paul/ROADMAP.md` | Phases 11-13 complete |
| `.paul/phases/13-biquote-feed/13-01-SUMMARY.md` | The plan's record (8 deviations) |
| `.paul/phases/13-biquote-feed/DISCOVERY.md` | The measured biquote limits |

---

## Session Gotchas (this session's, live nowhere else)

- The hub wire's Bar.time is epoch SECONDS; a new feed dividing wrong
  (ms) reads Fresh forever and silently disables stale-on-error.
- Third-party wire casing must be pinned (`rename = "tickVolume"`).
- /api/status[b.id] drives the picker dots — a new source needs its block
  or the chip reads offline forever (mxv rode this gap for two phases).
- The dev redis carries real rings; biquote's test suite isolates via a
  run-unique DB (/{pid%15+1}) + run-unique catalog symbols.
- Registry versions are per-app: vtv's line was at 0.3.10 (the manager's
  0.3.19 is separate); deploys need the mise install dir wiped first.

---

## Resume Instructions

The marker (`.paul/session-reset.json`) carries the ONE next action:
present Route B to the owner. Nothing else is mid-flight.

**Or simply run:** `/paul:resume`

---

*Handoff created: 2026-12-01T05:55:00+07:00*
