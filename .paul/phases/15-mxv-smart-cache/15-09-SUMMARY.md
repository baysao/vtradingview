# 15-09 SUMMARY: /api/bars reads the shared ring only

**Status: applied and committed (b7ef4bd). Staging checkpoint not run. Plan not closed.** Fix for the duplicate read seen in the production trace (`LRANGE bars:shared:M30:XAUUSD` then `LRANGE bars:deriv:M30:frxXAUUSD`).

## Cause (measured)
- `crates/hub-core/src/routes/market.rs` read the shared ring first, then fell back to the per-source key `bars:{source}:{tf}:{symbol}`.
- No code writes per-source keys any more. `record_shared` and `record_shared_closed` are the only writers (grep of `crates/hub-core/src`). So the fallback read could only add a round trip, or serve legacy per-source data as Fresh.

## Change
- Removed the per-source fallback from the bars route. Shared miss or stale now goes straight to the upstream, as the stale-on-error path already did.
- `layer.read()` is kept: the existing `redis_bars_routes` test still uses it to seed and read.

## Verification (measured 2026-12-02, dev Redis 127.0.0.1:16379)
- New test `crates/hub-core/tests/deriv_shared_only.rs::a_per_source_ring_never_answers_bars`: seeds a fresh per-source deriv ring with sentinel close 987654.5, shared ring empty, asserts the sentinel is absent from the response.
  - Negative control (original route, `git stash` of market.rs): exit 101, response carried `open 987654.5` from the per-source ring.
  - Fixed route: exit 0.
- Regression suites `justrust test -p hub-core --features test-idp --lib --test contract --test biquote_routes --test redis_bars --test redis_bars_routes --test mxv_routes --test deriv_shared_only`: exit 0, 205 passed, 0 failed.
- Clippy `-D warnings`: exit 101 on HEAD and with the change alike. Cause: `tests/pairing_routes.rs:667` (unused assignment), outside this change.

## Deviations and notes
- The first version of the test failed for the wrong reason, twice: the seed bar was still forming (dropped by `closed_bars`), then the Redis layer was not passed to `build_with_biquote` (`None` in the 4th argument). Both were fixed before the negative control counted.
- Not verified: whether the demand member `M30:frxXAUUSD` (raw symbol) matches the job symbol in `sync-deriv` `main.rs`. Needs a live check.
- Pre-existing em dashes in `routes/market.rs` (lines 75, 347, 460) are outside this change and were left alone.
