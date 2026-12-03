# 15 CHANGES: what changed after the plans (2026-12-02 to 2026-12-03)

Recorded after the 15-01..15-09 plans. Plan status is taken from each SUMMARY. Commit hashes below were
checked against `git log`.

## Plan status (from the SUMMARY files)

- 15-01: code complete and fixture-tested; live checkpoint pending the owner's run.
- 15-02: applied except AC-2 (forming throttle); staging checkpoint not run.
- 15-03..15-08: applied in code (commit 9cc1f58); staging checkpoints not run; plans not closed.
- 15-09: summary says "applied, uncommitted" for a duplicate-read fix. Check `git status` before relying on it.

The phase is not closed. Staging checks in `15-DEPLOY-SUMMARY.md` still gate the sync services.

## Commits in this work

- 9cc1f58 `feat(15): MXV on the smart cache, closed-only shared ring, per-source syncs`. Changes
  `feeds/mxv.rs`, `bars_cache.rs`, `feeds/hub.rs`, `feeds/state.rs`, `feeds/biquote.rs` and the
  bybit/deriv sync crates. `bars_mxv` refuses timeframes MXV does not serve (daily only).
- da23e3f `feat(priority): views stamp symbols:access:{source} with unix time; sync catalog`
- 5c8f1fc `feat(ops): standard symbol layout per source`
- 995ecd2 `feat(ops): symbols-seed adds binance and creates missing poll caps`
- 5f164db `feat(ops): symbols-refresh keeps bybit, fireant and deriv lists current`
- 592f226 `fix(ops): symbols-meta deletes meta and group keys for symbols the list dropped`
- 74c3554 `chore(ops): drop symbols:mxv; the seed no longer writes the MXV chain list`
- a6e746f `chore(ops): seed cap loop and usage no longer mention mxv`
- 72c3d54 `chore(biquote): sync-biquote 0.2.1 (access-ranked catalog) and host pin`
- cb6db64 `feat(dnse): sync-dnse 0.2.1 ranks symbols by access`
- 0d7be68 `feat(sync): binance, bybit and deriv rank symbols by access; sync 0.2.0 and host pins`
- e2a74d3 `feat(dnse): hub bars route for DNSE reads the shared ring (no upstream)`
- 63c2c07 `feat(dnse): symbols listing carries the synced DNSE set; hub page labels DNS`
- 0fc9b7e `fix(dnse): chart picker gives DNSE entries their ticker and group`
- ff77824 `feat(dnse): the search bar's instrument list carries the synced DNSE set`
- 8c4dcdd `chore(hub): pin vtv 0.3.17 on host`; 8dccc42 `chore(hub): pin vtv 0.3.18 on host`

## What changed, by area

**MXV (phase goal)**
- `bars_mxv` returns 502 for timeframes MXV does not serve (daily only), before any read.
- Shared ring and closed-only write rules are in 9cc1f58 (`bars_cache.rs`, `feeds/mxv.rs`).
- Not re-verified in this pass. Plan AC results are in each SUMMARY.

**Symbol catalog in Redis (all sources)**
- Standard layout per source: `symbols:{src}` (SET), `symbols:limit:{src}` (poll cap, live in Redis),
  `symbols:meta:{src}:{SYM}` (HASH), `symbols:group:{src}:{EXCH}:{KIND}` (SET).
- `symbols:mxv` removed. `symbols:fireant` holds the FireAnt list (3800 at last load).
- Caps: biquote 100, binance 9, bybit 100, deriv 43, dnse 100, fireant 0 (no sync service).

**Access ranking**
- Hub stamps `symbols:access:{src}` with the unix time of each view (da23e3f).
- Catalogs rank by access, most recent first, then name order: biquote, dnse, binance, bybit, deriv.
- Each catalog has unit tests. Live effect is small: few symbols are stamped so far.

**DNSE**
- `GET /api/bars?source=dnse` reads only the shared ring. Unknown symbol 404; no ring 404.
- `/api/symbols` and `/api/instruments` (search bar) carry the synced DNSE set.
- Chart picker gives DNSE entries a ticker and group. Page label `DNS`.
- Not built: a live DNSE stream, and a browser check of the page.

**Deploys (host 14.225.216.12)**
- vtv hub: 0.3.16 (access stamp, da23e3f), 0.3.17 (DNSE route and listing), 0.3.18 (DNSE in search,
  ff77824). The first 0.3.16 switch had about a minute of outage (wrong binary name), then rolled
  back and fixed.
- sync-biquote 0.2.1, sync-dnse 0.2.1, sync-binance 0.2.0, sync-bybit 0.2.0, sync-deriv 0.2.0 are
  installed and running on the host. Binance, bybit and deriv were started in this session.
- `~/.config/vtv/sync-dnse.env` holds `SYNC_DNSE_ACCOUNTS` and `REDIS_URL` only, mode 600.
- `/etc/vtv/env`: stray backtick removed from `HUB_SYMBOL_MAP` (line 26); value double-quoted with
  `$` escaped. Mode 600. Backups `/etc/vtv/env.bak-*` remain on the host.

**Backfill (biquote, manual)**
- Top 4 access-stamped symbols, 7 timeframes. `XAUUSD` gained bars on M5, H4 and D1; M15, M30 and
  H1 came back shorter than the existing rings and were restored. `LABCORP`, `ZTOEXPRESS` and `JB`
  returned no upstream bars. No backup keys left behind.

## Verification (measured in this work)
- hub-core: 291 tests pass against dev Redis (after the DNSE changes).
- sync-dnse: 36 tests pass. binance, bybit, deriv: 95 tests pass together.
- Live: hub health 200; biquote, dnse, binance, bybit, deriv running with catalog counts logged.
- DNSE M1 rings were still empty at last check (before the trading session).

## Open
- Phase 15 plans are applied in code but not closed; staging checkpoints not run.
- 15-09: confirm the duplicate-read fix is committed.
- DNSE live stream and browser check of the DNSE charts.
- DNSE M1 bars: confirm once the session opens.
- Access stamps cover few symbols; ranking changes polling only as views accumulate.
- Biquote duplicate "catalog now" log line: not reproduced; cause not confirmed.
- `/etc/vtv/env` backups still on the host; delete after review.
