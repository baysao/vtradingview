# FireAnt API: what it can serve for short-time data

Source of truth: `.paul/fireant v1.json` (Swagger 2.0, 607 paths, fetched from
`https://restv2.fireant.vn/swagger/docs/v1`). Every claim below cites that file, or is marked
otherwise.

Labels: **seen** = read in the spec or the site bundle. **inferred** = reasoned from seen facts.
**unknown** = not established; needs a live probe or FireAnt's answer.

## Summary

The documented API serves **daily** price bars and reference data. It does not serve intraday
bars, ticks, realtime quotes or a streaming feed. Short-time data (minute, tick, realtime) is
not available through the documented surface.

## Price data

| Need | Documented route | What it returns | Status |
|---|---|---|---|
| Daily OHLC for a stock or commodity | `GET /symbols/{symbol}/historical-quotes?startDate&endDate&offset&limit` | One row per date: `priceOpen`, `priceHigh`, `priceLow`, `priceClose`, `totalVolume`, etc. | **seen** |
| Interval or resolution on OHLC | none | No `interval`, `resolution`, `range` or `timeframe` parameter exists on any route. | **seen** (full scan of 607 paths) |
| Intraday bars | none | No route returns minute or hour OHLC. | **seen** (path and summary scan) |
| Realtime quote (last price, bid, ask) | none | No route returns a current price for a symbol. | **seen** |
| Tick or trade stream | none | No route streams trades. | **seen** |
| Streaming or websocket | none | The spec has push-token and livestream routes only. | **seen** |
| Valuation | `GET /symbols/{symbol}/estimated-price` | DCF, PE, PB and Graham estimates. Not a price. | **seen** |
| Top movers | `GET /symbols/movers?exchange&type&topType&count` | A list of symbol strings, no price series. | **seen** |

## Partial and out-of-scope routes that look like intraday

- **IR engagement metrics:** `GET /ir/{symbol}/metrics?granularity=day|hour` returns counts,
  not prices. The spec notes that hourly data is kept for 14 days only. **seen**
- **Industry historical stats:** `GET /industries/{industryCode}/historical-stats` covers
  industries, not individual prices. **seen**
- **IR quote snapshot:** the `IRQuoteSnapshot` model (`price`, `change`, `high`, `low`,
  `volume`) appears only inside the IR public page payload, not as a standalone quote route.
  It is a page payload, not a documented quote API. **seen** (model), **inferred** (not a
  quote API)

## Reference data (for building the universe)

| Need | Route | Auth | Status |
|---|---|---|---|
| All tickers | `GET /instruments` | none in the spec | **seen** |
| Search by keyword, exchange, type | `GET /symbols/search?keywords&exchange&type&offset&limit` | `symbols-read` | **seen** |
| One ticker's details | `GET /symbols/{symbol}` | `symbols-read` | **seen** |
| Industry membership | `GET /icb/{industryCode}/symbols` | per spec | **seen** |

## Authentication

- OAuth2 with an implicit flow against `https://accounts.fireant.vn/connect/authorize`. Scopes
  include `symbols-read` and `orders-read`. **seen**
- Refresh uses `RefreshTokenRequest` and `RefreshTokenResult`. The exact refresh path is
  **unknown**; the sync client in `crates/sync-fireant` already implements a login and refresh
  flow against the documented routes.
- The spec gives **no rate limit** and **no licensing terms** for market data. **seen** (absence)

## Plan gating (from the public site, not the spec)

The website's entitlement table lists stock tick data as realtime under a paid plan.
**seen** in the public bundle (`entitlements-*.js`). Reusing the site's private realtime
stream would bypass that gating, so this project does not do it.

## Open questions (unknown)

1. The live rate limit on `historical-quotes`, and the largest accepted `limit`. Measure in
   plan 15-02's checkpoint.
2. Whether today's daily row updates during the session. Measure with a live probe.
3. Whether FireAnt offers a documented realtime or intraday API on any plan. Ask FireAnt.
4. Licensing for public redistribution of daily bars. Deferred by the owner (PROJECT.md Q2).

## Implications for this project

- Stock and commodity charts through the documented API are **daily** (D1) only. Plan 15-01
  refuses other timeframes with the cause, so no intraday label is ever shown on daily data.
- Realtime stock data needs one of: FireAnt's official realtime API (to ask), or a licensed
  market-data vendor (to find).
