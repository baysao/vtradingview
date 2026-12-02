# sync-biquote (15-05)

Fetches each configured symbol at its bar close and writes the closed bars to
`bars:shared:{tf}:{symbol}`. Nothing else is written. Run it with `mise run sync_biquote`.

## Settings
- `BIQUOTE_SYNC_SYMBOLS`: required, comma list (for example `XAUUSD,EURUSD`). Empty refuses start.
  There is no default list, and no demand reconciler (owner decision: drop demand:shared).
- `BIQUOTE_SYNC_TFS`: comma list. Empty means all seven timeframes.
- `BIQUOTE_URL`: default `https://biquote.io/api`.
- `REDIS_URL`: from `mise.toml [env]` (dev: `redis://127.0.0.1:16379`).

## Hub switch
- `BIQUOTE_SYNC=1` stops the hub's own biquote poll loop. The hub then reads biquote history from the
  shared ring. Off by default, so the hub is unchanged until it is turned on.
- Trade-off while it is on: the hub no longer polls biquote, so the live candle that charts redraw
  comes only from the sync's closed bars (one per close, plus the 2 s jitter). Turn it on only after the
  staging checkpoint has confirmed the chart behaviour.

## Behaviour
- Each (symbol, tf) fetches once at start, then at the next bar close plus 2 s.
- Each request asks for 2 bars. Biquote's `isOpen` flag marks the forming bar, and only closed bars are written.
- Writes follow the shared ring rules: dedupe by last ts, RPUSH, LTRIM to the cap. Never DEL.
- A 429 halves the request budget for 60 s. A failed fetch retries once, then waits for the next close.
- The source budget is 2 requests per second (assumed, not measured).

## Measurements
| Check | Result |
|-------|--------|
| Writes only under `bars:shared:*` (staging) | not run |
| Biquote rate limit and any 429 over a session | not run |
| Chart behaviour with `BIQUOTE_SYNC=1` (staging) | not run |

Live smoke test (dev, XAUUSD M1 and H1, 20 s): wrote closed bars to `bars:shared:M1:XAUUSD` and
`bars:shared:H1:XAUUSD`. This is not the staging checkpoint.
