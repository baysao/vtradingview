# 15-12 judge round: triage of the independent review (2026-12-03)

Reviewer: independent subagent on a different model, read-only, reviewed the 15-12 diff (bb00dde..a15608c).
Each finding was checked against the code before triage. Verdicts: CONFIRMED (read the path), PLAUSIBLE (path read, runtime not seen).

| # | Finding | Verdict | Action |
|---|---|---|---|
| 1 | Warm key: source switch drew the old source's prices; B's bars were fetched and discarded | CONFIRMED | Fixed: `LabFeed.share()` merges B into the shared series before `setMarket`. Browser: warm FireAnt switch drew 47.88 (= 45.6 x 1.05), the FireAnt test scale |
| 2 | Gap fill got the same stale series from cache, so the hole stayed | CONFIRMED | Fixed: cache served only while the newest bar is within two bar periods (`fresh()`). Code path read; gap case not run in browser |
| 3 | Quick switches had no ordering; a late answer could win | CONFIRMED | Fixed: `switchSeq` token; stale answers return without touching chart or feed. Race not run in browser |
| 4 | Late background refresh from an old source overwrote the newer source's shared bars | CONFIRMED | Fixed: refresh merges with the source asked last winning shared times (`sharedWinner`). Code path read only |
| 5 | Failure path: hub cover never cleared (hub clears only on `loaded`), and the hub kept the failed symbol | CONFIRMED | Fixed: failure posts `loaded` for the pending symbol and a `market` back to the previous symbol. Browser: failed FireAnt kept DNSE 45.6 and feed dnse. Hub cover not seen (page not framed). Same-symbol broker mismatch remains: DEBT-085 |
| 6 | Shared series can hold two candles per period if sources anchor times differently (D1/H4) | PLAUSIBLE | Deferred: DEBT-084. Owner decision whether to share across sources at all |
| 7 | Timeframe flip echoes `market` events to the hub, so the hub saves twice | PLAUSIBLE | Deferred: DEBT-086 |
| 8 | `barsCache` never evicts | CONFIRMED | Fixed: at most 60 keys, each at most the newest 10,000 bars (LRU by write) |
| 9 | If `setMarket` throws after the feed commits, the feed points at a source the chart does not show | PLAUSIBLE | Fixed: the catch restores `LabURLSource` to the previous source |
| 10 | No `source` in a message applied the previous symbol's source to a new symbol | CONFIRMED (latent: hub always sends `broker`) | Fixed: a new symbol takes the list's source |
| 11 | Network work doubles on a switch | CONFIRMED | Deferred: DEBT-086 (performance; not a correctness issue) |
| 12 | Order-flow feeds unchanged | verified | None |
| 13 | Time units consistent | verified | None |

Must-not-break after the fixes: guard line count 1 (green), 0 with the guard removed (red). See 15-12-mnb.txt and 15-12-mnb-red.txt.
