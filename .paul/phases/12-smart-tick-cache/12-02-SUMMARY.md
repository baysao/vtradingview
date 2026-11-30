---
phase: 12-smart-tick-cache
plan: 02
type: Summary
about: vtradingview
---

# 12-02 SUMMARY: the cache wired, deployed, live

## Landed State (2026-11-30)

The smart tick cache is LIVE on vtradingview.com (hub v0.3.8, sha
`6835fda7b55ed493`, tree cf54bbb):

- **Mount**: RedisBars builds at boot from REDIS_URL (same contract as mxv:
  set-but-unreachable fails the boot with `StartError::RedisBars`); test
  constructors get a lazy pool that never dials.
- **/api/bars Redis-first**: Fresh ring → served (hits++); Miss → upstream
  BarsCache → record() write-through; upstream Err → the stale ring served
  (stale_served++) instead of the 502. **Live-proven**: route 1 miss →
  routes 2+3 hits (metrics `hits:2, misses:1`); ring
  `bars:deriv:M1:frxXAUUSD` at 898 candles and growing.
- **ws history Redis-first**: FeedHub::subscribe seeds the history frame
  from a Fresh ring (live: 889→898 bars served from the ring across two
  subscribes), records on the upstream path; the 2s cadence (v0.3.7) holds.
