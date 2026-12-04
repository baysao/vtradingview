# DNSE stock sync (sync-dnse)

`sync-dnse` writes DNSE OpenAPI stock bars into the shared ring. It is one of the source
services, and it writes only `bars:shared:{tf}:{symbol}` (no quote, meta or per-source key).

## Settings

| Variable | Required | Meaning |
|----------|----------|---------|
| `SYNC_DNSE_ACCOUNTS` | yes | `key:secret\|key:secret`. The first account is used; the others are counted and reserved. A malformed entry refuses start and names its index, never its value. |
| `SYNC_DNSE_SYMBOLS` | yes | Comma-separated tickers, for example `FPT,VIC,HPG`. Uppercased, deduplicated. There is no viewer demand: this list is the subscription set. |
| `REDIS_URL` | no | Defaults to `redis://127.0.0.1:6379`. |

No key or secret is printed. Errors name the setting and the rule only.

## What it does

- **1-minute stream.** One WebSocket to `wss://ws-openapi.dnse.com.vn/v1/stream?encoding=json`.
  Handshake from the reference: `welcome`, then `auth` (hex HMAC-SHA256 over `key:timestamp:nonce`),
  then `subscribe` on `ohlc.1.json` (forming) and `ohlc_closed.1.json` (closed). A ping goes out
  every 25 s; 75 s of silence drops the session.
- **Tail rule.** A bar with a newer ts is appended. A bar with the tail's ts replaces the tail in
  place. An older bar is dropped. Each stored bar carries `complete`, which is true only when the
  bar is marked closed and its end has passed.
- **Forming throttle.** At most one forming write per symbol per second.
- **Reconnect.** Transient failures back off from 1 s to 60 s. Before each reconnect the 1-minute
  REST bars since each stored tail are fetched and written through the same tail rule, so no bar is
  written twice.
- **Fatal.** An `auth_error` or `error` frame stops the process with exit code 1. Credentials are
  not retried.
- **Daily D1.** Every 6 hours the last 10 days of D1 bars are fetched per symbol, paced by a token
  bucket (2 requests per second). A 429 halves the rate for 60 s.

## Not built

- Multi-account rotation. Only the first account is used.
- The chart-API fallback in the reference. It is undocumented and excluded.

## Measured limits (checkpoint 15-03, pending the owner's run)

| Measure | Result |
|---------|--------|
| REST requests per second that succeed | not measured |
| Symbols per WebSocket connection that succeed | not measured |
| Reconnect behaviour | not measured |
| 1-minute bar latency | not measured |
| Daily D1 refresh time for the symbol list | not measured |

The checkpoint runs `mise run sync_dnse` with `SYNC_DNSE_SYMBOLS` set to 20 tickers and a local
Redis, and records the numbers in this table. No value is taken from the reference or from memory.

## Verification so far

- `cargo test -p sync-dnse`: 32 unit tests (config, signing against an independent HMAC, REST
  parsing, request building, stream parsing and validation, tail rule, token bucket, forming
  throttle, subscription diff).
- `cargo clippy -p sync-dnse --all-targets -- -D warnings`: clean.
- Started with no credentials and no symbols: refuses start with exit 1, prints no value.
- Live REST verified (2026-12-04, `.env` creds, dev box): sync-dnse `build_request` signed
  `GET /price/ohlc` returned 200 with 30 FPT M1 bars for the 14:00-15:00 ICT session window
  (OHLCV values populated, ts = bar open, epoch seconds). Outside session hours the same
  signed call returns 200 with empty `t[]` arrays plus `nextTime` (next session open), so
  empty bodies are normal and must never clear stored bars. The WebSocket stream also
  authenticated with the same credentials (stream auth is separate from REST signing).
- Transport note for dev boxes: a dead or absent local proxy exported as `HTTPS_PROXY`/
  `HTTP_PROXY` (reqwest honours these, PowerShell does not) makes every reqwest call fail
  with `tunnel error ... os error 10061`. Clear both vars before running sync-dnse or any
  hub fetch locally. Server hosts run without proxy vars and are unaffected.
- Still not run: sustained rate (REST req/s, symbols per WS connection), reconnect
  behaviour, 1-minute bar latency, D1 full-list refresh time.

## Reproducing the live check

`cargo run -p sync-dnse --example probe_signed` (keep the example checked in) prints the
parsed bar count plus a raw status/body for the same window. It is the standing credential
check: run it whenever DNSE starts failing to separate credential problems from transport
or market-hours problems.
