# 15-07 SUMMARY: sync-bybit (klines into the shared ring)

**Status: applied in code (commit 9cc1f58). Staging checkpoint not run. Plan not closed.**

## Done
- New crate `crates/sync-bybit`: kline client, close schedule, shared sink, demand reconciler, budget.
  All categories keyed by hub ticker. Writes only `bars:shared:{tf}:{instrument}`.
- `mise-tasks/sync_bybit`; `docs/bybit-sync.md` written.
- Hub history path reads the shared ring.

## Verification (measured 2026-12-02)
- `justrust test -p sync-bybit`: exit 0. Lib tests: 18 passed, 0 failed.
- Clippy (`-D warnings`, the four sync crates together): exit 0.

## Deviations
- Plan verify lines name test targets (`schedule`, `sink`, `demand`) that do not exist; the modules are covered by lib tests.
  Hub check: same command as 15-06; exit 0; Redis-backed cases re-run with `REDIS_TEST_URL=redis://127.0.0.1:16379` (dev Redis): all pass, no skips.
- Local clock measured about 58 s behind Bybit server time (dev Windows machine, 2026-12-02); see `docs/bybit-sync.md`.

## Acceptance Criteria Results

| AC | Status | Evidence |
|----|--------|----------|
| AC-1 Config | Partial | config::tests from_env, empty_symbols_refuse_start, hub_ticker_forms_are_accepted_and_the_prefix_is_stripped. The default symbols() list is not tested. |
| AC-2 Fetch once per bar close | Pass | schedule::tests m1_fetches_once_per_minute_after_the_close, d1_is_at_most_one_fetch_per_day, a_time_exactly_on_a_close_waits_for_the_next_one. |
| AC-3 Only viewed symbols are fetched | Pass (unit) | demand::tests (5 per crate): lease filter, boundary, malformed member, trim. Built per D-041. Live hub-to-sync round trip: open (DEBT-078). |
| AC-4 Shared key only | Pass | sink::tests key_is_the_shared_family_only. Live Redis inspection at staging: open. |
| AC-5 Accumulate, dedupe, cap | Pass | sink::tests only_the_new_bar_is_appended, a_repeated_fetch_adds_nothing, caps_match_the_hub_rule. |
| AC-6 Mark and index rows | Pass | rows_are_reversed_to_oldest_first_and_mark_rows_have_zero_volume. |
| AC-7 Live trade tail stays in the hub | Pass | live_forming_bar_is_never_collected_under_any_source_rules (bybit rules). |
| AC-8 Errors and budget | Pass | budget::tests weight_is_spent_per_request, a_429_halves_for_sixty_seconds, a_418_ban_stops_every_request_until_it_ends. |
| AC-9 Measured limits recorded | Open | docs/bybit-sync.md rows read 'not run' (owner staging). |
| AC-10 Hub read path | Pass (unit) | Same header fix as 15-06 AC-9 (DEBT-079). |

## Checkpoint (blocking, owner, staging): not run
- Rate used over a session, any 429 or 403; rate-limit headers are not returned on the public kline endpoint, so the
  Bybit limit is not measured. Writes only under `bars:shared:*`: not run.

## Must Not Break

- Sentence: "If a Bybit chart shows a candle that did not close, or a stale ring is presented as live, the owner stops trusting the feed."
- Kind: fresh-data. Check: `justrust test -p sync-bybit --lib`.
- Planted defect (red): `closed_only` returns every bar, so the forming bar is kept as closed. Seeded in a throwaway worktree of HEAD.
  Red file: `.paul/phases/15-mxv-smart-cache/15-07-mnb-red.txt` (exit 101: 17 passed, 1 failed (client::tests::closed_only_drops_the_forming_bar, panic at client.rs:252)).
- Green: `.paul/phases/15-mxv-smart-cache/15-07-mnb.txt` (exit 0: 18 passed).
- Deviation: the plan's planted defect was "write the forming candle as closed (named check: hub-core --test shared_cache, which does not exist)". I planted the forming-bar defect instead because it guards the
  sentence directly. The plan's hub check (`cargo test -p hub-core --test shared_cache`) names a test target that does not exist, so it was not run.
- Waiver (from plan): Bybit rate limits are covered only by the checkpoint run.

## UNIFY Status

Not UNIFIED. The loop is held at UNIFY.
- AC-3 (demand) built per D-041 (owner decision); live hub-to-sync round trip open (DEBT-078).
- Measured limits and live Redis checks wait on the owner's staging runs (DEBT-072..075).
- Not-verified ACs are listed in the table above (DEBT-077).
- Reflect: skipped at phase close (reflect: none). Judge rounds: off (judge_rounds 0).
- Skill audit: no required rows for this plan (pstack disabled; uxui not applicable to sync crates).
- Uncommitted: this SUMMARY and the mnb files (see STATE.md).
