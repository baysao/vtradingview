---
phase: 15-mxv-smart-cache
plan: 18
status: unified 2026-12-04 (deployed 0.3.38 on Redis 8.12.0)
date: 2026-12-03
type: Summary
about: "vtradingview"
---

# 15-18 SUMMARY: sorted-set bar store with a fresh marker

## What changed (8c20679, deployed as 0.3.38)
- `market/bar_cache.rs` rewritten: `bars:shared:{tf}:{sym}` ZSET (member `time,o,h,l,c,v`, score = time),
  `bars:fresh:{tf}:{sym}` marker EX = tf, `bars:span:{tf}:{sym}` HASH `lo`; set and span idle-expire after
  7 days. One Lua merge (modes full, since, page, stream): remove by time range, ZADD in chunks of 500, trim to
  CAP 20,000 and raise `lo`, EXPIRE, marker on head merges. `BarCache::head` (marker hit, else one fetch per key
  since the newest stored bar, or the full window when empty or over 1,000 bars behind) and `BarCache::page`
  (served inside the contiguous run, else fetched and merged when it reaches the run).
- `market/origin.rs`: `OriginRequest.since`; `bars_since`, `want`. Count-based origins (deriv, bybit,
  binance, biquote) ask for the bars since; dnse and fireant/mxv use it as the start.
- `routes/market.rs`: head and `to` both through BarCache; biquote `to` is answered from the set only.
- Streams on the same store (owner, 2026-12-03, "Move streams too"): `RedisBars::record_shared` merges in
  stream mode, `read_shared` reads the set (closed bars only, same Fresh/Stale rule); `feeds/mxv.rs` reads
  the set. Callers in feeds/hub.rs, routes/ws.rs, feeds/biquote.rs unchanged.

## Task results
| Task | Status | Evidence |
|------|--------|----------|
| 1 since in origins | DONE | lib tests bars_since, want |
| 2 store and script | DONE | lib tests keys, member round trip, normalize |
| 3 route | DONE | AC-2, AC-6 |
| 4 tests | DONE | tests/bar_cache.rs 13 cases; biquote_routes, dnse_bars moved to the new keys |
| 5 mnb, clippy, build | DONE | 15-18-mnb-red.txt (both plants exit 101), 15-18-mnb.txt (13 pass), clippy ok, justrust zigbuild ok |
| 6 deploy, AC-11 | DONE | 15-18-live.txt; Redis upgraded to mise 8.12.0 on the owner's call |

## Acceptance criteria
| AC | Result | Evidence |
|----|--------|----------|
| AC-1 structure, TTLs | PASS | ac1 (zset, scores, marker (55,60], idle TTLs), marker TTL per tf for all 7 |
| AC-2 hit | PASS | ac2 (1 origin call for 3 loads, ascending, limit tail) |
| AC-3 incremental | PASS | ac3 (since = newest stored, one member at that time, forming bar replaced, older kept) |
| AC-4 single flight | PASS | ac4 (20 concurrent, 1 call) |
| AC-5 hole | PASS | ac5 gap test (since None, only the new run, lo reset) |
| AC-6 zoom-out | PASS | ac6 (a) to (d) and bridge |
| AC-7 failure | PASS | ac7 (502 verbatim, members unchanged, no marker); biquote_routes upstream_failure |
| AC-8 cap | PASS | ac8 (cap 5 keeps newest, lo raised; stream write keeps one member per time) |
| AC-9 sharing | PASS | ac9 |
| AC-10 gates | PASS | hub-core 313 pass with test-idp on scratch Redis; clippy -D warnings clean |
| AC-11 live | PASS | hit, one-merge refresh, page from the set, clean journal (15-18-live.txt) |

## Deviations
- Scope grew at APPLY (owner choice): the plan's premise "nothing reads bars:shared" was wrong. The hub's own
  stream paths wrote and read those lists (bars:shared:M15:XAUUSD written 5 s before the check). Streams moved
  onto the set instead of deleting live data.
- The `start` span flag was dropped: a short origin page cannot tell "no older history" from "window too
  small". Cost: a zoom-out past the true start refetches; never wrong bars.
- A page merges when its newest bar is at most one bar before `lo` (the client asks `to` = its oldest bar).
- Plain EVAL instead of redis::Script (that type needs the crate's `script` feature and a new dependency).
- The script deletes a legacy LIST found under the bar name (D-054) instead of failing; the deploy cleanup still runs.

## Issues found
- Behaviour: the shared series is now last-writer-wins per bar time (was first-writer-wins in the LIST ring).
- One parallel-run flake fixed: two tests in one binary both cleared XAUUSD.

## Debt
- Done: DEBT-102 (deployed 0.3.38, AC-11 passed), DEBT-096, DEBT-101.
- Waiting: DEBT-097 (stale review, A2 kept), DEBT-098, DEBT-099 (fireant and dnse symbol sets empty), DEBT-100 (mxv D1 empty).
- DEBT-084 (mixed D1 anchors) is more likely now that pages merge; named at approval, not fixed.

## Must Not Break
| Sentence | Level | Red run | Green run |
|---|---|---|---|
| An incremental update must not duplicate or lose a bar | bounded | 15-18-mnb-red.txt: both plants exit 101 | 15-18-mnb.txt; UNIFY rerun 15-18-mnb-unify.raw: 13 passed, 0 failed |

## Unify
- Skill audit: SPECIAL-FLOWS rows are all UI (design and frontend); no task built or changed a page, so every row is n/a.
- Deviation found live: the host ran apt Redis 6.0.16, not the 8.12.0 pin; owner moved Redis to mise 8.12.0 and chose an empty start (15-18-live.txt).

## Reflect and RSI

- reflect: skipped (reflect: none)
- instruction edits proposed: none
- rsi: skipped (reflect: none)
