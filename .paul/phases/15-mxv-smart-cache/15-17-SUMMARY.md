---
phase: 15-mxv-smart-cache
plan: 17
status: applied and deployed (0.3.36); AC-10 partial
date: 2026-12-03
type: Summary
about: "vtradingview"
---

# 15-17 SUMMARY: Redis read-through cache

## What shipped (working tree, uncommitted, not deployed)

- `crates/hub-core/src/market/bar_cache.rs`: `bars:v2:{tf}:{symbol}` string keys, `SET ... EX tf.secs()`,
  `get_or_fetch` with one lock per key (concurrent misses make one origin call), a Redis read error
  counts as a miss, a failed or empty fetch stores nothing.
- `crates/hub-core/src/market/origin.rs`: `OriginFetch` seam plus `LiveOrigin`: deriv, bybit and binance
  through `BarsCache::get(Freshness::Fresh)` (keeps the per-source budget), biquote through
  `BiquoteClient::ohlc`, dnse through `sync_dnse::client::fetch_ohlc` (STOCK), fireant through
  `FireAntApi::history_page`, mxv through `FireAnt::bars` on the base chain. Credentials from
  `SYNC_DNSE_ACCOUNTS` and `SYNC_FIREANT_ACCOUNTS` (first account), read once at boot, never logged.
  `unsupported()` refuses fireant and mxv intraday and dnse H4 (D-052).
- `crates/hub-core/src/market/relation.rs` plus `routes::market::build_relation`: `symbols:relation`
  holds the `/api/instruments` body; a boot build (after 20 s for the catalog's first refresh), then every
  `SYMBOLS_INTERVAL` s (default 3600); an empty build keeps the key; a missing key is built on request.
- `routes/market.rs`: `/api/bars` is one path for every non-bridge source (validation keeps each
  source's earlier status and text). Removed: bars_mxv, bars_biquote, bars_dnse, the shared-ring reads,
  stale-on-error (`with_stale_age`, `mxv_bars_response`) and every `touch_demand` call on the bars path.
- `lib.rs`: `AppState.bar_cache`, `AppState.origin`, `cache_name`, the relation timer.
- `Cargo.toml`: hub-core depends on sync-dnse (path).
- DEBT-093 clippy fixes in the sync crates (no behaviour change).

## Import boundary
Only public client functions came in: `sync_dnse::client::fetch_ohlc`, `sync_dnse::config::parse_accounts`,
`sync_fireant::fireant::{FireAntApi, FireAnt}`, `sync_fireant::config::parse_accounts`. No sink, session,
demand or poller code is called by the hub.

## Task results

| Task | Status | Qualify | Evidence |
|------|--------|---------|----------|
| 1 Measure | DONE | PASS | 15-17-measure.txt; found F10 (FireAnt and MXV are D1 only) and F11 (DNSE has no H4): owner chose D1 only (D-052) |
| 2 bar_cache | DONE | PASS | tests/bar_cache.rs AC-1, AC-2, AC-4; lib unit tests key and ttl |
| 3 origin | DONE_WITH_CONCERNS | PASS (scoped) | dispatch per wire tested through the seam (AC-5); real dnse and fireant network calls not exercised (hosts are constants in the sync crates); credentials not on this machine's env |
| 4 Route rewire | DONE | PASS | AC-3, AC-6, AC-8 tests; full hub-core suite 303 pass with test-idp |
| 5 Relation | DONE | PASS | tests/relation.rs (AC-7) |
| 6 MNB and clippy | DONE | PASS | 15-17-mnb-red.txt (both plants fail), 15-17-mnb.txt (8 pass), workspace clippy clean, DEBT-093 done |
| 7 Credentials | DONE | - | DEBT-096 done (names present on host) |
| 8 Deploy and live check | DONE_WITH_CONCERNS | partial | vtv 0.3.36 live; DEBT-099, DEBT-100, DEBT-101 open; DEBT-098 stays waiting |

## Acceptance criteria

| AC | Result | Evidence |
|----|--------|----------|
| AC-1 hit makes no origin call | PASS | ac1_second_load_is_a_hit_with_no_origin_call; local run: binance BTCUSDT M1 651 ms then 110 ms, hits 1 misses 1 (15-17-local-check.txt) |
| AC-2 TTL = timeframe | PASS | ac2 asserts TTL in (secs-5, secs] for all 7 tfs and a refetch after expiry; local run TTL 59 s |
| AC-3 one entry per normalized symbol | PASS | dnse to fireant (D1) and binance to bybit share, distinct symbols differ |
| AC-4 one origin call for 20 concurrent misses | PASS | ac4 |
| AC-5 every wire reaches its origin; failure 502 verbatim, nothing stored | PASS, narrowed by D-052 | ac5 tests (fireant and mxv at D1; refusals make 0 calls) |
| AC-6 `to` and bridge skip the cache | PASS | ac6 |
| AC-7 relation stored, one GET per request | PASS | relation.rs: byte-equal stored body, SMEMBERS count unchanged across a request, empty rebuild keeps the key |
| AC-8 metrics, no demand writes | PASS | ac8; local run demand:shared 0 members |
| AC-9 clippy -D warnings | PASS | justrust clippy --workspace --all-targets -- -D warnings: ok |
| AC-10 live | PARTIAL | 0.3.36 deployed: hits, TTL, no demand, clean journal pass; dnse 404 (DEBT-099), mxv [] (DEBT-100); 15-17-live.txt |

## Deviations
- Plan Task 5 said to move the builder into relation.rs; it stayed in routes/market.rs as
  `build_relation` (called by relation.rs) to keep the diff small. Output unchanged.
- The `result_large_err` lint is allowed on three route helpers whose error is the HTTP response itself.
- Tests changed to the new semantics, none deleted without a replacement: dnse_bars (origin, not the
  sync ring), biquote_routes (`bars:v2` hit; the stale-on-error test is now the 502-with-cause test),
  instruments_facets (clears `symbols:relation` first, see Issues).
- The lib test `stale_non_mxv_carries_age_header` was deleted with `with_stale_age` (D-051b). DEBT-079
  carries a superseded note.

## Issues found
- `instruments_facets` failed once when the suite ran in parallel and passed alone. Cause (inferred): it
  could read a `symbols:relation` key another test binary stored in the same Redis db. Fixed by deleting
  the key at the test's start; 3 related binaries pass sequentially. Test binaries still share one db
  per pid modulo 15, which is older and not fixed here.
- Local start with the repo `.env` fails on PUBLIC_ORIGIN (hosted switches); the local check ran with
  `AUTH_ENABLED=false PUBLIC_ORIGIN= DATABASE_URL=`, the same overrides `mise run dev:hub` uses.
- A FireAnt FPT intraday chart now shows the 502 cause. Before the flush it showed DNSE-written bars from
  the shared ring. This follows from D-052; the owner may want the hub's FireAnt chip to offer D1 only.

## Risk carried
Stale-on-error is gone (D-051b, plan risk block). DEBT-097 tracks the owner review after a week live.

## Debt
- Done: DEBT-093.
- Waiting (owner): DEBT-096 credentials, DEBT-097 stale review, DEBT-098 deploy go and AC-10.
- Out of scope as planned: DEBT-070..075, DEBT-081 (sync path replaced), DEBT-084, DEBT-091.

## Next
Owner sets the credentials (Task 7), then says go for the deploy (Task 8, mise-best-practice, syncs stay
stopped). After AC-10 passes: UNIFY 15-17.
