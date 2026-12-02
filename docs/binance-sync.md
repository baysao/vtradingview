# sync-binance (15-06)

Fetches each configured crypto symbol at its bar close and writes the closed klines to
`bars:shared:{tf}:{symbol}`. Nothing else is written. Run it with `mise run sync_binance`.

## Settings
- `SYNC_BINANCE_SYMBOLS`: comma list. Empty means the hub's crypto list (`BINANCE_CRYPTO` in hub-types).
- `SYNC_BINANCE_TFS`: comma list. Empty means all seven timeframes.
- `SYNC_BINANCE_URL`: REST base. Default `https://api.binance.com`.
- `REDIS_URL`: from `mise.toml [env]` (dev: `redis://127.0.0.1:16379`).

## Behaviour
- Each (symbol, tf) fetches once at start, then at the next bar close plus 2 s.
- Each request asks for 2 klines. Only the closed bar is written. The forming bar is never written.
- Writes follow the shared ring rules: dedupe by last ts, RPUSH, LTRIM to the cap. Never DEL.
- Budget: weight-based token bucket (5 weight per second, burst 10). One klines call with limit 2 costs 2 weight (measured live). 429 halves it for 60 s. 418 stops all requests until Retry-After.
- A failed fetch retries once at the next jitter slot, then waits for the next close.

## Hub
- History: `read_shared` is already used by `/api/bars`, the WebSocket subscribe path and the MXV path. A Fresh ring answers with no Binance REST call. A Miss goes upstream and records back.
- Live aggTrade is unchanged. The forming candle stays in the hub.
- No `SYNC_BINANCE` switch was added: it would change nothing, because the Fresh-ring read is not gated.

## Measurements (owner checkpoint, not yet run)
| Check | Result |
|-------|--------|
| Writes only under `bars:shared:*` (staging) | not run |
| Klines requests per minute per chart | not run |
| Forming candle moves with trades, closed only at rollover | not run |
| Weight used and any 429 over a session | not run |

Live smoke test (dev, 20 s, BTCUSD M1): wrote 1 closed bar to `bars:shared:M1:BTCUSD`. This is not the staging checkpoint.
