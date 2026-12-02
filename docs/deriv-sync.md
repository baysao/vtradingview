# sync-deriv (15-08)

Fetches each configured Deriv symbol at its bar close and writes the closed candles to
`bars:shared:{tf}:{instrument}`, where the instrument comes from the hub's `deriv_symbol_base`
(frxEURUSD becomes EURUSD). Nothing else is written. Run it with `mise run sync_deriv`.

## Settings
- `SYNC_DERIV_SYMBOLS`: optional, the Deriv symbols (for example `frxEURUSD,OTC_NDX`). Empty means every
  active symbol in the hub's groups (forex, commodities, cryptocurrency, indices), as the hub's `symbols()` lists
  them. Live check: 43 symbols on 2026-12-02.
- `SYNC_DERIV_TFS`: comma list. Empty means all seven timeframes.
- `SYNC_DERIV_POOL`: socket cap, default 2. A placeholder: the checkpoint sets the value. Zero or a non-number refuses start.
- `SYNC_DERIV_URL`: default `wss://api.derivws.com/trading/v1/options/ws/public`.
- `REDIS_URL`: from `mise.toml [env]` (dev: `redis://127.0.0.1:16379`).

## Behaviour
- Each (symbol, tf) fetches once at start, then at the next bar close plus 2 s.
- Each request asks for 2 candles (`ticks_history`, `style: candles`, `end: latest`). The newest candle is
  still forming and is never written. A candle is closed when a newer one is in the reply (no clock read).
- Sockets come from the pool (`RpcPool`, ported from the hub): reused, `req_id` matched, a failed round trip
  retries once on a fresh socket.
- A rate-limit reply halves the budget for 60 s. A "market is closed" reply is normal on weekends and
  waits for the next close.
- When no list is configured, the active list is re-read hourly. A new symbol starts syncing at the next
  refresh, and a symbol Deriv no longer lists stops. A failed refresh keeps the current list.
- Writes follow the shared ring rules: dedupe by last ts, RPUSH, LTRIM to the cap. Never DEL.

## Scope and deviations from the plan
- Demand is not reconciled (owner decision: drop demand:shared). Without a configured list, the symbol set is
  the hub's full active list, which replaces the earlier config-only scope (owner decision).
- Requests run one at a time, so one socket is used in practice. The pool is in place for the checkpoint.
- The multi-window history (`window_plan`, `windows_needed`) is ported and tested but not used by the sync,
  which asks for 2 candles only.

## Shared code moved
- `deriv_symbol_base`, `DERIV_INDEX` and `py_slice` moved from hub-core `market/instruments.rs` to
  hub-types `market.rs`. hub-core re-exports them, so the hub and the sync share one definition.

## Hub
History reads the shared ring first. A Fresh ring is returned before any upstream request, on the same
route code as the Binance and Bybit paths (verified by reading `routes/market.rs`). No `SYNC_DERIV` switch was
added, because it would change nothing.

## Measurements
| Check | Result |
|-------|--------|
| Pool size that holds up under the full symbol list | not measured (checkpoint) |
| Deriv rate limit and weight per call | not measured |
| Writes only under `bars:shared:*` (staging) | not run |
| Socket reuse (idle count after a cycle) | not measured |

Live smoke test (dev, frxEURUSD M1, 40 s): wrote closed candles to `bars:shared:M1:EURUSD`.
This is not the staging checkpoint.
