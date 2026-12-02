# Stock daily sync (15-02)

Daily FireAnt bars for Vietnamese stocks (HSX, HNX, UPCOM), written to `bars:shared:D1:{symbol}`.
Runs inside `sync-fireant` and is OFF unless `STOCK_SYNC_ENABLED=1`.

| Setting | Default | Meaning |
|---|---|---|
| `STOCK_SYNC_ENABLED` | off | `1` or `true` turns the nightly job on |
| `STOCK_SYNC_HOUR` | 16 | Asia/Ho_Chi_Minh hour the pass starts (0 to 23) |

Routes used (documented in `.paul/fireant v1.json`): `GET /instruments`, and
`GET /symbols/{symbol}/historical-quotes?startDate&endDate&offset&limit`. No interval parameter,
so daily only.

## Behaviour
- First pass: paged backfill of up to 500 days per ticker, oldest first, dedupe by date.
- Later passes: the last 5 trading rows per ticker (10 calendar days requested).
- The sink only appends dates newer than the stored last ts, so re-runs add nothing.
- One retry per ticker; a final failure goes to the error sink and the pass continues.
- The job uses the first account in `SYNC_FIREANT_ACCOUNTS`. Credentials are never logged.

## Measurements (checkpoint, not yet run)
Fill these in from a live run on 20 tickers with the owner's account. Until then they are unknown.

- Largest accepted `limit` per history page: **unknown** (code default `PAGE_LIMIT = 100`)
- Requests per second that drew no 429: **unknown**
- Backfill time per ticker: **unknown**
- Error text seen: **unknown**

Concurrency and page size are set from these numbers, not from the defaults above.
