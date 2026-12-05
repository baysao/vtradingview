# Phase 16: hub-owned symbol catalog - CONTEXT

*Created 2026-12-04 via /paul:discuss. Handoff to /paul:plan. Milestone v0.4. Phase number
16 assumed (15 is still open); confirm at plan time.*

## Vision

Every source's symbol list is collected by the hub-server itself and written to Redis.
The bash collectors (mise-tasks/symbols-refresh, symbols-seed, symbols-loop) retire.
One collector, one cadence, one owner process; the hub already serves /api/symbols and
/api/instruments from the `symbols:*` sets, so it should also be the thing that fills them.

Scope line (owner, 2026-12-04): **all sources get their symbols from the hub**. Symbol
catalogs only; the bars path (sync-* services, demand:shared, bars:v2 rings) is unchanged.
**MXV is out of scope** (owner, 2026-12-04: "we don't have MXV"): this phase collects for
dnse, fireant, bybit, deriv plus the two bundled statics (biquote, binance). No MXV work
touches this phase; if the owner also wants the MXV source removed from the product, that
is a separate decision to file after this phase.

## Scope extension (owner, 2026-12-04T08:21+07:00): catalog-gated requests

Owner: "all source need catalog list, based on it built search bar with group. client
request only symbol listed in search bar". Reading: the catalog is not just a seed for
the search bar, it is the gate for every bars/live request. Server-side (the client can
only pick from the search bar anyway; the gate exists for typed or crafted requests):

