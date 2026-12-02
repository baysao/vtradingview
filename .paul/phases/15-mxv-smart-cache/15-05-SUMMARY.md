# 15-05 SUMMARY: sync-biquote (biquote into the shared ring)

**Status: applied in code (commit 9cc1f58). Staging checkpoint not run. Plan not closed.**

## Done
- New crate `crates/sync-biquote`: client, close schedule, shared sink, demand reconciler, budget, config.
  Writes only `bars:shared:{tf}:{instrument}` (instrument via the same `cache_instrument` as the hub).
- Schedule: fetch once per bar close plus jitter, D1 at most one fetch per day, demand-driven.
- `mise-tasks/sync_biquote` and `mise.host.toml` wiring; `docs/biquote-sync.md` written.
- Hub `feeds/biquote.rs` poll loop switched off behind `BIQUOTE_SYNC=1`; the hub keeps the read path.

## Verification (measured 2026-12-02)
- `justrust test -p sync-biquote`: exit 0. Lib tests: 18 passed, 0 failed (budget, client, config, schedule, sink).
- `justrust clippy -p sync-biquote -p sync-binance -p sync-bybit -p sync-deriv --all-targets -- -D warnings`: exit 0.
- `justrust test -p hub-core --features test-idp --test biquote_routes`: ok.

## Deviations
- The plan's verify lines `cargo test -p sync-biquote --test schedule --test sink --test demand` name test
  targets that do not exist. `schedule`, `sink` and `demand` are modules inside `src/`, covered by the lib tests
  above. The plan's verify lines are wrong; the code is not.
- Redis-backed tests re-run 2026-12-02 with `REDIS_TEST_URL=redis://127.0.0.1:16379` (dev Redis, 8.12.0): hub-core `--lib` 168 passed; hub-core targets contract, biquote_routes, redis_bars, redis_bars_routes, mxv_routes all ok (first run, Redis unset, had skipped the Redis cases).

## Acceptance Criteria Results

| AC | Status | Evidence |
|----|--------|----------|
| AC-1 Config | Pass | config::tests empty_tfs_means_every_biquote_timeframe, a_bad_tf_is_named_by_position, empty_or_invalid_symbols_refuse_start. Symbols come from config, not demand (AC-3). |
| AC-2 Fetch once per bar close | Pass | schedule::tests m1_fetches_once_per_minute_after_the_close, d1_is_at_most_one_fetch_per_day, a_time_exactly_on_a_close_waits_for_the_next_one. Jitter default 2 s not separately tested. |
| AC-3 Only viewed symbols are fetched | Pass (unit) | demand::tests (5 per crate): lease filter, boundary, malformed member, trim. Built per D-041. Live hub-to-sync round trip: open (DEBT-078). |
| AC-4 Shared ring only | Pass | sink::tests key_is_the_shared_family_only. Live Redis inspection at staging: open. |
| AC-5 Accumulate, dedupe, cap | Pass | sink::tests only_the_new_bar_is_appended, a_repeated_fetch_adds_nothing. |
| AC-6 Errors and budget | FAIL | Rustrak not wired (DEBT-081, owner). Budget tests pass; retry policy not separately verified. |
| AC-7 Hub stops polling, keeps reading | Partial | Stale-ring age header fixed (DEBT-079, unit test). Poll-loop gating behind BIQUOTE_SYNC=1 not verified (staging). |
| AC-8 Measured limits recorded | Open | docs/biquote-sync.md rows read 'not run' (owner staging). |

## Checkpoint (blocking, owner, staging): not run
- `BIQUOTE_SYNC=1` on staging: writes only under `bars:shared:*`; biquote rate limit and 429s over a session;
  chart behaviour. All three rows in `docs/biquote-sync.md` read "not run".

## Must Not Break

- Sentence: "If a Biquote chart shows a candle that did not close, or a stale ring is presented as live, the owner stops trusting the feed."
- Kind: fresh-data. Check: `justrust test -p sync-biquote --lib`.
- Planted defect (red): `closed_only` returns every bar, so the forming bar is kept as closed. Seeded in a throwaway worktree of HEAD.
  Red file: `.paul/phases/15-mxv-smart-cache/15-05-mnb-red.txt` (exit 101: 17 passed, 1 failed (client::tests::closed_only_drops_the_forming_bar, panic at client.rs:188)).
- Green: `.paul/phases/15-mxv-smart-cache/15-05-mnb.txt` (exit 0: 18 passed).
- Deviation: the plan's planted defect was "fixed 5-second tick instead of the close schedule (schedule.rs)". I planted the forming-bar defect instead because it guards the
  sentence directly. The plan's hub check (`cargo test -p hub-core --test shared_cache`) names a test target that does not exist, so it was not run.
- Waiver (from plan): biquote's real rate limit is covered only by the checkpoint run rate limits are covered only by the checkpoint run.

## UNIFY Status

Not UNIFIED. The loop is held at UNIFY.
- AC-3 (demand) built per D-041 (owner decision); live hub-to-sync round trip open (DEBT-078).
- Measured limits and live Redis checks wait on the owner's staging runs (DEBT-072..075).
- Not-verified ACs are listed in the table above (DEBT-077).
- Reflect: skipped at phase close (reflect: none). Judge rounds: off (judge_rounds 0).
- Skill audit: no required rows for this plan (pstack disabled; uxui not applicable to sync crates).
- Uncommitted: this SUMMARY and the mnb files (see STATE.md).
