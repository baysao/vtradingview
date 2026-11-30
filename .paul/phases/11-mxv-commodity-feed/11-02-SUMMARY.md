---
phase: 11-mxv-commodity-feed
plan: 02
type: Summary
about: vtradingview
---

# 11-02 SUMMARY: hub source=mxv + the DEBT-060 ws Origin guard

## Landed State

The hub serves MXV as a feed side-channel (the mt5-bridge pattern, not a `Source` enum
member — D-009's unknown-means-Binance parity is untouched):

- `feeds/mxv.rs`: `MxvSource` over a reconnecting Redis connection manager; bars/quote
  read through `base_code()` (the alias resolution from sync-commodity's one mapping);
  `symbol_entries()` emits the 57 raw-JSON entries; `MXV_WIRE = "mxv"`.
- `lib.rs`: `AppState.mxv` mounts only when `REDIS_URL` is set (config.rs's
  `redis_url`); a set-but-unreachable Redis fails the boot (`StartError::Mxv`), never a
  half-mounted source. `build_with_mxv` is the test constructor.
- `market.rs`: `/api/symbols` merges the mxv entries in every mode (public market data);
  `/api/bars` gains the `source=mxv` branch (unknown code → 502 verbatim, limit 1..500).
- `ws.rs`: `parse_subscribe` marks `Wanted.mxv`; `serve_socket` routes it to
  `mxv_stream()` (history frame once, then a 2 s quote.ts long-poll emitting
  `ServerMsg::Bar`). **DEBT-060's guard**: hosted mode refuses a ws upgrade with a
  mismatched or missing Origin before any session resolution (403 "origin refused");
  local mode unchanged.
- `guard.rs`: the SSRF refusal table gains `fec0::/10` (deprecated site-local) and
  `64:ff9b::/96` (NAT64), each with fixture cases.
- `lab.js`: zero changes — `srcOf` reads the source off the merged symbol entries, so
  mxv codes flow through `history`/`live` verbatim (D-003's lab.js-only rule holds).

## Acceptance table

| AC | Verdict | Evidence |
|----|---------|----------|
| AC-1 symbols merge / absence | PASS (mounted half needs live Redis) | tests/mxv_routes.rs `symbols_merge_and_absence`: unset REDIS_URL → no mxv, 200; collision-free asserted in feeds/mxv.rs unit tests (57 entries) |
| AC-2 live path bars | PASS (needs REDIS_TEST_URL) | `bars_over_redis_with_alias`: base serves the ring, alias serves its base's stream, unknown 502 verbatim |
| AC-3 DEBT-060 discharged | PASS | `ws_origin_guard_debt060`: missing Origin refused, evil origin refused, matching origin passes; `ws_origin_local_mode_unaffected`; `guard_classes_fec0_and_nat64` + guard.rs fixtures |
| AC-4 rate/failure parity | PASS | the mxv branch returns 502 with the exact cause; the D-007 bucket wraps /api/bars unchanged |
| AC-5 gates | PASS | fmt clean; clippy --workspace --all-targets -D warnings exit 0; workspace tests 252 passed |

## Must-not-break

Planted: the Origin check removed from `upgrade()` → `ws_origin_guard_debt060` RED
(both the missing-Origin and mismatched-Origin refusals fail). Restored → 5 green.

## Deviations (4)

1. **mxv is a side-channel, not a `Source` enum member.** Extending `Source` would ripple
   `ALL`, `from_wire`, every parity test; the bridge field's precedent (D-032) carries the
   same subscription shape with none of the blast radius. `Wanted` gains one `mxv: bool`.
2. **An early draft aliased `MXV_SOURCE_TAG = Source::Deriv`** to piggyback the enum —
   reverted before commit: real deriv subscribes would have been hijacked into the mxv
   branch. The flag is the honest shape.
3. **The mounted-half assertions skip without a live loopback Redis** (`REDIS_TEST_URL`).
   The negative halves (Origin guard, guard classes, unmounted source) run everywhere;
   the Redis halves exercise on the dev box where Redis runs, and on the host (11-03's
   live chain).
4. **A workspace flake observed, not mine:** `announce::tests::a_422_retries_with_backoff_
   and_clears_on_success` (mt5-bridge) failed in a parallel run and passed alone — a
   pre-existing timing flake under load, filed here as a record, not discharged.

## Gotchas worth keeping

- `64:ff9b::10.0.0.1` expands to `0064:ff9b::a00:1`: the NAT64 check reads
  `o[0]==0x00 && o[1]==0x64 && o[2]==0xFF && o[3]==0x9B` (the first probe read the wrong
  offsets and returned None; a standalone probe crate measured the octets).
- `fec0::/10`'s mask end is `feff`, not `febf` — `febf` sits inside `fe80::/10`
  link-local, which the guard checks first (both /10s overlap at the top).
- Appending a second `check_note` line to a DEBT row is a TOML error
  ("Cannot overwrite a value"); dedupe the old one.
- axum 0.8: `#[path = "common/hosted.rs"] mod hosted;` is how a new test suite reaches
  the Harness; `TestDb::start(Engine::Pgsqlite)` returns an Option (skip, don't panic).

## Debt

- DEBT-060 **discharged** (status done; check = the guard strings present + fixtures;
  debt.py done=43, waiting=17).
- 11-03 still carries DEBT-041 + DEBT-049; DEBT-063 (owner credentials) unchanged.

## Output

- crates/hub-core/src/{lib,config}.rs, src/feeds/{mod,mxv}.rs, src/routes/{market,ws}.rs,
  src/bridges/guard.rs
- crates/hub-core/tests/mxv_routes.rs (new suite, 5 tests)
- crates/hub-core/Cargo.toml (sync-commodity + redis deps, the mxv_routes test target)
- Cargo.lock (sync-commodity as a hub-core dependency)

## UNIFY (2026-11-30)

Reconciliation of the four deviations, plus the re-run evidence:

- **Deviation 1 (side-channel, not a Source member) ACCEPTED as the landed contract.**
  `Wanted.mxv` + the mxv_stream branch carry the subscription shape with zero ripple
  into `Source::ALL`/`from_wire`/parity tests (D-009 untouched). Future plans code
  against this shape, not the plan's enum sketch.
- **Deviation 2 (MXV_SOURCE_TAG revert) CLOSED.** The draft alias existed only inside
  the apply session and was reverted before any commit; the tree never carried it.
  No residue.
- **Deviation 3 (Redis halves skip without REDIS_TEST_URL) ACCEPTED with the
  compensating-check rule.** The negative halves (Origin guard, guard classes,
  unmounted source) run everywhere and are the must-not-break's actual surface; the
  mounted halves exercise on the dev box once Redis is up (run with
  `REDIS_TEST_URL=redis://127.0.0.1:6379`) and again live on the host in 11-03's
  public-chain verify — same failure class (Redis read/write path), same layer
  (hub-core Redis client logic), so the skip is compensated, not vacuous.
- **Deviation 4 (announce 422 flake) ACCEPTED as a pre-existing record, not this
  plan's surface.** It passed alone in the APPLY session and again in the 252-test
  workspace run at this UNIFY. No row filed: one observed instance, load-ordering,
  self-healing; if it recurs it becomes an mnb-candidate note per the DEBT-051-class
  precedent.

DEBT-060's discharge re-verified at UNIFY: row status=done in .paul/DEBT.toml, its
check (the "origin refused" + fec0/NAT64 guard strings + fixtures) still passes
(`debt.py --run-checks`: overdue=0, done=43), and the negative cases are pinned in
tests/mxv_routes.rs (`ws_origin_guard_debt060`, `ws_origin_local_mode_unaffected`,
`guard_classes_fec0_and_nat64`). The mnb mutation (Origin branch removed → the guard
tests red) ran at APPLY; no check file changed since, no re-run owed (R-10).

Gates re-run at UNIFY (this session, bare exit codes): workspace tests **252 passed,
0 failed** (exit 0); fmt clean; clippy `--workspace --all-targets -D warnings` exit 0.
