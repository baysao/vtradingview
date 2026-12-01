# Phase 13: Biquote feed — CONTEXT

*Created 2026-12-01 via /paul:discuss. Handoff to /paul:plan.*

## Vision

vtradingview gains a fourth free feed: `biquote` (https://biquote.io), a
REST-only OHLC aggregator with 2,093 symbols (forex 250, crypto 126,
commodities 75, indices 29, futures 8, stocks 1,605). The use case the
free feeds miss today: XAUUSD spot gold and forex majors with per-minute
OHLC through the European/US session, no API key. Every bar the hub
fetches lands in the phase-12 Redis cache (`bars:{source}:{tf}:{symbol}`),
so the new source inherits stale-on-error, restart-proofing and the
shared-ring read path from day one.

The upstream has NO websocket, NO quote/tick endpoint (verified 404) and
NO published swagger (the page is an empty shell; every spec URL 404s).
Bars only, volume always 0, `tickVolume` carries the data. The reference
implementation is `~/project/nodeatom-terminal/crates/nodeatom-api/src/
biquote.rs` — its upstream request shape and bar normalization are the
oracle; its Twelve Data/Exness backup chain and gold-session (Comex
recess) logic are nodeatom-only and stay out of vtv.

## Owner decisions (confirmed 2026-12-01)

1. **Full catalog**: expose all 2,093 symbols in the picker (like the mt5
   merge, not the pinned 57-code mxv mapping).
2. **Hub polls; the 12 cache writes**: hub-server REST-polls biquote.io
   per active (symbol, tf) subscription and writes the shared
   `bars:biquote:{tf}:{symbol}` ring. No new sync service, no new mise
   unit — the source is hub-internal, same as deriv/bybit/binance.
3. **Freshness matches the free feeds**: poll each active subscription
   about every 5 s while a chart is open. The plan must MEASURE the real
   rate limits first (nothing published) — a discovery task before the
   cadence is pinned. Stale-on-error (12-01) covers outages.

## Measured upstream facts (2026-12-01, live probes)

- `GET https://biquote.io/api/{SYMBOL}/ohlc?interval={iv}&limit={n}`
  → `{"symbol","interval","bars":[{openTime RFC3339 Z, open, high, low,
  close, volume:0, tickVolume, isOpen},...]}`, NEWEST first.
- Intervals: `1m, 5m, 15m, 30m, 1h, 4h, 1d` — exactly the hub's
  M1..D1 set (the plan maps Tf::M1→"1m" ... Tf::D1→"1d").
- Symbols probed live: XAUUSD, EURUSD, GBPUSD, BTCUSD, NVDA, AAPL —
  all 200. Catalog: `GET /api/symbols` → 2,093 entries with
  `{name, description, exchange, type, digits, tickSize, tickValue,
  contractSize, currency, source, isActive, hasData}`.
- Bar normalization (from the ref impl): `complete = isOpen != true`,
  `time = openTime parsed to ms`, volume carries `tickVolume` (or 0 —
  the plan decides once, explicitly, since every other hub feed has
  real or zero volume and order-flow tools read it).
- `from`/`to` params exist (RFC3339 millis) per the ref impl — history
  backfill does not need to page by limit alone. MEASURE whether they
  behave on the live host before pinning (the plan's discovery task).

## Approach direction (for /paul:plan)

- Follow the mxv precedent for the wire: a string source `"biquote"`
  detected in `parse_subscribe` (crates/hub-core/src/routes/ws.rs:51)
  before the `from_wire` fallback (D-009 unknown→Binance parity stays).
  The mxv shape lives in crates/hub-core/src/feeds/mxv.rs (MXV_WIRE,
  ws.rs:288 gate, routes/market.rs:53 symbol merge, lib.rs:159
  Option field) — the biquote twin generalizes it to REST polling.
- Unlike mxv (hub reads Redis written by sync-commodity), the hub itself
  is the poller: a per-(symbol, tf) poll task joining the existing
  per-bridge poller pattern (D-032), writing through the 12-01
  redis_bars layer so /api/bars + ws history + the shared ring all work.
- Symbol entries: raw JSON from a pinned catalog snapshot (2,093 rows)
  merged into /api/symbols the way the mt5/mxv merges do; digits from
  the catalog; exchange/type for grouping. Decide at plan time: embed
  the snapshot vs fetch-on-boot (embed is the repo's style — the pinned
  table beat the dynamic fetch twice).
- The picker already carries 13,742 mt rows; +2,093 is incremental, but
  the plan needs a picker-grouping story (forex/crypto/commodity/index
  chips vs the existing group_rank sort in instruments.rs).

## Constraints / boundaries

- D-009 parity: unknown sources stay Binance; the ws protocol shape does
  not change (the `source:"biquote"` string is a new accepted value).
- The 12 cache layer is the only write path; no second key space (no
  `biquote:*` keys — bars:{biquote}:{tf}:{symbol} only).
- No API key, no auth for biquote.io (public REST). Keep it key-free.
- D-007 per-IP bucket untouched; the served read path stays behind it.
- `cache_instrument` (crates/hub-core/src/lib.rs:324) must pass biquote
  symbols through HUB_SYMBOL_MAP untouched unless the owner maps one.
- Upstream ban risk: CI must not poll biquote.io (the phase-01
  live-upstream rule) — fixtures only in tests.
- One port, one router; nothing new on the host (no new unit, no new
  Rustrak project unless the owner wants one — the hub project already
  captures hub-server errors).

## Carried debt

The pile-up (~22 open vs 12 budget) stands: per the UNIFY rule the next
PLAN schedules at least one discharge (DEBT-045/046 remain the named
cheap ones). DEBT-047 (phase-09 owner gate) and the FireAnt rotation
proceed in parallel.

## Open questions for /paul:plan

1. Rate limits: discovery task measures the sustained 5 s cadence per
   symbol and the burst ceiling (2,093 symbols cannot ALL poll — only
   active subscriptions poll; pin the per-instance poll-task cap).
2. `volume` semantics: store tickVolume as volume (order-flow tools read
   volume) or keep 0 to be honest about ticks-vs-contracts? The plan pins
   one; tickVolume is a tick count, not contracts.
3. History depth: how far back `from`/`to` actually serve on the live
   host (1m depth especially) and whether backfill pages through the
   12-cache cap (M1 ~5,000 candles).
4. Catalog snapshot mechanics: pinned table in a crate (repo style) vs
   a boot-time fetch; the 2,093 rows' size at compile/runtime.
5. /api/status metrics: a biquote poller counter (active subs, poll 200s,
   errors) beside the cache hit/miss block.
6. Stale-on-error already covers outages; confirm no new 502 path may
   surface biquote upstream errors verbatim to charts.
