# 15 demand round trip, live evidence (DEBT-078, D-041)

Run 2026-12-02 against the dev Redis (127.0.0.1:16379, redis 8.12.0), REDIS_TEST_URL set.

- `justrust test -p hub-core --test demand_round_trip`: exit 0, 1 passed.
  The hub's `touch_demand("binance", M1, "ZZDEMANDRT")` writes member `M1:ZZDEMANDRT` (the hub's Tf::M1 wire name; an earlier draft wrote 1m and passed only because it was self-consistent) into `demand:shared`
  with score = now (checked with ZSCORE).
- `justrust test -p sync-binance --test demand_round_trip`: exit 0, 1 passed.
  The sync's `reconcile` returns `("M1","ZZDEMANDRT")` for a fresh member and drops it at now + 61 s (lease 60 s).

Scope: this proves the shared key contract (member format, score, lease expiry) on live Redis. It does not run
a full HTTP view into a running sync process, so the end-to-end fetch timing is still open for the staging run.
Both tests clean up their member with ZREM.
