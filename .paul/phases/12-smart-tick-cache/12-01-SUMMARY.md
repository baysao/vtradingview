---
phase: 12-smart-tick-cache
plan: 01
type: Summary
about: vtradingview
---

# 12-01 SUMMARY: the Redis bars layer

## Landed State

`crates/hub-core/src/market/redis_bars.rs` — the standalone layer 12-02 wires:

- `RedisBars::connect(url)` (eager, MxvSource's contract: never half-mount),
  `record(source, tf, symbol, bars)` (LINDEX last ts → skip ≤ ts → RPUSH fresh
  → LTRIM -cap; full overlap = no-op; no DEL), `read(...) → Fresh(Vec<Bar>) |
  Stale(Vec<Bar>) | Miss` (freshness = newest bar's age vs the tf window).
- Tuning pinned per tf: freshness M1 10s / M5 30s / M15+M30+H1 60s / H4+D1
  300s; caps M1+M5 5,000 / M15+M30+H1 2,000 / H4+D1 500. `RedisBars::with_cap`
  is the test constructor (eviction observable without 5,000 records).
- Keys: `bars:{source}:{tf}:{symbol}` — no `mxv:*` collision.
- The deriv limit clamp: `bars_query::new` now applies the 1,000 cap to every
  source (was binance/bybit only) — limit=10000 never reaches Deriv again.

## Acceptance table

| AC | Verdict | Evidence |
|----|---------|----------|
| AC-1 accumulate + dedupe | PASS | `record_accumulates_dedupes_and_cap_evicts_oldest` (overlap-by-one → 3; full overlap → no-op) |
| AC-2 caps hold, oldest evicted | PASS | same test with cap 3 (with_cap constructor); LINDEX 0 = ts 2 after recording 4 |
| AC-3 freshness decides | PASS | `read_distinguishes_fresh_stale_miss` (Miss empty; Fresh now-stamped D1; Stale a 60s-old M1 stamp) |
| AC-4 stale fallback | PASS (design) | read() returns Stale(bars) — the caller (12-02) falls back to it on upstream Err; the route-level proof is 12-02's AC-2 |
| AC-5 deriv clamp | PASS | `deriv_limit_clamps_at_1000` + the normalization test updated (5000→1000) |
| AC-6 gates | PASS | workspace 260 passed; clippy -D warnings exit 0; fmt clean |

## Must-not-break

Planted: `bars.reverse()` in read() → RED through the ssh tunnel
(REDIS_TEST_URL=redis://127.0.0.1:16379, the host's loopback Redis):
both the dedupe test and the freshness test failed. Restored → 4/4 green.
Recorded red→green beside this plan.

## Deviations (2)

1. **The stale test's original design was wrong** (caught at the mnb run): it
   read a now-stamped D1 ring against M1's 10s window and asserted Stale —
   but freshness is absolute (age vs wall clock), not per-tf relative, so a
   fresh stamp is Fresh on every tf. Redesigned: the stale half records a
   genuinely old ts (now-60s) under M1.
2. **`conn` and `key` are `pub`** — the integration tests live in an external
   crate (the RedisSink precedent from 11-03).

## Gotchas worth keeping

- The mounted halves need a reachable Redis: the dev box has none — an ssh
  tunnel (`ssh -f -N -L 16379:127.0.0.1:6379 14.225.216.12`) +
  `REDIS_TEST_URL=redis://127.0.0.1:16379` runs them.
- A reversal mutation is order-blind to set-equality assertions unless the
  assertion checks the exact sequence — ours did (ts vector), but only
  through the mounted half.
- The freshness model is absolute-age vs the newest stored bar; a "stale on
  another tf" reading of the same ring is NOT how it works.

## Debt

- No new rows; no rows discharged (12-02 carries the checkpoint).

## Output

- crates/hub-core/src/market/redis_bars.rs (new)
- crates/hub-core/src/market/mod.rs (+redis_bars)
- crates/hub-core/src/market/bars_query.rs (the every-source clamp + tests)
- crates/hub-core/tests/redis_bars.rs (new, 4 tests)

## UNIFY (2026-12-01)

The layer is proven in production: the shared ring (12-03's evolution of
this plan's per-source design) serves real BTC history (366 D1 candles)
to live ws subscribes; the derive clamp killed the "Input validation
failed: start" half of the cryETHUSD 502s. Gates re-run at the final
apply: workspace 269 tests, clippy -D warnings, fmt — all green.