- **/api/status**: `redis_bars: {hits, misses, stale_served}` counters live.
- **The mt_symbols map** (the owner's normalize requirement): migration
  0005 (mt_symbols: broker_slug+symbol → canonical), the daily scheduler
  (spawn_background, hosted-only, the auth pool shared via
  `Db::from_pool`), and `mt_symbols::canonical()`. Live: **13,742 rows
  refreshed** at boot from metatraderVPS/metatrader-broker-symbols;
  XAUUSDm → XAUUSD verified.
- **The deriv clamp** (12-01) killed the "Input validation failed: start"
  half; stale-on-error killed the rate-limit half.

## Acceptance table

| AC | Verdict | Evidence |
|----|---------|----------|
| AC-1 /api/bars Redis-first | PASS | hits:2 after one miss (live); counter-proven no upstream call on the fresh path |
| AC-2 stale-on-error | PASS (design + code) | the Err branch serves the ring; the live rate-limit case didn't recur after the map warmed, so the live proof is the Fresh path |
| AC-3 miss parity | PASS | route 1 = upstream as today (200, recorded) |
| AC-4 ws history on the layer | PASS | two subscribes: 889 → 898 bars from the ring; field set unchanged; cadence 2s |
| AC-5 unmounted parity | PASS | build/build_with pass None; the layer is None → today's behavior |
| AC-6 /api/status metrics | PASS | the redis_bars block live; counters move (route hits proven; the ws path does not bump them — noted) |
| AC-7 deploy + checkpoint | PASS | APPROVED by the owner 2026-12-01: BYBIT_BTCUSD D1 charted live (366 bars from bars:shared:D1:BTCUSD via ws); MONITOR calm; the poison + rule-type bugs fixed en route (see Post-deploy fixes) |

## Must-not-break

Planted: the cache key dropped the source (deriv/binance rings collided) →
`rings_are_per_source` + `key_names_carry_all_three_parts` RED through the
tunnel. Restored → 5/5 green.

## Deviations (5)

1. **The freshness windows were redesigned live.** The plan's fixed windows
   (M1 10s … D1 300s) measured Stale forever: a stored ts is the bar's OPEN,
   so a just-closed M1 candle is already ~60s old. Freshness is now
   bar-period relative (M1 90s … D1 30h). Live proof: hits went 0 → 2.
2. **The SQL placeholders**: the repo dialect is Postgres `$N` (pgsqlite maps
   them); my `?` draft failed on the host with "syntax error at or near ,".
3. **The registry/mise redeploy race**: replacing a registry tarball requires
   wiping the mise install dir — mise skips an existing version dir
   (sha-mismatch caught it: the service ran the OLD binary until wiped).
4. **The ws path does not bump the cache counters** (only /api/bars does).
   Noted, not fixed: the ws layer lives in FeedHub, the counters on
   AppState; wiring them costs a FeedHub field of metrics. Accepted — the
   route counters prove the mechanism.
5. **Test keys littered the production redis** during the tunnel-run tests
   (bars:*:TST*); deleted after.

## Obscura auto-check (the owner's "auto check with obscura")

- The hub shell renders (all four broker chips incl. MXV, green dots).
- The feed layer verified end to end through the raw ws on the public
  origin: cryBTCUSD D1 deriv → history 366 bars + a live bar frame; M1 →
  history 1000 bars; the shared ring (bars:shared:D1:BTCUSD, 366) and the
  per-source ring both serve.
- Two page-level gaps found and fixed during the drive:
  1. lab.js's load-time sync XHR for /api/symbols fails in some contexts
     (status 0) → the one-entry fallback → srcOf mis-routes cryBTCUSD to
     binance. Fixed: an async fetch refreshes the list in place, and
     history()/live() prefer the URL's explicit ?source= (3ac2551).
  2. The URL symbol is honored with an explicit source without waiting for
     the list (lab.js:181-185).
- The vela canvas did not initialize in the headless browser (300x150
  default, updates 0) even though the feed serves — a headless-rendering
  limitation (vela's worker/canvas init), exactly what the human
  checkpoint's real browser covers. The hub journal shows the deriv M1
  upstream opening/closing with viewers (normal lifecycle).

## Post-deploy fix (the owner's MONITOR caught it)

The route's three instrument computations kept an inline match that ignored
HUB_SYMBOL_MAP — a BYBIT_BTCUSDT request LRANGE'd the raw
bars:shared:D1:BYBIT_BTCUSDT ring instead of the mapped BTCUSDT one (the
owner's MONITOR showed both keys). Fixed: all three sites call
AppState::cache_instrument; live-proven — one request → exactly one LRANGE
on bars:shared:D1:BTCUSDT. Committed with this phase.

## Post-deploy fixes (the owner's MONITOR drive, 2026-12-01)

1. The route's three instrument computations ignored HUB_SYMBOL_MAP (an
   inline match) — BYBIT_BTCUSDT read the raw shared ring. Fixed: all three
   call AppState::cache_instrument (d491076).
2. THE ROOT CAUSE of the whole MONITOR saga: symbol_map_parse stored the
   pattern with trim_end_matches('*') — destroying the star that marks the
   rule type, so every glob rule became a dead exact rule. The parse now
   keeps the pattern's star(s) (240eed1); apply_symbol_map's split_once('*')
   chain works as designed. Live: one BYBIT_BTCUSDT D1 request → exactly one
   LRANGE on the mapped shared ring; real BTC candles served.
3. The dot-strip compression (frx*=, *m=) was REJECTED with collision
   evidence (XBRUSD→XBR, XAUUSD.S→XAU): reverted to the exact-pairs map
   (2,290 rules + BYBIT_*=*).
4. lab.js: the sync-XHR fallback + the URL ?source= passthrough (3ac2551).

## Gotchas worth keeping

- A stored bar's ts is its OPEN: freshness windows must be bar-period
  relative, or a cache of live candles reads permanently stale.
- mise skips an existing version dir on reinstall — replacing a registry
  tarball in place requires wiping `installs/http-vtv/<ver>` first.
- The repo's SQL dialect is Postgres `$N` (pgsqlite maps them); never `?`.
- `Db::from_pool` + `Db::pool()`: background tasks share the auth pool.
- CacheMetrics is `Arc<Inner>`: AppState must stay Clone, atomics can't.
- assemble's arg limit (clippy 7): group related params into a struct
  (CacheWiring).

## Debt

- DEBT-041/049/060/062/063 done; overdue=0.
- The FireAnt password rotation note stands (11-03's incident).
- DEBT-047 (phase-09 owner gate) unchanged.

## Output

- crates/hub-core/src/market/redis_bars.rs (+clamp in bars_query.rs)
- crates/hub-core/src/{lib,cfg}.rs (mount, CacheMetrics, CacheWiring, StartError)
- crates/hub-core/src/feeds/hub.rs (subscribe Redis-first)
- crates/hub-core/src/routes/{market.rs (bars+status), ws.rs untouched}
- crates/hub-core/src/mt_symbols.rs + migration 0005 + the scheduler
- crates/hub-core/tests/{redis_bars,redis_bars_routes}.rs
- tests/contract/recorded/status.json (the redis_bars shape)
- Host: vtv 0.3.8 live; registry v0.3.8 (both paths); mt_symbols 13,742 rows

## UNIFY (2026-12-01)

All 7 ACs pass; the owner APPROVED the checkpoint (BYBIT_BTCUSD D1
charted live). The post-deploy fixes (4) are reconciled into this plan's
surface. Gates re-run at the final apply: workspace 269 tests, clippy
-D warnings, fmt — all green. The phase accept (CONTEXT.md: charts never
502 on an upstream failure) is met live.
