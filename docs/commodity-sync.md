# sync-commodity: the MXV price sync service

A background Rust binary that polls FireAnt's documented REST API
(`https://api.fireant.vn`) for the 29 base MXV commodity chains and writes all **57
tradable MXV codes** into Redis under the pinned mapping. The hub (source `mxv`) reads
only Redis — it never calls FireAnt.

## The mapping (29 chains, 57 codes)

The owner's MXV table reads "44 codes gathered into 29 chains". Its per-row count covers
the "attached codes" cell as written; for the 16 single-code chains that cell names the
base code itself. Distinct alias codes = **28**, so the tradable set is **29 + 28 = 57**.
Only the 29 base chains are polled; the 28 aliases (micro/mini/nano contracts sharing
the base price) resolve to their base chain's stream. The table is pinned in
`crates/sync-commodity/src/mapping.rs` (`CHAIN_TABLE`); `tests/mapping.rs` asserts every
code resolves and the sets match.

## Redis key contract (what the hub reads)

| Key | Type | Value |
|-----|------|-------|
| `mxv:bars:{code}` | LIST | JSON candles `{ts,o,h,l,c,v}` (ts = Unix seconds, UTC midnight of the bar date), RPUSH order oldest→newest, capped at 500 |
| `mxv:quote:{code}` | STRING | JSON `{last, ts}` — last close + its timestamp |
| `mxv:meta:{code}` | STRING | JSON `{base_chain, contract_code, exchange, synced_at}` — an alias's `base_chain` names its stream source |

Every code (base or alias) gets all three keys. A failed sync cycle never touches
existing keys.

## Environment variables

| Var | Meaning |
|-----|---------|
| `SYNC_FIREANT_ACCOUNTS` | **Secret.** `"user1:pass1\|user2:pass2"`. Multiple accounts round-robin across chains (chain i → account `i mod n`); a failed login drops that account for the cycle. Never logged. |
| `POLL_INTERVAL_SECS` | Seconds between cycles (default 10) |
| `REDIS_URL` | e.g. `redis://127.0.0.1:6379` (default loopback) |
| `RUSTRAK_DSN_SYNC_COMMODITY` | The service's Rustrak project DSN (error-only reporting) |
| `RUSTRAK_ENVIRONMENT` | Environment name (default `local`) |

Locally they live in `.env` (git-ignored); on the host, in `/etc/vtv/env`.

## FireAnt endpoints used

- `POST /authentication/login` `{email, password, rememberMe}` → `{accessToken, refreshToken}`
- `POST /authentication/refresh-token` `{refreshToken}` → rotated pair (a 401 mid-poll
  refreshes once and retries once)
- `GET /symbols/{code}/historical-quotes?startDate&endDate` → OHLC rows
  (`priceOpen/High/Low/Close`, `totalVolume`, RFC 3339 `date`)

No trading/order endpoints are ever called. Intraday/streaming quotes remain an open
question (DISCOVERY.md); today the service serves daily bars + the last close as quote.

## Run

Dev box: `justrust run -p sync-commodity` with the env vars in `.env`.
Host: a mise-managed unit (plan 11-03) next to the hub's Redis on 14.225.216.12.

## Error reporting

Errors go to the `vtradingview:sync-commodity` Rustrak project (error-only; a failed
cycle logs the verbatim cause + the failing chain/account index — never credentials —
and leaves Redis untouched). The `before_send` scrubber masks every
`SYNC_FIREANT_ACCOUNTS` part out of any event text.
