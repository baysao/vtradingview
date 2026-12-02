# 15-03 SUMMARY: sync-dnse (DNSE OpenAPI stock bars)

**Status: code complete and fixture-tested. Live checkpoint pending the owner's run.**

## Built (crates/sync-dnse)
- `config.rs`: `SYNC_DNSE_ACCOUNTS` (key:secret pairs, redacted in Debug) and `SYNC_DNSE_SYMBOLS`
  (validated tickers, uppercased, deduplicated).
- `signing.rs`: the reference request signature, checked against an independent HMAC value.
- `client.rs`: the signed `GET /price/ohlc` request builder and fetch. 429 is reported as an error.
- `rest.rs`: parallel-array reply parser. Mismatched lengths reject the whole reply.
- `stream.rs`: the WebSocket protocol (welcome, auth, subscribe, bar frames). Validation mirrors the
  reference. A bar is complete only when closed and its end has passed.
- `sink.rs`: the shared-ring writer. The tail rule (append, replace in place, drop older) and
  `tail_ts`. Writes only `bars:shared:{tf}:{symbol}`.
- `subscriptions.rs`: subscription diff, REST token bucket (halves on 429 for 60 s), forming-write throttle.
- `session.rs`: the live loops. WebSocket session with heartbeat, reconnect with gap backfill, and
  the daily D1 refresh through the bucket.
- `main.rs`: config, Redis connect, daily task, reconnect loop. Fatal auth stops the process.

## Plan changes (decided by the owner)
- Task 4 demand is dropped. The `demand:shared` key is not used. The symbol set comes from
  `SYNC_DNSE_SYMBOLS`, so no key other than `bars:shared:*` is touched.
- Forming bars do enter the ring, as Task 3 and AC-4 say, with `complete=false`. The earlier crate
  note that said otherwise was corrected.

## Verification
- `cargo test -p sync-dnse`: 32 passed.
- `cargo clippy -p sync-dnse --all-targets -- -D warnings`: clean.
- No-credential start: refuses with exit 1, prints no value.

## Not verified (waivers)
- Live DNSE calls and the WebSocket session: no live run. The protocol was taken from the reference
  and is not confirmed against DNSE.
- Redis writes: the tail rule and `tail_ts` need a live Redis. The local environment has no Redis
  reachable and `REDIS_URL` is not set.
- Multi-account rotation: not built. Only the first account is used.

## Checkpoint (blocking, owner)
1. Set `SYNC_DNSE_SYMBOLS` to 20 tickers and start a local Redis.
2. Run `mise run sync_dnse` and record the measured limits in `docs/dnse-sync.md`.
3. Compare one ticker's minute chart with the DNSE app.
4. Confirm the forming bar is marked `complete=false`, and that Redis has keys only under `bars:shared:*`.

Resume with "approved" or with the measured limits.
