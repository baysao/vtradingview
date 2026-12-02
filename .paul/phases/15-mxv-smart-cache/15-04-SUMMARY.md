# 15-04 SUMMARY: existing sources onto the shared ring

**Status: applied except AC-2 (forming throttle). Staging checkpoint not run. Plan not closed.**

## Done (hub-core)
- **AC-6, per-source writes removed.** Every `record(source, ...)` bar write is gone: the biquote poll loop,
  `/api/bars` miss path, the biquote `/api/bars` miss path, and the subscribe miss path in `feeds/hub.rs`.
  The `ws.rs` biquote history no longer reads the per-source ring either. A grep for `.record(` finds no
  per-source call left. Only `bars:shared:{tf}:{instrument}` is written.
- **AC-5, stale seed on upstream failure.** When an upstream fails, an aged shared ring (Stale) seeds the
  subscribe instead of an error (`stale_ring` in `feeds/hub.rs`). `routes/ws.rs` biquote history does the same.
  `routes/market.rs` already served Stale on error. Fresh rings are still used first.
  MXV needs no change: its history frame reads the stored shared ring directly, with no upstream to fail.
- **AC-1, closed bars reach the shared ring on rollover, behind `SHARED_CACHE_LIVE=1` (off by default).**
  `feeds/state.rs` collects each rollover's closed bar when collection is on. `feeds/upstream.rs` hands them to
  `FeedHub::publish_closed`, which sends them over a bounded channel (1024). The write task calls
  `record_shared`. A full queue drops the bar and counts it (`LIVE_DROPPED`); it never blocks the feed.
  Test: `rollover_collects_only_the_closed_bar_when_enabled`.
- **AC-4, one budget per source.** `market/budget.rs` is a token bucket per source, shared by every history
  fetch in `BarsCache`. A fetch waits up to 10 s for a token, then fails. A 429 or "Too Many Requests" halves
  that source's rate for 60 s, then restores it. Rate: `BARS_BUDGET_RPS`, default 5 per second.
  Tests: `burst_is_spent_then_refill_follows_the_rate`, `a_429_halves_the_rate_for_sixty_seconds_then_restores_it`,
  `tokens_never_exceed_the_burst`.
  Waiver: live WebSocket traffic is not counted, only history fetches.

## Not done
- **AC-2, forming throttle and tail replace in place.** The hub ring has no `complete` flag, so a forming bar
  written there would read as closed, which AC-5 forbids. The hub writes closed bars only.
- **Task 2 biquote cadence.** Superseded by plan 15-05 (sync-biquote). Not done here, as the plan says.

## Verification
- `cargo test -p hub-core`: all suites pass (lib 164).
- `cargo clippy -p hub-core --all-targets -- -D warnings`: exit 0.
- Planted defect (write forming as closed): not run. The rollover test is the AC-1 guard.

## Contract fixture change (owner attention)
`tests/contract/recorded/status.json` now records `mxv.cache {hits, misses, stale_served}`. That key was added
by plan 15-01 (`/api/status`), and the recorded shape had not caught up. The change is additive: no existing key
moved. The Python oracle is retired, so the fixture is the only baseline. Please confirm this is acceptable.

## Checkpoint (blocking, owner, staging)
Set `SHARED_CACHE_LIVE=1`, open a deriv M1 chart, confirm the newest bar updates each minute, check the biquote
D1 request rate, check the stale ring with the upstream blocked, and confirm Redis holds bars only under
`bars:shared:*`.
