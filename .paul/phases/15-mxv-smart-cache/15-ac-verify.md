# Phase 15: AC verification (DEBT-077)

Run date: 2026-12-02. Commands run bare with `; echo EXIT=$?`. Redis: `REDIS_TEST_URL=redis://127.0.0.1:16379`.

## Gates

| Gate | Command | Result |
|------|---------|--------|
| sync-biquote lib | `justrust test -p sync-biquote --lib` | EXIT=0, 24 passed (baseline 24) |
| sync-binance lib | `justrust test -p sync-binance --lib` | EXIT=0, 24 passed (baseline 24) |
| sync-bybit lib | `justrust test -p sync-bybit --lib` | EXIT=0, 24 passed (baseline 24) |
| sync-deriv lib | `justrust test -p sync-deriv --lib` | EXIT=0, 28 passed (baseline 27, +1 new pool test) |
| clippy | `justrust clippy -p sync-biquote -p sync-binance -p sync-bybit -p sync-deriv --all-targets -- -D warnings` | EXIT=0 |
| hub redis_bars | `justrust test -p hub-core --test redis_bars` | EXIT=0, 9 passed |
| hub redis_bars_routes | `justrust test -p hub-core --test redis_bars_routes` | EXIT=0, 2 passed |
| hub contract | `justrust test -p hub-core --test contract` | EXIT=0, 3 passed |
| hub mxv_routes | `justrust test -p hub-core --features test-idp --test mxv_routes` | EXIT=0, 6 passed |
| hub biquote_routes | `justrust test -p hub-core --features test-idp --test biquote_routes` | EXIT=0, 6 passed |
| hub live path (new) | `justrust test -p hub-core --lib live_forming_bar_is_never_collected_under_any_source_rules` | EXIT=0, 1 passed |
| hub live path (existing) | `justrust test -p hub-core --lib rollover_collects_only_the_closed_bar_when_enabled` | EXIT=0, 1 passed |

The plan's target `cargo test -p hub-core --test shared_cache` does not exist. The hub targets above were used instead.

## Acceptance criteria

| AC | Status | Test or command | Exit / count |
|----|--------|-----------------|--------------|
| 15-05 AC-6 Errors and budget | Fail | Budget part: `budget::tests` (in sync-biquote lib run). Retry part: read of `main.rs` (retry once, then next close) looks right but is not unit-tested. Rustrak part violated (evidence below). | sync-biquote lib EXIT=0 |
| 15-05 AC-7 Hub stops polling, keeps reading | Fail | Ring reads: `biquote_routes` fresh_ring_answers_without_the_upstream, upstream_failure_serves_the_stale_ring_not_a_502. Violation: stale response has no `x-bars-age-s` (evidence below). Poll-loop gating not checked (stopped on Fail). | biquote_routes EXIT=0, 6 passed |
| 15-06 AC-6 Live forming bar stays in the hub | Pass | `live_forming_bar_is_never_collected_under_any_source_rules` (binance rules) and `rollover_collects_only_the_closed_bar_when_enabled` | EXIT=0, 1 + 1 passed |
| 15-06 AC-9 Hub read path | Fail | Fresh path: redis_bars_routes, biquote_routes fresh-ring test. Violation: stale branch returns no header (evidence below). | EXIT=0 on the tests run; AC fails on the header |
| 15-07 AC-6 Mark and index rows | Pass | sync-bybit `client::tests::rows_are_reversed_to_oldest_first_and_mark_rows_have_zero_volume` | sync-bybit lib EXIT=0, 24 passed |
| 15-07 AC-7 Live trade tail stays in the hub | Pass | `live_forming_bar_is_never_collected_under_any_source_rules` (bybit rules) | EXIT=0, 1 passed |
| 15-07 AC-10 Hub read path | Fail | Same header violation as 15-06 AC-9 (generic bars route, market.rs). | EXIT=0 on the tests run; AC fails on the header |
| 15-08 AC-4 Pool reuse, no socket per request | Pass (sequential call pattern) | `pool::tests::sequential_requests_reuse_one_socket` (local ws server counts accepts: 5 requests, 1 socket, idle 1) | sync-deriv lib EXIT=0, 28 passed |
| 15-08 AC-7 Empty windows | Fail | No window walk in the sync (evidence below). LTRIM part holds: `sink::write_closed` returns before LTRIM when nothing is fresh. | sync-deriv lib EXIT=0 (client::tests covers helpers only) |
| 15-08 AC-8 Live ticks tail stays in the hub | Pass | `live_forming_bar_is_never_collected_under_any_source_rules` (deriv rules) | EXIT=0, 1 passed |
| 15-08 AC-11 Hub read path | Fail | Same header violation as 15-06 AC-9. | EXIT=0 on the tests run; AC fails on the header |

Open: none of the ACs in this set. Staging-only items (the AC-8 and AC-10 measured limits, and the live Redis inspection) are outside this list.

## Failure evidence

1. 15-05 AC-6, Rustrak not wired: `crates/sync-biquote/src/main.rs:4` reads "Final failures are written to stderr. Rustrak reporting is not wired in this crate yet." The final-failure branch (main.rs, "failed twice ... waiting for the next close") only calls `eprintln!`. The AC says every final failure goes to Rustrak.

2. `x-bars-age-s` missing on non-MXV stale responses (15-05 AC-7, 15-06 AC-9, 15-07 AC-10, 15-08 AC-11). The header is produced in one place only: `crates/hub-core/src/routes/market.rs:307-309` (`mxv_bars_response`). Stale-served branches return a plain body without it:
   - biquote: `routes/market.rs:399` `return json_ok(&tail(bars, limit));`
   - binance, bybit, deriv (generic bars route): `routes/market.rs:221` `return json_ok(&bars);`

3. 15-08 AC-7, no window walk: `crates/sync-deriv/src/client.rs:141-152` `fetch()` makes one `ticks_history` request per call. `window_plan` and `windows_needed` (client.rs:84-93) have no caller outside their tests. The four-empty-batch stop exists only in the hub (`crates/hub-core/src/sources/deriv.rs:172`, `:196`). Plan 15-08 Task 2 said to port the window walk.

## Product code changed

Test code only. No non-test product code changed.
- `crates/sync-deriv/src/pool.rs`: appended `#[cfg(test)] mod tests` with `sequential_requests_reuse_one_socket`.
- `crates/hub-core/src/feeds/state.rs`: added `live_forming_bar_is_never_collected_under_any_source_rules` in the existing test module, and added `bybit` to that module's `use crate::sources::{...}` line.

## Other findings (not in the AC list)

- Plan 15-06/07/08 Task 4 describes `SYNC_BINANCE`, `SYNC_BYBIT`, `SYNC_DERIV` flags on the hub read path. No such flag exists in `crates/hub-core/src`. The shared-ring read in `routes/market.rs` runs for every source with no flag.
- Pool bound: `RpcPool::request` (pool.rs) caps idle sockets at `max` but does not count open sockets. Concurrent callers would open more than `max`. sync-deriv calls it sequentially, so AC-4 holds for the product's call pattern.

## Follow-up (2026-12-02)
- DEBT-079 fixed: `with_stale_age` sets `x-bars-age-s` on the generic and biquote stale fallbacks. Unit test `stale_non_mxv_carries_age_header` passes. The route is not driven by a live upstream failure.
- DEBT-080 resolved by amending 15-08 AC-7 (D-042): the walk clause belongs to the hub. Test `empty_windows_leave_the_ring_unchanged` passes.
- DEBT-081 (15-05 AC-6, Rustrak for sync-biquote) remains FAIL: needs an owner-created project and DSN.
