# Hub symbol catalog

The hub-server owns every source's symbol list (16-01, owner direction 2026-12-04: "all source
should get data from hub"). One background collector writes the `symbols:*` keys the hub's own
readers serve: `/api/symbols`, `/api/instruments`, the search bar's relation and the syncs'
poll catalogs.

The retired bash collectors (`mise-tasks/symbols-{loop,seed,refresh,meta}`) wrote the same layout;
the collector replaced them. There is no separate symbols child in the serve group: `serve` starts
redis and the hub only.

## Cadence and boot

- First pass immediately after boot, then every `SYMBOLS_INTERVAL` seconds (default 3600).
  `SYMBOLS_INTERVAL` is the same variable the search bar's relation rebuild reads.
- The loop is spawned, never awaited: boot completes and `/api/symbols` answers while the first
  pass runs (possibly with the previous sets or empty lists).
- Sources run one at a time; one source's failure logs
  `symbol_catalog: {src} refresh failed: {cause}` and never stops the others.

## Per-source fetch

| Source  | Where the list comes from |
|---------|---------------------------|
| biquote | bundled `crates/hub-core/src/feeds/biquote_catalog.json` (pinned 2026-12-01) |
| binance | the hub's pinned `BINANCE_CRYPTO` tickers (`sources::binance`) |
| bybit   | Bybit REST `instruments-info` through `sources::bybit_symbols` (linear, spot, inverse; `Trading` only) |
| deriv   | Deriv WS `active_symbols brief` through `sources::deriv_symbols` (forex, commodities, crypto, indices) |
| dnse    | bundled `crates/hub-core/src/feeds/dnse_catalog.json` (curated; see below) |
| fireant | FireAnt login + `/instruments` through `sync-fireant`'s client, first account of `SYNC_FIREANT_ACCOUNTS` |

FireAnt without `SYNC_FIREANT_ACCOUNTS` is skipped with one warn line, not an error. The variable
is the same one sync-fireant/sync-commodity read; keep one value.

## Redis keys

| Key | Type | Written by |
|-----|------|-----------|
| `symbols:{src}` | SET | the collector: staging `symbols:{src}:staging`, batched `SADD` (500), `RENAME` over the live set |
| `symbols:{src}:updated_at` | string (unix seconds) | after each successful set write |
| `symbols:meta:{src}:{SYM}` | HASH `exchange`, `kind` | the collector; the key is the member verbatim |
| `symbols:group:{src}:{EXCH}:{KIND}` | SET | the collector; staging + `RENAME` per group |
| `symbols:limit:{src}` | string | created at `0` only when missing (`SETNX`); never overwritten |

The collector also deletes what the list dropped: a meta hash or group set from the previous pass
that the new list no longer produces (`SCAN` the prefix, `DEL` the difference), the rule the
retired script applied.

Exchange is upper-cased and kind lower-cased, as the retired script normalized them. Members keep
their own case: Deriv tickers are lower-case (`frxXAUUSD`), and the reader looks up
`symbols:meta:{src}:{member}` verbatim.

## Safe-write rule

A write builds a staging key and `RENAME`s it over the live set, so a reader sees the old set or
the new one, never a partial one. An empty fetch is refused: the previous set stays and a warning
names the source. This is not negotiable: a cleared `symbols:{src}` removes a broker from the
search bar and 404s every bars request for its symbols.

## DNSE: the bundled list

DNSE's OpenAPI has no documented instrument-list route (probes 2026-12-04: `/openapi.json` 404,
`/instruments` 401 unauthenticated and not in sync-dnse's documented surface). The owner chose a
bundled static list (option-b): `feeds/dnse_catalog.json`, seeded from the 2,133-name catalog and
curated to stocks only.

- Covered warrants and bonds are dropped: a symbol 8+ characters long whose last 4+ characters
  are digits (`ASSC12601`, `BAB124016`). That removes 585 rows; 1,548 remain.
- DNSE's board codes are mapped to the exchange names FireAnt already uses for the same stocks:
  `STO` -> `HSX`, `STX` -> `HNX`, `UPX` -> `UPCOM`. Without the mapping a stock listed by both
  brokers would show two exchange chips for one exchange.
- DNSE's index codes (`VNINDEX`, `VN30`, `HNX`, `UPCOM`, `HNX30`, `VNXALLSHARE`) stay: they chart.
- Staleness is accepted: a new listing needs a release. Upgrade path: a signed `/instruments`
  fetcher (the signing module in sync-dnse is reusable).

## What the collector does not do

- Bars. The `bars:*` / `bars:shared:*` rings are the syncs' and the hub's bar cache (15-17/15-18).
- Demand. `demand:shared` and `symbols:access:{src}` are written when a user views a chart.
- Symbol filtering at request time. That is 16-02's catalog gate, not this writer.
- The bridge (MT5) symbol list: cached per bridge at each Test, merged per session owner.

## Bybit members are bare

The hub's catalog namespace is `BYBIT_...`, but the set members are the bare wire tickers
(`BTCUSDT`, `S_BTCUSDT`, `I_BTCUSD`) the retired script wrote. `symbols:access:bybit` is keyed
bare (the hub strips the prefix when it stamps a view), and sync-bybit ranks set members against
those scores, so a prefixed member would never match its view score. `build_relation` puts the
prefix back when it builds the search bar payload.

## Verifying a deploy

```sh
redis-cli SCARD symbols:dnse                 # 1548 on the curated list
redis-cli GET symbols:dnse:updated_at        # a recent unix second
redis-cli HGET symbols:meta:dnse:FPT exchange  # HSX
redis-cli MGET symbols:limit:dnse            # the live cap, unchanged by the collector
```

The live evidence for the switch is `.paul/phases/16-hub-symbol-catalog/16-01-live-check.txt`.