- Every `/api/bars` request and every `/ws` subscribe validates the (source, symbol)
  against `symbols:{src}` (or the bundled catalog for the static sources) BEFORE any
  cache read or upstream call. Not listed = refused with the exact cause (404-style,
  D-032e's verbatim philosophy).
- Today only dnse is gated (`SISMEMBER symbols:dnse`, market.rs 616); mxv and biquote
  gate against their own tables; fireant checks only the ticker shape; bybit, deriv
  and binance (the D-009 fallback path) accept anything.
- Consequences: `touch_demand`'s dnse auto-add (redis_bars.rs 189-199) becomes dead
  code once dnse requests are catalog-gated (a listed symbol is already in the set);
  saved layouts holding a since-delisted symbol degrade to the refusal text instead
  of a junk upstream call.
- The search bar itself needs no change: it already builds from these sets
  (`build_relation`, 15-17) grouped via meta hashes (15-10).
- Planned as **16-02** (wave 2, depends on 16-01: the gate needs filled catalogs).

## What the code does today (verified 2026-12-04)

Current collectors, per source:

| Source | Collector today | Writes | State on prod |
|---|---|---|---|
| biquote | bundled catalog `crates/hub-core/src/feeds/biquote_catalog.json` (2,093 rows), read by symbols-seed | `symbols:biquote` | seeded, static |
| binance | `BINANCE_CRYPTO` const in `crates/hub-types/src/market.rs`, read by symbols-seed | `symbols:binance` | seeded, static |
| bybit | REST `instruments-info` (linear/spot/inverse, paginated, status=Trading) in symbols-refresh's inline Python | `symbols:bybit` | working |
| deriv | raw WS `active_symbols brief` (4 markets) in symbols-refresh's inline Python | `symbols:deriv` | working |
| fireant | REST login + `/instruments`, needs SYNC_FIREANT_ACCOUNTS, in symbols-refresh | `symbols:fireant` | EMPTY since the 2026-12-03 flush; loop does not write it |
| dnse | only sync-dnse ever wrote it; that sync is stopped | `symbols:dnse` | EMPTY (DEBT-099); every dnse bars request 404s, search bar has no DNSE broker |
| mt5-bridge | hub caches bridge /symbols at each Test, merged per session owner | memory | works |

- Cadence: `symbols-loop` every 3600 s; staging set + RENAME; refuses empty input (a
  failed refresh never clears a set).
- The hub reads these sets in `routes/market.rs` (`SYNCED_FEEDS`, `synced_items`) and
  `/api/instruments` serves the stored `symbols:relation` (15-17).
- The hub already has a background-refresh pattern: `spawn_background` in `lib.rs`
  refreshes `mt_symbols` from bridges; `Sources::http_client` exists.
- Hub-side fetch capability already in-tree: `crates/hub-core/src/sources/` speaks
  Bybit REST and Deriv WS; sync-fireant and sync-dnse crates hold the FireAnt/DNSE
  client code.

## Goals

1. **One collector in the hub**: a hub-server background task fetches each source's
   symbol list (bybit, deriv, fireant, dnse) and writes `symbols:{src}` on boot and on
   an interval (default 3600 s, as today).
2. **Static catalogs stay bundled**: biquote (JSON) and binance (const) are written by
   the same hub task, from the same bundled sources (no behavior change, one writer).
3. **Safe-write semantics preserved**: staging + RENAME, refuses empty fetch, per-source
   independence (one failed source keeps the previous set, the others still refresh).
4. **Meta and relation unchanged**: `symbols:meta:{src}:{SYM}`, `symbols:limit:{src}`
   (SETNX), `symbols:access:{src}`, `symbols:relation` all keep their current writers
   and shapes (only the writer moves from bash to hub).
5. **DNSE and FireAnt fill** (closes DEBT-099): the hub fetches both lists; dnse bars
   404s and the missing DNSE/FireAnt search brokers end.
6. **Bash collectors retire** after parity: symbols-seed, symbols-refresh, symbols-loop
   deleted in this phase, not before the hub's writer is proven on the host.

## Approach direction

- Reuse what is in-tree: `sources/bybit.rs` + `sources/deriv.rs` for those two; port
  the minimal FireAnt login + `/instruments` and the DNSE instrument-list call into a
  hub-core module (or reuse the sync crates' clients if the dependency direction is
  clean).
- One `SymbolCollector` background task in `spawn_background`, per-source result
  handling, staging+RENAME through the existing Redis connection manager.
- Keep `SYMBOLS_INTERVAL` as the env knob (same name as today).

## Constraints

- D-007 per-IP rate bucket: the hub's upstream calls are outbound, no user-facing
  surface changes.
- The safe-write rule is non-negotiable: an empty upstream answer never clears a set.
- The hub must not block boot on a slow upstream: fetches run in the background task,
  sets serve whatever is in Redis meanwhile (today's behavior).
- No new Redis key shapes; readers (market.rs, relation.rs) change nothing.

## Carried debt

- DEBT-099 (owner decision, open): this phase IS the answer - the hub loads the DNSE
  list. Discharge when the hub's writer lands on the host and `symbols:dnse` refills.
- DEBT-063 (owner, open): SYNC_FIREANT_ACCOUNTS for sync-commodity. The hub-side
  credentials already landed (DEBT-096 done), so the hub's fireant symbol fetch can
  run; note the two env vars must not drift.
- DEBT-104 (agent, docs): ops/README.md gains the new collector description when the
  bash tasks retire.
- MXV removal (new row to file): owner statement 2026-12-04 "we don't have MXV". The
  MXV source (11-02, 15: `source=mxv`, `bars_mxv`, `MxvSource`, sync-fireant's CHAIN_TABLE
  surface) may need retiring from the hub and UI. NOT this phase; owner confirms
  removal scope (source off, code deleted, or just unmounted) in a later decision.

## Open questions for /paul:plan

1. **Phase number**: 16 assumed (15 still open). Confirm at plan time.
2. **DNSE list source**: which DNSE endpoint gives the instrument list (sync-dnse's
   catalog had 2,133)? Measure the endpoint and its caps before planning.
3. **FireAnt dependency direction**: hub-core reuses sync-fireant's client, or a small
   in-hub-core port? Check crate graph before deciding.
4. **Cadence**: uniform 3600 s (today's SYMBOLS_INTERVAL) or per-source intervals?
   Default: keep uniform, no new env.
5. **Boot behavior**: fetch immediately on boot in background (sets fill within the
   first pass) vs waiting one interval. Default: immediately, still non-blocking.
6. **Retirement order**: bash tasks stop on the host only after the hub's writer is
   verified live (one deploy with both running is fine; sets are idempotent).

## Success criteria

- [ ] CONTEXT.md created in phase directory
- [ ] Goals and approach articulated
- [ ] Debt rows naming this phase listed in CONTEXT.md
- [ ] Ready for plan
