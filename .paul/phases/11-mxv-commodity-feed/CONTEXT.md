# Phase 11: MXV commodity feed — CONTEXT

*Created 2026-11-30 via /paul:discuss. Handoff to /paul:plan.*

## Vision

vtradingview gains MXV commodity contracts as a first-class feed source. A background
`sync_commodity` service polls FireAnt's MXV dashboard (fireant.vn/b/dashboard), syncs all
44 MXV codes into Redis, and the hub reads prices from Redis so users chart commodity
contracts (corn, soybean, coffee, metals, rubber, LME steel …) alongside
deriv/bybit/binance/mt5.

## The mapping (owner-supplied, pinned as static config)

44 MXV codes collapse onto **29 base price chains**: micro/mini/nano contracts (ZLE, MZL,
XB, XW, MQI, CP2CO, …) share the base contract's price, so only 29 real streams are
synced; the other 15 codes alias their base. Micro/mini prices may drift slightly from
the base — reconcile against the MXV table before accepting the alias.

| # | Base chain | Codes | Exchange |
|---|-----------|-------|----------|
| 1 | Soybean oil (ZL) | ZLE, MZL | CBOT |
| 2 | Soybean (ZS) | ZSE, MZS, XB | CBOT |
| 3 | Soybean meal (ZM) | ZME, MZM | CBOT |
| 4 | Wheat SRW (ZW) | ZWA, MZW, XW | CBOT |
| 5 | Corn (ZC) | ZCE, MZC, XC | CBOT |
| 6 | Wheat Kansas (KE) | KWE | CBOT |
| 7 | Coffee Arabica (KC) | KCE | ICE US |
| 8 | Sugar 11 (SB) | SBE | ICE US |
| 9 | Cotton (CT) | CTE | ICE US |
| 10 | Cocoa (CC) | CCE | ICE US |
| 11 | Robusta coffee | LRC | ICE Europe |
| 12 | White sugar | QW | ICE Europe |
| 13 | Copper (HG) | CPE, MHG, MQC, CP2CO | COMEX |
| 14 | Silver (SI) | SIE, MQI, SIL, SI5CO | COMEX |
| 15 | Platinum (PL) | PLE, PL1NY | NYMEX |
| 16 | Aluminium | ALI | COMEX |
| 17 | Rubber RSS3 | TRU | OSE |
| 18 | Rubber TSR20 | ZFT | SICOM |
| 19 | Crude palm oil (FCPO) | MPO | Bursa Malaysia |
| 20 | Iron ore IODEX | FEF | SGX |
| 21 | Lead | LEDZ | LME |
| 22 | Copper LME | LDKZ | LME |
| 23 | Zinc | LZHZ | LME |
| 24 | Aluminium LME | LALZ | LME |
| 25 | Nickel | LNIZ | LME |
| 26 | Tin | LTIZ | LME |
| 27 | Scrap steel CFR Turkey | SSC | LME |
| 28 | Rebar FOB Turkey | SSR | LME |
| 29 | HRC FOB China | LHC | LME |

## Goals

1. **`sync_commodity` background service** (Rust, new crate in the workspace): polls
   FireAnt's dashboard endpoints (no public API — reverse-used XHR endpoints, shape
   auto-discovered best-effort at plan time), writes all 44 codes into Redis using the
   44→29 mapping (29 streams, 15 aliases).
2. **Redis as the intermediate store** — hub never calls FireAnt. Suggested layout
   (plan confirms): `mxv:bars:{code}` ring of recent candles + `mxv:quote:{code}` last
   snapshot with timestamp.
3. **MXV as a full feed source** in the hub pipeline: `/api/symbols` gains the 44 codes
   as `source=mxv`, ws subscribe gains an `mxv` branch, codes are chartable in the
   existing engines (live candles end to end).
4. **Bar shape best-effort auto-discover**: if FireAnt exposes OHLC candles, store them;
   else store quotes and synthesize bars from tick-synced quotes (D-004 closed-bar
   precedent: publish once on roll-over).

## Approach decisions (owner, 2026-11-30)

- Upstream: **(b)** FireAnt dashboard polling (scraping their own XHR calls); no API key.
- Runtime: **Rust** (workspace crate; reuses reqwest+rustls, tracing ring, sentry→Rustrak;
  Go rejected — second toolchain, no payoff at 44-symbol cadence).
- **Redis + sync_commodity both run as mise-managed services on the host**
  (14.225.216.12); Redis is new infrastructure, installed and unit-managed like caddy/vtv.
- Integration shape: **(a)** full feed source, not a separate dashboard page.
- Phase: **11**, directory `.paul/phases/11-mxv-commodity-feed/`; milestone placement
  (v0.3 add-on vs v0.4 opener) decided at plan time.

## Assumptions (owner may override at plan)

- Poll cadence starts at FireAnt's own refresh interval (1–10 s), tuned after shape
  discovery.
- New Rustrak project `vtradingview:sync-commodity` with its own DSN env var
  (`RUSTRAK_DSN_SYNC_COMMODITY`), error-only layer, rustls ring provider installed once.
- The 44→29 mapping ships as static config + a test pinning all 44 codes; no runtime scrape
  of the mapping.
- Failure posture: FireAnt endpoint changes degrade honestly — a parse failure logs a
  Rustrak error with the verbatim cause; hub serves stale Redis data with its age visible.

## Carried debt

None names this phase (debt check 2026-11-30: overdue=0, scheduled=2 — DEBT-057 logbus
reload redaction, DEBT-058 Rustrak scrub enforcement; waiting=17 vs the 12 budget → the
next PLAN schedules at least one discharge; candidates DEBT-041/049/060).

## Open questions for /paul:plan

1. Exact FireAnt endpoints and payload shape (first plan task: probe + record).
2. Redis version/deploy unit on the host; auth (local-only bind vs password).
3. Does MXV need OHLCV history on chart load (backfill from FireAnt or quotes-only
   from service start)?
4. Symbol naming for the 44 codes in /api/symbols (bare `ZL` vs `mxv:ZL` vs suffixed).
5. Rate limits: does the new source share D-007's per-IP bucket or need its own?
