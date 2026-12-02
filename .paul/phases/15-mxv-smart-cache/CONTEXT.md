# Phase 15: MXV on the smart cache - CONTEXT

*Created 2026-12-02 via /paul:discuss. Handoff to /paul:plan. Milestone v0.4 (new phase after 14).*

## Vision

MXV commodity bars go through the same Redis smart cache as deriv, bybit, binance,
mt5-bridge and biquote: one key space, one reader path, freshness per timeframe,
stale-on-error, and visible cache metrics. Phase 12 built that layer but its scope
(deriv, bybit, binance, mt5-bridge) predates MXV, so MXV still reads its own
`mxv:bars:{code}` list directly and bypasses it.

## What the code does today (verified 2026-12-02)

- `crates/hub-core/src/routes/market.rs` `bars_mxv`: parses `tf` and then discards it
  (`let Some(_tf)`). Every timeframe returns the same single 500-candle ring. Charts on
  M5, H1 or D1 show the same bars as M1. This is a live defect to fix in this phase.
- `crates/hub-core/src/feeds/mxv.rs` `MxvSource::bars`: LLEN/LRANGE on `mxv:bars:{base}`,
  no freshness check, no stale-age signal, no cap by timeframe.
- `crates/hub-core/src/market/redis_bars.rs` (phase 12): `bars:{source}:{tf}:{symbol}`,
  `fresh_ttl(tf)` (M1 90s ... D1 30h), `cap(tf)` (M1/M5 5000, M15-H1 2000, H4/D1 500),
  record = last-ts dedupe + append + LTRIM, read = Fresh/Stale/Miss.
- The writer is `crates/sync-commodity` (phase 11): writes `mxv:bars`, `mxv:quote`,
  `mxv:meta` on the host's loopback Redis. It stays the upstream of record for MXV.

## Goals

1. **Fix the timeframe defect**: `bars_mxv` honours `tf`. Either the sync writes each
   timeframe the owner needs, or the hub derives higher timeframes from the base series.
   Plan pins which (see open question 1).
2. **MXV rides the Phase 12 layer**: reads go through `redis_bars` (`bars:mxv:{tf}:{code}`),
   with the same Fresh/Stale/Miss semantics and `cap(tf)` sizing.
3. **Stale-on-error for MXV**: a FireAnt outage or a sync gap serves the stored ring with
   its age, never a 502 while a ring exists (same rule as biquote in 13-01).
4. **Metrics on /api/status**: the mxv hit, miss and stale-served counters appear next to
   the other sources, so the operator sees the cache working.
5. **Migration without a gap**: the hub reads the new keys and falls back to `mxv:bars:*`
   until the writer populates the new keys. No data loss, no 502 during cutover.

## Approach direction

- Keep sync-commodity as the single writer to Redis for MXV. The hub never calls FireAnt.
- Reuse `redis_bars` rather than a new module. Add a `mxv` source to its key space; do not
  collide with `mxv:*` (the legacy keys stay until cutover completes).
- Follow the 13-01 biquote wiring as the template for the reader and the stale path.

## Constraints

- D-007 per-IP bucket untouched; the cached path must not bypass it.
- D-009 parity: the ws protocol shape does not change; MXV stays `source=mxv`.
- D-032e: a genuine miss with no ring carries the cause verbatim.
- The 57-code to 29-chain mapping (phase 11) is frozen; aliases read their base chain.
- Hosted deploy: the host's Redis unit (loopback, phase 11-03) is the only store.

## Carried debt

No DEBT row names phase 15 yet. Standing items that touch MXV:
- DEBT-063 (owner): FireAnt credentials in SYNC_FIREANT_ACCOUNTS. The live sync cannot
  refresh without it; the cache can still serve stale rings meanwhile.
- DEBT-060 (phase 11 security): ws Origin guard; check whether it already landed in 11-02.

## Open questions for /paul:plan

1. **Timeframes**: which tfs does MXV need? Options: (a) sync writes M1 and the hub
   aggregates up; (b) sync writes each tf from FireAnt's historical-quotes if it serves
   them. Measure what FireAnt returns before choosing.
2. **Freshness thresholds per tf**: pin from the measured sync cadence (FireAnt refresh
   1 to 10 s), not guessed.
3. **Cutover**: dual-read window length, and when `mxv:bars:*` is retired.
4. **Metrics names**: match the phase 12 counter names on /api/status.
5. **Owner input needed**: DEBT-063 credentials before a live verification run.
