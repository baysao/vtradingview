# 15-01 SUMMARY: MXV on the shared ring

## Result
- MXV bars live only under `bars:shared:D1:{base}`. The sync writes that key. The hub reads it with `read_shared`.
- No `bars:fireant:*`, `quote:*` or `meta:*` key is written by the sync, and none is read by the hub.
- Non-D1 requests are refused with "MXV has daily bars only; tf {tf} is not available" on `/api/bars` and on the ws subscribe.
- Stale rings are served with `x-bars-age-s`. MXV counters appear under `/api/status` `mxv.cache`.
- `/wait` long-poll now triggers on the newest stored bar, not a quote key.

## Verification (actual output)
- `cargo test -p sync-fireant`: all suites pass (6, 7 with 2 ignored, 8, 4).
- `cargo test -p hub-core --lib only_d1_passes_the_tf_rule`: pass.
- Planted defect (tf rule forced to allow every tf): test FAILED, then restored and PASS.
- `cargo test -p hub-core --features test-idp --test mxv_routes`: 6 pass, but the Redis-backed tests
  print "skipping (no REDIS_TEST_URL)" and return. They did not exercise Redis. Not verified against a live store.
- Clippy: `sync-fireant` clean. `hub-core` has one warning in `mxv_routes.rs` (an unused mut in the
  untouched ws origin test) and pre-existing errors in `biquote_routes.rs` and `pairing_routes.rs`.

## Deviations from the original plan text
- The original plan read `bars:mxv:D1` through a separate copy. Removed: one ring, one key.
- Counters: `mxv_hits`, `mxv_misses`, `mxv_stale_served` (MXV-specific), not the shared `hits` etc.
- Stale age is a header, not a body field, so the MxvBar shape is unchanged.

## Not done
- Live verification against Redis (no local Redis, `REDIS_TEST_URL` unset).
- Removal of old `bars:fireant:*`, `quote:*`, `meta:*` keys: owner-approved step, not done.
- Frontend picker check (checkpoint).
