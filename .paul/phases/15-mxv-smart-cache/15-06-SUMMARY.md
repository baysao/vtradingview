# 15-06 SUMMARY: sync-binance (klines into the shared ring)

**Status: applied in code (commit 9cc1f58). Staging checkpoint not run. Plan not closed.**

## Done
- New crate `crates/sync-binance`: klines client, close schedule, shared sink, demand reconciler, weight budget.
  Writes only `bars:shared:{tf}:{instrument}`.
- Budget: weight-based token bucket (5 weight/s, burst 10). One klines call with limit 2 costs 2 weight (measured
  live). 429 halves the rate for 60 s; 418 stops until Retry-After.
- `mise-tasks/sync_binance`; `docs/binance-sync.md` written.
- Hub history path reads the shared ring.

## Verification (measured 2026-12-02)
- `justrust test -p sync-binance`: exit 0. Lib tests: 18 passed, 0 failed.
- Clippy (`-D warnings`, the four sync crates together): exit 0.

## Deviations
- Plan verify lines `--test schedule --test sink --test demand` and `hub-core --test shared_cache` name test
  targets that do not exist. The sync modules are covered by lib tests. The hub check was run as
  `justrust test -p hub-core --features test-idp --test contract --test biquote_routes --test redis_bars --test redis_bars_routes --test mxv_routes`:
  exit 0. Results: contract 3, biquote_routes ok, mxv_routes 6, redis_bars 9, redis_bars_routes 2.
  Redis-backed cases re-run with `REDIS_TEST_URL=redis://127.0.0.1:16379` (dev Redis): all pass, no skips. sync-fireant poller 4 passed.

## Acceptance Criteria Results

| AC | Status | Evidence |
|----|--------|----------|
| AC-1 Config | Pass | config::tests from_env, empty_symbols_mean_the_hub_crypto_list, a_bad_tf_is_named_by_position. |
| AC-2 Fetch once per bar close | Pass | schedule::tests m1_fetches_once_per_minute_after_the_close, d1_is_at_most_one_fetch_per_day, a_time_exactly_on_a_close_waits_for_the_next_one. |
| AC-3 Only viewed symbols are fetched | Pass (unit) | demand::tests (5 per crate): lease filter, boundary, malformed member, trim. Built per D-041. Live hub-to-sync round trip: open (DEBT-078). |
| AC-4 Shared key only | Pass | sink::tests key_is_the_shared_family_only. Live Redis inspection at staging: open. |
| AC-5 Accumulate, dedupe, cap | Pass | sink::tests only_the_new_bar_is_appended, a_repeated_fetch_adds_nothing, caps_match_the_hub_rule. |
| AC-6 Live forming bar stays in the hub | Pass | live_forming_bar_is_never_collected_under_any_source_rules; rollover_collects_only_the_closed_bar_when_enabled. |
| AC-7 Weight budget and errors | Pass | budget::tests weight_is_spent_per_request, a_429_halves_for_sixty_seconds, a_418_ban_stops_every_request_until_it_ends. |
| AC-8 Measured limits recorded | Open | docs/binance-sync.md rows read 'not run' (owner staging). |
| AC-9 Hub read path | Pass (unit) | Stale fallback carries x-bars-age-s (DEBT-079: stale_non_mxv_carries_age_header). Live upstream-failure route not driven by a test. |

## Checkpoint (blocking, owner, staging): not run
- Writes only under `bars:shared:*`; klines requests per minute per chart; forming candle moves with trades and
  closes only at rollover. All rows in `docs/binance-sync.md` read "not run".

## Must Not Break

- Sentence: "If a Binance chart shows a candle that did not close, or a stale ring is presented as live, the owner stops trusting the feed."
- Kind: fresh-data. Check: `justrust test -p sync-binance --lib`.
- Planted defect (red): `closed_only` returns every bar, so the forming bar is kept as closed. Seeded in a throwaway worktree of HEAD.
  Red file: `.paul/phases/15-mxv-smart-cache/15-06-mnb-red.txt` (exit 101: 17 passed, 1 failed (client::tests::closed_only_never_keeps_the_forming_row, panic at client.rs:192)).
- Green: `.paul/phases/15-mxv-smart-cache/15-06-mnb.txt` (exit 0: 18 passed).
- Deviation: the plan's planted defect was "write the forming candle as closed (named check: hub-core --test shared_cache, which does not exist)". I planted the forming-bar defect instead because it guards the
  sentence directly. The plan's hub check (`cargo test -p hub-core --test shared_cache`) names a test target that does not exist, so it was not run.
- Waiver (from plan): Binance rate limits are covered only by the checkpoint run.

## UNIFY Status

Not UNIFIED. The loop is held at UNIFY.
- AC-3 (demand) built per D-041 (owner decision); live hub-to-sync round trip open (DEBT-078).
- Measured limits and live Redis checks wait on the owner's staging runs (DEBT-072..075).
- Not-verified ACs are listed in the table above (DEBT-077).
- Reflect: skipped at phase close (reflect: none). Judge rounds: off (judge_rounds 0).
- Skill audit: no required rows for this plan (pstack disabled; uxui not applicable to sync crates).
- Uncommitted: this SUMMARY and the mnb files (see STATE.md).
