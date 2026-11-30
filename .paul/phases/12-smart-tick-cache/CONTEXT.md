# Phase 12: Smart tick cache — CONTEXT

*Created 2026-11-30 via /paul:discuss. Handoff to /paul:plan.*

## Vision

Every bar the hub touches — live ticks, REST history, every source (deriv,
bybit, binance, mt5-bridge) — lands in Redis and stays there. Charts read
Redis first; upstreams are called only for genuine misses. An upstream rate
limit or outage degrades to slightly-old candles, never a 502. Hub restarts
are invisible: the cache persists.

Trigger: cryETHUSD 502s on 2026-11-30 — Deriv's `ticks_history_expensive`
rate limit relayed verbatim to the user; the in-memory BarsCache (TTL 5s/10min,
LRU 512) is lost on restart and blind to rate-limit windows.

## Goals (owner-confirmed, 2026-11-30)

1. **All sources cached**: deriv, bybit, binance, mt5-bridge. One key space,
   one reader path.
2. **Serve Redis when fresh enough**: freshness is per-tf adaptive (M1 seconds,
   D1 minutes) — the cache is the primary read path, not just a fallback.
   Upstream is hit only on cache miss or hard expiry.
3. **Cap per key**: retention sized by tf (M1 ~5,000 candles, D1 ~500;
   plan pins exact numbers) with the v0.1.2 accumulate semantics —
   last-ts dedupe, append-only, LTRIM cap. No unbounded keys.

Standing goals carried from the 11-03 discussion:
- **Stale-on-error**: upstream failure (rate limit, timeout, 5xx) serves the
  Redis ring with its age instead of an error.
- **Restart-proof**: the cache is the restart story (no upstream storms).
- **Clamp client limit** to the hub's real max (1,000) before relaying to
  Deriv (the "Input validation failed: start" half of the 502).

## Approach direction (from the 11-03 experience)

- Tap point: the hub's ingest path (feeds/state.rs) — a write-behind hook per
  (source, symbol, tf). No new service; the hub already owns the live flow.
- Reader: /api/bars and ws history read Redis first (the mxv chain's shape:
  `sync → Redis → hub`, generalized to every source).
- Redis is already on the host (loopback-only unit from 11-03); the key space
  must not collide with `mxv:*`.
- The v0.1.2 lessons apply: last-ts dedupe, LTRIM, no DEL.

## Constraints / boundaries (for /paul:plan)

- D-009 parity: unknown feeds stay Off; the ws protocol shape does not change.
- D-007 per-IP bucket untouched; the cached read path must not bypass it.
- The Deriv/Bybit/Binance upstream request shapes are frozen (D-032's
  verbatim-error rule stays for genuine misses).
- Freshness thresholds are the plan's to pin (measured, not guessed).

## Carried debt

None names this phase (debt check 2026-11-30: overdue=0, scheduled=2 —
DEBT-057/058; waiting=14). DEBT-047 (phase-09 owner gate) and the FireAnt
password rotation proceed in parallel.

## Open questions for /paul:plan

1. Exact freshness thresholds per tf (owner said "fresh enough" — plan pins
   the numbers, e.g. M1 10s, M5 30s, D1 60s) and the per-tf caps.
2. Where the reader hook lives (BarsCache vs a new RedisBars layer) and how
   the ws history frame picks its source.
3. Key naming + TTL/EXPIRE policy (persist forever with caps, or expire cold
   symbols after N days idle).
4. Does the mt5-bridge leg write through the same tap (its poller runs inside
   the hub) or keep its own bridge-side path?
5. Metrics: cache hit/miss + stale-served counters on /api/status (the
   operator needs to see the cache working).
