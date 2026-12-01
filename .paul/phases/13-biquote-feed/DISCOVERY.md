# Phase 13 discovery: biquote.io rate limits and retention

*Measured 2026-12-01T19:36-19:45Z from the dev box (live probes; CI never
touches this host — the phase-01 live-upstream rule). Task 1's numbers.*

## Rate limits

- Burst: 15 sequential `ohlc` calls, all 200, 11.86 s total (~0.79 s/call).
- Sustained max speed: 11 calls in 10 s (~1.1 req/s), all 200.
- Latency: 0.67-0.79 s per call (5 samples).
- No 429 or throttle observed at any point.

**Pinned cadence:** `POLL_EVERY = 5 s` per active (symbol, tf) subscription.
One open chart is ~0.2 req/s — 5x under the observed sustained floor. A
concurrent-poll cap (32 tasks) guards the aggregate; poll tasks exist only
for open charts.

## Retention by interval (plain `limit=1000`)

| Interval | Bars returned | Span |
|----------|--------------|------|
| 1d | 500 (cap) | 2025-04-23 .. now |
| 4h | 181 | ~6 weeks |
| 1h | 169 | ~11 days |
| 15m | 193 | ~4 days |
| 5m | 289 | ~3 days |
| 1m | ~301 | ~5 hours of the current session |

The 1m feed is shallow: only the recent session. The hub's ring accumulates
across restarts, so the M1 cache fills over days of running — but an initial
M1 backfill gets ~5 h, and history beyond that is unobtainable from biquote.

## from/to semantics

`from`/`to` are FILTERS on the stored ring, not deeper history:

- A known-bars window (15m, Nov 26 12:00-13:00Z, which the plain feed
  returns) → 2 bars via `from`+`to` and via `to`-only.
- Windows older than the ring (1m from 3/4/7 days ago; NVDA 1m 7 days ago)
  → 0 bars.

The hub's reader path does NOT use them: backfill is a plain
newest-first `limit` fetch; the 12-cache's ts-dedupe handles overlap.

## Other shapes

- Weekend: a gold Saturday window → 0 bars (market closed). Gaps are market
  gaps, not errors.
- Volume: always 0; `tickVolume` carries data (NVDA daily: 27,722...).
- `/api/symbols`: 450,801 bytes, ~1.7 s (one boot-time fetch or a pinned
  snapshot; the plan pins the snapshot).
