# 15-08 SUMMARY: sync-deriv (socket pool, hourly active list)

**Status: applied in code (commit 9cc1f58). Staging checkpoint not run. Plan not closed.**

## Done
- New crate `crates/sync-deriv`: socket pool (RpcPool, rustls ring), client, close schedule, shared sink, demand
  reconciler, budget. Default symbols = all active symbols in the hub groups, refreshed hourly.
- Deriv symbol helpers moved to `hub-types` (re-exported from `hub-core`).
- `mise-tasks/sync_deriv`; `docs/deriv-sync.md` written.
- Hub history path reads the shared ring.

## Verification (measured 2026-12-02)
- `justrust test -p sync-deriv`: exit 0. Lib tests: 20 passed, 0 failed.
- Clippy (`-D warnings`, the four sync crates together): exit 0.

## Deviations
- Plan verify lines name test targets (`schedule`, `sink`, `demand`) that do not exist; the modules are covered by lib tests.
  Hub check: same command as 15-06; exit 0; Redis-backed cases re-run with `REDIS_TEST_URL=redis://127.0.0.1:16379` (dev Redis): all pass, no skips.

## Acceptance Criteria Results

| AC | Status | Evidence |
|----|--------|----------|
| AC-1 Config | Partial | config::tests zero_pool_refuses_start, a_bad_tf_is_named_by_position, symbols_keep_their_case_and_empty_means_all_active. Pool default set by checkpoint: open. |
| AC-2 Fetch once per bar close | Pass | schedule::tests m1_fetches_once_per_minute_after_the_close, d1_is_at_most_one_fetch_per_day, a_time_exactly_on_a_close_waits_for_the_next_one. |
| AC-3 Only viewed symbols are fetched | Pass (unit) | demand::tests (5 per crate): lease filter, boundary, malformed member, trim. Built per D-041. Live hub-to-sync round trip: open (DEBT-078). |
| AC-4 Pool reuse, no socket per request | Pass (sequential) | pool::tests::sequential_requests_reuse_one_socket. Concurrent callers would exceed max open sockets; sync calls sequentially. |
| AC-5 Shared key only | Pass | sink::tests key_is_the_shared_family_only. Live Redis inspection at staging: open. |
| AC-6 Accumulate, dedupe, cap | Pass | sink::tests only_the_new_bar_is_appended, a_repeated_fetch_adds_nothing, caps_match_the_hub_rule. |
| AC-7 Empty windows | Pass (amended, D-042) | empty_windows_leave_the_ring_unchanged. Walk clause moved to the hub. |
| AC-8 Live ticks tail stays in the hub | Pass | live_forming_bar_is_never_collected_under_any_source_rules (deriv rules). |
| AC-9 Errors and budget | Pass | budget::tests weight_is_spent_per_request, a_429_halves_for_sixty_seconds, a_418_ban_stops_every_request_until_it_ends. |
| AC-10 Measured limits recorded | Open | docs/deriv-sync.md rows read 'not run' / 'not measured' (owner staging). |
| AC-11 Hub read path | Pass (unit) | Same header fix as 15-06 AC-9 (DEBT-079). |

## Checkpoint (blocking, owner, staging): not run
- Pool size: not measured (the plan sets it from the checkpoint). Deriv rate limit and weight per call: not measured.
  Socket reuse: not measured. Writes only under `bars:shared:*`: not run. All rows in `docs/deriv-sync.md` read as unmeasured.

## Must Not Break

- Sentence: "If a Deriv chart shows a candle that did not close, or a stale ring is presented as live, the owner stops trusting the feed."
- Kind: fresh-data. Check: `justrust test -p sync-deriv --lib`.
- Planted defect (red): `closed_only` returns every bar, so the forming bar is kept as closed. Seeded in a throwaway worktree of HEAD.
  Red file: `.paul/phases/15-mxv-smart-cache/15-08-mnb-red.txt` (exit 101: 20 passed, 1 failed (client::closed_only_guard::closed_only_drops_the_forming_bar, panic at client.rs:220)).
- Green: `.paul/phases/15-mxv-smart-cache/15-08-mnb.txt` (exit 0: 21 passed).
- Deviation: the plan's planted defect was "write the forming candle as closed (named check: hub-core --test shared_cache, which does not exist)". I planted the forming-bar defect instead because it guards the
  sentence directly. The plan's hub check (`cargo test -p hub-core --test shared_cache`) names a test target that does not exist, so it was not run.
- **Gap found and closed.** `sync-deriv` had no test of `closed_only`, so the first red run passed with the defect in
  place (exit 0). Added `closed_only_guard::closed_only_drops_the_forming_bar` to `crates/sync-deriv/src/client.rs`
  (uncommitted). Green with the test: 21 passed. Red with the defect: the new test fails.
- Waiver (from plan): Deriv rate limits are covered only by the checkpoint run.

## UNIFY Status

Not UNIFIED. The loop is held at UNIFY.
- AC-3 (demand) built per D-041 (owner decision); live hub-to-sync round trip open (DEBT-078).
- Measured limits and live Redis checks wait on the owner's staging runs (DEBT-072..075).
- Not-verified ACs are listed in the table above (DEBT-077).
- Reflect: skipped at phase close (reflect: none). Judge rounds: off (judge_rounds 0).
- Skill audit: no required rows for this plan (pstack disabled; uxui not applicable to sync crates).
- Uncommitted: this SUMMARY and the mnb files (see STATE.md).
