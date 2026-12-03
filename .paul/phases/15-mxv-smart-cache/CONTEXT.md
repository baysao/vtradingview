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

## On-demand, lazy, smart cache: how it works and whether it still holds (2026-12-03)

Source: code and debt store as of this date (debt.py --run-checks, phase 15 rows).

**How it is designed**
- **Lazy by symbol:** a symbol's bars are fetched only while someone is viewing it. A hub view writes `ZADD demand:shared "{tf}:{symbol}" <epoch>` (redis_bars.rs, `touch_demand`). Each sync reconciles that set and fetches only members whose score is inside the 60 s lease, then stops when the lease expires (sync-binance/src/demand.rs).
- **Smart cache per source and timeframe:** `bars:{source}:{tf}:{symbol}` lists with `fresh_ttl(tf)`, `cap(tf)`, last-timestamp dedupe, append, LTRIM. Reads return Fresh, Stale or Miss, and a stale ring is served when the upstream fails (redis_bars.rs).
- **Symbol lists from Redis only:** `symbols:{src}` sets, per-source caps in `symbols:limit:{src}`, access ranking in `symbols:access:{src}` (earlier phases; no env fallback).

**Status against the phase goals**
- Demand fetching is built (D-041). Unit tests cover the lease filter and the member format.
- The shared-key contract is proven on live Redis (15-demand-live.md, DEBT-078): the hub writes the member, the sync reads it and drops it after 61 s. The full HTTP path from a running hub to a running sync is still not run.
- DEBT-076 (owner decision: build or drop demand fetching for biquote, binance, bybit, deriv) and DEBT-077 to 080 (missing AC evidence, the x-bars-age-s header on non-MXV stale responses, the deriv empty-window stop) show as done in the debt run. The 15-05..08 summaries and DEBT-076's origin disagree: the origin says "AC-3 FAIL on all four"; the summaries say "Pass (unit)". Reconcile this before closing the phase.
- MXV: 15-01..09 are applied in code. The staging checkpoints (DEBT-070 to 075) are not run, and the phase is not closed.

**Carried debt (replaces "No DEBT row names phase 15 yet")**
- DEBT-076 to 080: demand decision and AC evidence, all recorded done by the debt run; reconcile the AC-3 record as above.
- DEBT-070 to 075: staging checkpoints, owner-gated.
- DEBT-063 (owner): FireAnt credentials before any live MXV verification.

## Flow gaps: why the user sees "no data" (2026-12-03)

Source: DNSE investigation on prod (FPT, PNJ), sync-dnse 0.2.1 to 0.2.6, hub 0.3.31.

**What the flow does today**
- A view on a missing ring returns 404 "no <source> bars recorded yet". The chart shows it as an error, then retries by itself.
- The hub records each view in `demand:shared`, but the DNSE sync does not read it (D-041 drops DNSE from the demand reconciler). A viewed symbol outside the 100-symbol catalog never gets filled.
- The catalog is the top 100 of 2133 DNSE set members by access score. About 21 of those return zero bars (covered warrants, bonds such as `ASSC12601`, `BAB124016`).
- Fetch cadence is fixed: M5, M15, M30, H1 every 5 minutes; D1 every 6 hours; M1 only on the stream (DNSE caps a normal user at 200 channels). A new symbol waits for the next pass for every timeframe.
- H4 is built from H1, so it is empty until the H1 pass has run.
- An empty fetch was silent until 0.2.6 logged each symbol's count. PNJ was missing on 0.2.5 for reasons not yet found.
- The market break (about 11:30 to 13:00 in Vietnam) gives zero new M1 bars, and nothing in the UI says so.

**Why it feels bad**
- The user sees one state, "no data", for four different causes: not fetched yet, not supported for this source, market closed, or provider has no data.
- Nothing is shown while a fetch is pending.
- A timeframe the source lacks stays on screen, and it could have been derived.

**Proposed design (for discussion, not built)**
1. **Miss means fetch, not error.** A view on a missing ring queues a fetch and returns "fetching" with an ETA. The chart shows progress, and it retries on its own.
2. **Read-time derivation.** If H1 is missing but M5 or M15 is stored, aggregate on read and label it "derived".
3. **Stale while revalidating.** Show the last stored bars with their age, and refresh in the background. Never blank a chart that has any data.
4. **Prefill on demand.** The DNSE sync reads `demand:shared` each cycle and fetches viewed symbols for every timeframe first. The catalog stays as the background set.
5. **Stock-only catalog.** Exclude warrants, bonds and other non-stock codes, and drop a symbol after N empty fetches.
6. **Say why.** Each empty state names its cause: "fetching", "not offered for DNSE", "market closed until 13:00", or "DNSE has no data for this symbol".

**Open questions for the owner**
- Q1: Stock-only catalog for DNSE? (Assume yes.)
- Q2: REST budget: how many symbol-timeframe fetches per cycle are acceptable? (Assume the current 2 requests per second.)
- Q3: Show stale data with its age, or wait for fresh data? (Assume stale with age.)
- Q4: Extend the demand queue to binance, bybit, deriv and biquote once DNSE works? (Assume yes, after DNSE is verified.)

## Source switch keeps the last good bars (2026-12-03)

**Symptom (reported by owner):** open FPT on DNSE in every timeframe, keep FPT, switch the source to FireAnt. The chart does not reuse the DNSE bars and stays on "Loading...".

**Measured (live API, 2026-12-03):**
- `/api/bars?symbol=FPT&source=dnse` returns recent bars (around 45.25).
- `/api/bars?symbol=FPT&source=fireant` returns 200 but with older bars (around 47.05).
- `/api/symbols` lists FPT under DNSE only. FireAnt does not list FPT.
- Each source keeps its own data, so DNSE bars are not carried into a FireAnt view.

**Decision (owner, 2026-12-03):** keep the last good bars. When the chosen source has no fresh data for the symbol, the chart keeps showing the bars it already has, with a short note such as "FireAnt has no fresh data for FPT; showing DNSE". It does not sit on "Loading...".

**Goals:**
- A source switch never leaves the chart blank or stuck on Loading when the previous bars are still valid.
- The user can tell which source the bars came from.
- Stale or missing data from the new source is reported, not hidden.

**Approach direction:**
- On a source switch, keep the current series until the new source answers with fresh bars for the same symbol and timeframe.
- If the new source answers with nothing or stale data, keep the last good series and show the note.
- Do not merge bars from two sources into one series.

**Carried debt:** DEBT-079 (done) requires a stale non-MXV bars response to carry `x-bars-age-s`. The note above can use that header.

**Open questions for /paul:plan:**
- Which phase owns this? Assumed phase 15 (MXV source handling). Confirm before planning.
- Should the "Loading..." state be bounded by a timeout, after which the note replaces it?
