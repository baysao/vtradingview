# sync-bybit (15-07)

Fetches each configured Bybit ticker (any category) at its bar close and writes the closed klines to
`bars:shared:{tf}:BYBIT_{ticker}`. Nothing else is written. Run it with `mise run sync_bybit`.

## Settings
- `SYNC_BYBIT_SYMBOLS`: required, hub ticker forms: `BTCUSDT` (linear), `S_BTCUSDT` (spot),
  `I_BTCUSD` (inverse), `BTCUSDT.MARK`, `BTCUSDT.INDEX`. A leading `BYBIT_` is optional. An empty list refuses
  start: there is no shared Bybit list to default to.
- `SYNC_BYBIT_TFS`: comma list. Empty means all seven timeframes.
- `SYNC_BYBIT_URL`: REST base. Default `https://api.bybit.com`.
- `REDIS_URL`: from `mise.toml [env]` (dev: `redis://127.0.0.1:16379`).

## Key form (matches the hub)
The hub reads the Bybit ring under its ticker form, `BYBIT_<TICKER>`, for example
`bars:shared:M1:BYBIT_BTCUSDT`. The sync writes that same key. A plain `BTCUSDT` key would never be read.

## Scope
- Every category and kind the hub serves is accepted: linear, spot, inverse, mark and index. Each one is
  keyed by the hub's own ticker (`bars:shared:{tf}:BYBIT_S_BTCUSDT`, `BYBIT_BTCUSDT.MARK`, ...), so it never
  collides with another form. This replaces the earlier linear-only scope (owner decision).
- The hub's live publicTrade and tickers paths are unchanged.

## Behaviour
- Each (symbol, tf) fetches once at start, then at the next bar close plus 2 s.
- Each request asks for 2 klines. A bar is written as closed only when a newer bar is in the same reply.
  The newest row is always forming, so it is never written.
- The closed rule does not read the local clock. A clock that runs ahead of the exchange would otherwise
  write a forming bar as closed.
- Writes follow the shared ring rules: dedupe by last ts, RPUSH, LTRIM to the cap. Never DEL.
- A 429 halves the request budget for 60 s. A 403 stops the source: the process exits with code 3 until
  the block is checked. Other errors retry once, then wait for the next close.

## Measurements
| Check | Result |
|-------|--------|
| Local clock vs Bybit server time (dev Windows machine) | local clock about 58 s behind (measured 2026-12-02) |
| Rate-limit headers on the public kline endpoint | none returned, so the Bybit rate limit is not measured |
| Writes only under `bars:shared:*` (staging) | not run |
| Rate used over a session, any 429 or 403 | not run |

Live smoke test (dev, BTCUSDT M1): wrote 1 closed bar to `bars:shared:M1:BYBIT_BTCUSDT`.
This is not the staging checkpoint.

## Hub
History reads the shared ring first. A Fresh ring is returned before any upstream call, as in the
Binance path (verified by reading `routes/market.rs`). No `SYNC_BYBIT` switch was added for the same reason.
