---
phase: 11-mxv-commodity-feed
topic: MXV price ingestion — upstream API vs scraping vs firecrawl
depth: standard
confidence: MEDIUM-HIGH
created: 2026-11-30
---

# Discovery: MXV price ingestion path for sync_commodity

**Recommendation:** Use FireAnt's **documented REST API** at `https://api.fireant.vn` with
email/password login (`POST /authentication/login`) + programmatic token refresh — no
HTML scraping, no firecrawl, no websocket needed for v1.

**Confidence:** MEDIUM-HIGH — the full API spec was fetched live from api.fireant.vn
(ReDoc, "FireAnt RESTFUL API v1"), and restv2 was measured 401-anonymous on a real MXV
code. Unverified: whether MXV symbols have intraday quote endpoints beyond daily
historical quotes, and whether commodity data needs a paid membership tier.

## Objective

- Where does sync_commodity get MXV prices? (authenticated JSON API vs scraping)
- Is there OHLC data for charting, or only quotes?
- How is auth handled — a scrapable session, an API key, or a documented login?

## Scope

**Include:** FireAnt REST surface for MXV/commodity market data, auth mechanics, OHLC
availability, host impact (firecrawl rejected).
**Exclude:** trading/order endpoints (MXV orders, positions — never called by a price
sync service); the hub-side Redis/hub integration (CONTEXT.md territory).

## Findings

### Option A: Documented REST API (api.fireant.vn) — RECOMMENDED

**Source:** https://api.fireant.vn (fetched live 2026-11-30; ReDoc spec "FireAnt RESTFUL API v1"; server URL https://api.fireant.vn)

**Key measured endpoints:**
- `POST /authentication/login` {email, password, rememberMe} → bearer token
- `POST /authentication/refresh-token` {refreshToken} → {accessToken, refreshToken} —
  **programmatic renewal exists**, no per-session browser capture needed
- OAuth2 implicit flow at `accounts.fireant.vn/connect/authorize` with scope
  **`commodities-read`** ("Đọc dữ liệu hàng hóa phái sinh") — the commodity scope is a
  first-class citizen of their auth model
- `GET /symbols/{symbol}/historical-quotes?startDate&endDate` → **full OHLC**:
  {date, priceHigh, priceLow, priceOpen, priceAverage, priceClose, priceBasic, totalVolume, ...}
- `GET /symbols/commodities/{category}` (Metals, Energies, Grains, Softs) → commodity
  contract catalog {symbol, exchange, commoditySymbol, month, year, tickSize, ...}
- `GET /symbols/{symbol}/commodity-contract` → per-contract detail
- `GET /mxv/market/commodities`, `GET /mxv/market/contracts` → the MXV market catalog
- Companion gate `restv2.fireant.vn` is live but anonymous-401 ("Authorization has been
  denied") — same auth fence, real MXV code (`/symbols/ZL`) resolves

**Pros:** documented, stable shapes; login + refresh = no brittle browser-session token;
OHLC already exists (no quote-synthesis needed for daily bars); commodity endpoints are
first-class.
**Cons:** commodity realtime quotes not confirmed in the spec read; membership tier for
commodity data unknown; ToS of programmatic API use unconfirmed.

**For our use case:** direct fit. The owner's FireAnt account credentials go into an env
var on the host (`FIREANT_EMAIL`/`FIREANT_PASSWORD` or a pre-obtained accessToken+refreshToken
pair), the service logs in, refreshes, and polls the documented endpoints.

### Option B: Scraping the dashboard XHR (restv2) — DROPPED

**Source:** measured 2026-11-30 (curl probes; restv2 401 anonymous, dashboard endpoints token-gated)

**Pros:** same data under the hood.
**Cons:** undocumented shapes, brittle, token churn per login, no refresh mechanism,
equivalent to Option A's data with none of its contract.

**For our use case:** strictly dominated by Option A now that the documented API is live.

### Option C: firecrawl self-hosting — REJECTED BY OWNER

**Source:** owner instruction 2026-11-30 ("forget about firecrawl")

**Cons:** crawls HTML, our upstream is an authenticated JSON API; would add Node + Docker
+ its own Redis to a host that runs mise units only.

**For our use case:** no fit; dropped from consideration.

### Note: a WebSocket exists but is undocumented

The spec text references WebSocket events twice (physical-delivery notifications
"deliveryStatus", "warehouseReceiptStatus") but documents no quote-stream WS endpoint.
Search found no public realtime-quote WS docs; realtime streaming appears
membership-gated. v1 therefore polls REST (1–10 s cadence per CONTEXT.md assumption).

## Comparison

| Criteria | A: REST API | B: XHR scrape | C: firecrawl |
|----------|-------------|---------------|--------------|
| Auth mechanism | documented login + refresh | session token scrape | n/a |
| OHLC data | yes (historical-quotes) | unknown | n/a |
| Contract catalog | yes (/mxv/market/*) | unknown | n/a |
| Stability | documented contract | brittle | heavy infra |
| Host cost | one Rust crate | one Rust crate | Node+Docker+Redis |

## Recommendation

**Choose: Option A** — sync_commodity speaks the documented api.fireant.vn REST contract:
login → token refresh loop → poll `/symbols/{symbol}/historical-quotes` for the 29 base
chains (+ catalog endpoints to enumerate contract months), write to Redis, alias the 15
micro/mini codes to their base stream.

**Caveats:**
- Realtime/intraday MXV quotes unconfirmed — v1 may be daily bars + polling last price;
  bar synthesis from ticks is the fallback (CONTEXT.md AC).
- Membership tier: commodity realtime data may require a paid FireAnt plan; the owner's
  account decides.
- restv2 vs api.fireant.vn host: the spec names api.fireant.vn as the server URL; restv2
  is the companion gate. Plan picks **api.fireant.vn** first, falls back to restv2 with
  the same bearer if a route is missing there.

## Open Questions

- Does the owner's FireAnt account have commodity-data access (membership)? — Impact: high
- Intraday quotes endpoint for MXV (beyond daily historical)? — Impact: medium
- Rate limits on api.fireant.vn (undocumented)? — Impact: low (44 symbols, few-second cadence is small)

## Quality Report

**Sources consulted:**
- https://api.fireant.vn (live fetch 2026-11-30, full ReDoc spec)
- https://restv2.fireant.vn/symbols/ZL (live probe, 401 anonymous)
- https://docs.fireant.vn (dead — Cloudflare CNAME 1014)
- Web search 2026-11-30 (api.fireant.vn portal, membership plans page, vn-stock-api-mcp)

**Verification:**
- Auth-required: measured (401 anonymous on restv2, spec shows login/refresh endpoints)
- OHLC availability: verified against the spec's historical-quotes response schema
- MXV contract catalog: verified (mxv/market/commodities, mxv/market/contracts, symbols/commodities/{category})

**Assumptions (not verified):**
- api.fireant.vn accepts the same bearer as restv2 for the shared routes
- MXV symbols are queryable via the same /symbols/{symbol} family
- No CAPTCHA/2FA on programmatic login

---
*Discovery completed: 2026-11-30*
*Confidence: MEDIUM-HIGH*
*Ready for: /paul:plan 11*
