# 15-02 SUMMARY: stock daily sync (code and fixtures)

## Done
- `FireAntApi::instruments()` and `history_page(symbol, from, to, offset, limit)`: new methods in
  `crates/sync-fireant/src/fireant.rs`. The existing `bars()` is unchanged.
- `crates/sync-fireant/src/stock.rs`: universe filter (stock, HSX/HNX/UPCOM), paged backfill with
  dedupe, 5-row nightly refresh, Vietnam-time scheduler, `StockConfig` (off by default).
- Writes go through the MXV shared-ring sink: `bars:shared:D1:{symbol}` only.
- `main.rs` starts the stock job beside the MXV poller only when `STOCK_SYNC_ENABLED=1`.
- `docs/stock-sync.md` with the settings and the unfilled checkpoint measurements.

## Verification (actual output)
- `cargo test -p sync-fireant --test stock`: 7 passed.
- Full `cargo test -p sync-fireant`: all suites pass.
- `cargo clippy -p sync-fireant --all-targets -- -D warnings`: clean.
- Planted defect (dedupe removed from the merge): the merge test FAILED, then restored and PASS.

## Not done
- Live measurement (checkpoint): page size, request rate, backfill time. Unknown until run.
- The hub has no stock source yet. `/api/bars` and the ws path serve only mxv, biquote and the
  exchanges. Stock charts need a source wired into the hub before anyone can see these bars.
- The Redis write path is the shared sink from MXV, which needs REDIS_TEST_URL to run for real.
