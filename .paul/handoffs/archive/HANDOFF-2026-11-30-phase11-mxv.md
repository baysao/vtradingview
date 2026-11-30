# PAUL Handoff

**Date:** 2026-11-30 (evening)
**Status:** paused — phase 11 applied through 11-02, holding before the host deploy (11-03)

---

## READ THIS FIRST

You have no prior context. This document tells you everything.

**Project:** vtradingview — free multi-feed TradingView-style charts (Rust/axum hub, Tauri
desktop, MT5 bridge + manager), synced state in Google accounts.
**Core value:** live charts from deriv/bybit/binance/mt5 — and, since this session, MXV
commodity futures.

---

## Current State

**Milestone:** v0.4 Commodity feed (created this session) — phase 11, 3 plans.
v0.3 (08/09/10) is otherwise complete; its close-out (DEBT-062 phase-09 commit,
DEBT-047 owner gate) still stands from before.

**Phase:** 11 — MXV commodity feed
**Plans:** 11-01 APPLIED · 11-02 APPLIED · 11-03 planned, NOT started (the pause point)

**Loop Position:**
```
PLAN ──▶ APPLY ──▶ UNIFY
  ✓        ✓(01,02)  ○     [11-03's APPLY + both UNIFYs remain]
```

**Debt store:** overdue=0, scheduled=2 (DEBT-057/058), waiting=17, done=43.
DEBT-060 discharged this session.

---

## What Was Done (this session, one sitting)

1. **Discovery (DISCOVERY.md):** FireAnt has a documented REST API at
   `https://api.fireant.vn` — `POST /authentication/login` +
   `/authentication/refresh-token` (programmatic renewal), `GET
   /symbols/{code}/historical-quotes` (full OHLC), `/mxv/market/commodities|contracts`.
   Scraping and firecrawl dropped. Confidence MEDIUM-HIGH.
2. **The count correction (owner-visible):** the MXV table's "44" counts the
   "Mã MXV gắn vào" cells as written; the 16 single-code chains name the base code
   itself. Tradable set = **29 base chains + 28 distinct aliases = 57 codes**.
   `CHAIN_TABLE` pins 57/28 with tests.
3. **11-01 APPLIED:** `crates/sync-commodity` (5th root-workspace member) — the FireAnt
   client (login + refresh-once-on-401, tolerant RFC 3339 dates), the pinned mapping,
   the Redis sink (`mxv:bars:{code}` RPUSH+LTRIM 500, `mxv:quote:{code}`,
   `mxv:meta:{code}`), the poll loop (multi-account `SYNC_FIREANT_ACCOUNTS`
   round-robin per chain), Rustrak error-only + credential scrubber. 22 crate tests;
   249 workspace tests; clippy -D warnings; mnb mutation (MQI silver→copper) red→green.
   Contract doc for 11-02: `docs/commodity-sync.md`.
4. **11-02 APPLIED:** hub `source=mxv` as a side-channel (the bridge-field pattern, NOT
   a `Source` enum member — D-009 parity untouched): `/api/symbols` merges the 57
   entries in every mode; `/api/bars` + ws subscribe read Redis only (aliases resolve
   through the base chain); `REDIS_URL` present = mount or fail the boot
   (`StartError::Mxv`). **DEBT-060 discharged:** the ws upgrade now refuses a
   mismatched/missing Origin in hosted mode before session resolution (the hostile-page
   cookie-ride hole from the phase-10 review) + the guard gains `fec0::/10` and
   `64:ff9b::/96` classes with fixtures. lab.js needed zero changes. mnb
   Origin-removal mutation red→green.

---

## What's In Progress

- **Nothing mid-flight** — the session paused cleanly at the 11-03 boundary.
- 11-01 + 11-02 still await their **UNIFY** (deviation reconciliation) — 8 deviations
  across the two SUMMARYs, all recorded.
