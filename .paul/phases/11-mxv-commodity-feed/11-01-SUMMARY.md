---
phase: 11-mxv-commodity-feed
plan: 01
type: Summary
about: vtradingview
---

# 11-01 SUMMARY: sync-commodity service

## Landed State

`crates/sync-commodity` (the root workspace's 5th member) compiles and tests green:
a FireAnt REST client (`fireant.rs`: login + refresh-once-on-401 against
api.fireant.vn, 30 s timeout, verbatim-snippet parse errors, tolerant RFC 3339 date
deserializer), the pinned mapping (`mapping.rs`: 29 chains, 57 tradable codes),
the Redis sink (`redis_sink.rs`: `mxv:bars:{code}` RPUSH+LTRIM capped 500,
`mxv:quote:{code}`, `mxv:meta:{code}`), the poll loop (`poller.rs`: round-robin
accounts per chain, alias expansion, error-capture + no-overwrite on failure), the
sentry/Rustrak wiring (`sentry.rs`: error-only, before_send scrubber over every
SYNC_FIREANT_ACCOUNTS part), config with the strict multi-account parser, and
`docs/commodity-sync.md` (the key contract 11-02 codes against).

## Acceptance table

| AC | Verdict | Evidence |
|----|---------|----------|
| AC-1 mapping pinned & total | PASS | tests/mapping.rs: 8 tests; 57 codes asserted; unknown → None; base-code uniqueness |
| AC-2 programmatic auth | PASS | tests/client.rs `refresh_once_on_401_then_succeeds` (fake server 401 → refresh → retry 200); login-failure → Auth error |
| AC-3 poll writes contract | PASS | tests/poller.rs `one_cycle_writes_all_57_codes` (bars+quote+meta for every code incl. aliases); alias meta carries base_chain |
| AC-4 honest failure | PASS | `failing_chain_captures_error_and_skips_writes` (1 event, chain named, zero ZL writes); `empty_bars_still_write_meta_only` |
| AC-5 workspace gates | PASS | fmt clean; clippy --workspace --all-targets -D warnings exit 0; justrust test --workspace 249 passed |

## Must-not-break

Planted: MQI moved silver→copper in CHAIN_TABLE → RED (`alias_resolves_to_its_base_chain`
+ the new `every_alias_resolves_to_its_named_chain` failed with the verbatim
`alias MQI must belong to SI, found HG`). Restored → green (8 mapping tests).
The first plant attempt did NOT go red — the original guard only asserted
"resolves somewhere", a vacuous check; the strict per-alias EXPECTED table was added
during this apply precisely to make the mnb bite (recorded as a lesson).

## Deviations (4)

1. **Count correction: 44 → 57.** The owner's table's "44" counts the "Mã MXV gắn vào"
   cells as written; the 16 single-code chains name the base code itself in that cell.
   Distinct aliases = 28, tradable total = 29 + 28 = 57. CHAIN_TABLE,
   TOTAL_CODES/TOTAL_ALIASES and the tests pin 57/28. (Owner-visible: CONTEXT.md's
   "44 codes" phrasing should read 57 tradable / 28 aliases at UNIFY.)
2. **Trait seams are dyn-compatible with boxed futures**, not RPITIT: the poller holds
   `Vec<Arc<dyn FireAnt>>` (one client per account) and `Arc<dyn Sink>` — RPITIT
   (`impl Future`) is not dyn-compatible. Follows mt5-bridge's tunnel.rs boxed-future
   precedent; D-036's seam pattern preserved.
3. **Sentry wiring copied mt5-bridge's proven shape** (error-only, no tracing bridge,
   before_send scrubber, ClientOptions built through methods) rather than the plan's
   tracing-layer sketch — the repo's tested template (09-06), incl. the scrub needles
   fed from the raw SYNC_FIREANT_ACCOUNTS parts.
4. **Extra test-only hooks** on FireAntApi (`set_origins_for_tests`, `login_for_tests`)
   — integration tests need to point the client at the in-process fake; documented as
   test-only in the doc comments.

## Gotchas worth keeping

- redis 0.27: `ConnectionManager::new(url)` does not exist — `redis::Client::open(url)?`
  then `.get_connection_manager().await`.
- axum 0.8 route syntax: `/symbols/{code}`, not `/symbols/:code` (test panic:
  "Path segments must not start with `:`").
- The repo's clippy.toml denies `Iterator::sum` (orderflow float rule) workspace-wide —
  count with a for-loop in non-orderflow crates too.
- chrono `NaiveDate` rejects RFC 3339 with a time suffix; FireAnt's `date` fields carry
  `T00:00:00Z` — the `date_part` deserializer splits on `T`.

## Debt

- DEBT-063 (owner: SYNC_FIREANT_ACCOUNTS credentials) unchanged — 11-03 blocks on it.
- No new rows filed; no rows discharged (11-02 carries DEBT-060, 11-03 carries 041/049).

## Output

- crates/sync-commodity/* (Cargo.toml, src/{lib,main,config,mapping,fireant,redis_sink,poller,sentry}.rs,
  tests/{mapping,client,poller}.rs)
- Cargo.toml (workspace members +1), Cargo.lock (redis 0.27.6 pinned)
- docs/commodity-sync.md

## UNIFY (2026-11-30)

Reconciliation of the four deviations, plus the re-run evidence:

- **Deviation 1 (44→57) ACCEPTED.** The count correction is now propagated to
  CONTEXT.md (Vision + mapping + goals read 57 tradable / 28 aliases, with the
  arithmetic explained); the owner's table itself is untouched (cells as written).
  CHAIN_TABLE pins 57/28 with the strict per-alias EXPECTED table. Nothing left owed.
- **Deviation 2 (dyn-compatible boxed futures) ACCEPTED.** `Vec<Arc<dyn FireAnt>>`
  matches mt5-bridge's tunnel.rs precedent; D-036's seam pattern (test-injectable
  fakes) is preserved — the plan's RPITIT sketch was unbuildable as written, and the
  landed shape is the contract.
- **Deviation 3 (sentry template) ACCEPTED.** mt5-bridge's proven 09-06 shape over the
  plan's tracing-layer sketch; the scrubber needles feed from the raw account parts.
- **Deviation 4 (test-only hooks) ACCEPTED.** Documented in doc comments; no
  production code path reads them.

Gates re-run at UNIFY (this session, bare exit codes):
`justrust test --workspace` → **252 passed, 0 failed, 2 ignored** (exit 0);
`cargo fmt --all --check` → clean; `justrust clippy --workspace --all-targets --
-D warnings` → exit 0. The mnb mutation was run at APPLY (MQI silver→copper red on
the strict EXPECTED table, restore green); no check file changed since, so no re-run
is owed (R-10).

Unmapped-scope check: no row in DEBT.toml owes this plan; DEBT-063 (owner creds)
unchanged and still gating 11-03.