- The Redis-holding test halves skip without a live Redis: run the mounted halves with
  `REDIS_TEST_URL=redis://127.0.0.1:6379` once the dev-box Redis is up.

---

## What's Next

**Owner first (DEBT-063):** put the FireAnt accounts into
`SYNC_FIREANT_ACCOUNTS="user1:pass1|user2:pass2"` in `.env` (dev) and `/etc/vtv/env`
(host). Never paste the value into chat.

**Immediate:** `/paul:apply .paul/phases/11-mxv-commodity-feed/11-03-PLAN.md` —
the host deploy (Redis loopback-only unit + sync-commodity unit as mise services on
14.225.216.12, Rustrak project `vtradingview:sync-commodity`, the public chain verify,
the DEBT-041 + DEBT-049 sweep) ending in the owner's dashboard checkpoint.

**After that:** `/paul:unify` 11-01 and 11-02 (before or after 11-03), then the 11-03
checkpoint closes phase 11.

---

## Key Files

| File | Purpose |
|------|---------|
| `.paul/STATE.md` | Live project state (Session Continuity updated for this pause) |
| `.paul/phases/11-mxv-commodity-feed/CONTEXT.md` | The phase's goals + the owner's table |
| `.paul/phases/11-mxv-commodity-feed/DISCOVERY.md` | The FireAnt API findings |
| `.paul/phases/11-mxv-commodity-feed/11-0{1,2,3}-PLAN.md` | The three plans |
| `.paul/phases/11-mxv-commodity-feed/11-0{1,2}-SUMMARY.md` | Applied-plan records (deviations inside) |
| `docs/commodity-sync.md` | The Redis key contract (11-02 codes against it) |
| `crates/sync-commodity/` | The sync service (mapping.rs is the pinned table) |
| `crates/hub-core/src/feeds/mxv.rs` + `src/routes/ws.rs` | The hub side (ws.rs carries the DEBT-060 guard) |
| `.paul/DEBT.toml` | The store (DEBT-063 = the owner credential row) |

**Uncommitted:** the whole session's surface (85 files) rides the tree per
`auto_commit: false` — the phase commit lands at phase close, per the loop.

---

## Resume Instructions

1. Read `.paul/STATE.md` (Session Continuity is the fresh pointer).
2. Confirm DEBT-063 (credentials in env) — the agent never reads the value.
3. Run `/paul:resume` → `/paul:apply .paul/phases/11-mxv-commodity-feed/11-03-PLAN.md`.

---

## Gotchas found this session (live nowhere else)

- `redis 0.27`: `ConnectionManager::new(url)` does not exist —
  `redis::Client::open(url)?.get_connection_manager().await`.
- axum 0.8: route captures are `{name}`, not `:name` (panic: "Path segments must not
  start with `:`"); test handlers need `axum::extract::State` + `.with_state`.
- The repo's `clippy.toml` denies `Iterator::sum` workspace-wide (the orderflow float
  rule) — count with a for-loop even outside orderflow.
- `64:ff9b::10.0.0.1` expands to `0064:ff9b::a00:1` — the NAT64 guard check reads
  `o[0]==0x00 && o[1]==0x64 && o[2]==0xFF && o[3]==0x9B`.
- `fec0::/10`'s mask end is `feff`, not `febf` (`febf` sits inside `fe80::/10`
  link-local, which the guard checks first).
- chrono `NaiveDate` rejects RFC 3339 with a time suffix — FireAnt's `date` fields carry
  `T00:00:00Z`; `fireant.rs`'s `date_part` deserializer splits on `T`.
- Appending a second `check_note` to a DEBT row is a TOML error ("Cannot overwrite a
  value") — dedupe the old one.
- A pre-existing flake: mt5-bridge's `announce::tests::a_422_retries_with_backoff_and_
  clears_on_success` failed once under parallel load, passed alone (recorded in
  11-02-SUMMARY deviation 4).

---

*Handoff created: 2026-11-30T22:00+07:00*
