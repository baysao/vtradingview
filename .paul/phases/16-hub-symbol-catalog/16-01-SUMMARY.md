# 16-01 SUMMARY: hub-owned symbol catalog

**Status:** UNIFIED 2026-12-05 (dev). Deployed to production 2026-12-05 as vtv 0.3.40 at e23ee3b.
**Plan:** `.paul/phases/16-hub-symbol-catalog/16-01-PLAN.md`
**Applied:** 2026-12-04
**Unified:** 2026-12-05

## What shipped

The hub-server now collects every source's symbol list itself and writes the Redis
`symbols:*` sets. The bash collectors are deleted; the serve group is two children
(redis, hub).

- `crates/hub-core/src/symbol_catalog.rs` (new, ~640 lines)
  - `SOURCES = [biquote, binance, bybit, deriv, dnse, fireant]`; per-source fetchers
    (`biquote_rows` bundled JSON, `binance_rows` const, `bybit_rows` REST via
    `Sources::bybit_symbols`, `deriv_rows` WS via `Sources::deriv_symbols`,
    `dnse_rows` bundled curated JSON, `fireant_rows` sync-fireant client).
  - `Collector`: `spawn` (waits for Redis PING, `ensure_caps`, then `refresh_all`
    every `SYMBOLS_INTERVAL`), `replace_set` (staging + batched SADD + RENAME +
    `updated_at`, empty refused), `write_meta` (meta hashes + group sets, drop rule),
    `ensure_caps` (SETNX only).
  - 10 unit tests, including 5 Redis-backed (`REDIS_TEST_URL`-gated): empty refused,
    swap + stamp, SETNX cap, meta case, group write/drop.
- `crates/hub-core/src/config.rs`: `symbols_interval` (reads `SYMBOLS_INTERVAL`,
  default 3600; the same knob `market/relation.rs` uses) + one test.
- `crates/hub-core/src/lib.rs`: `pub mod symbol_catalog;` and the collector spawn in
  `spawn_background` when `redis_bars` is present.
- `crates/hub-core/src/feeds/dnse_catalog.json` (new, 1548 rows): curated
  `[symbol, exchange, kind]` list, recovered from the production pre-flush RDB dump,
  board codes mapped STO->HSX, STX->HNX, UPX->UPCOM.
- Deleted: `mise-tasks/symbols-loop`, `symbols-seed`, `symbols-refresh`, `symbols-meta`.
- `mise-tasks/svc`, `mise-tasks/serve`, `mise-tasks/service`, `mise.toml`,
  `mise.host.toml`, `pitchfork.toml`: symbols child removed; two children only.
- `ops/README.md`: symbols section rewritten for the hub collector.
- `docs/hub-symbols.md` (new): cadence, per-source fetch, Redis key table, safe-write
  rule, DNSE curation, what it does not do, deploy verification.

## AC results

| AC | Result | Evidence |
|---|---|---|
| AC-1 hub writes every set, bash layout | PASS (dev) | `16-01-live-check.txt` s1,s4: counts match; meta/group keys match the dump (group sums equal set sizes) |
| AC-2 safe write (empty refused, others refresh, warning names source) | PASS | mnb red/green (unit) + s6: `DEL symbols:bybit`, restart -> back at 1467 within 1 s; live bybit/fireant fetch failures kept their sets and logged `symbol_catalog: <src> refresh failed` |
| AC-3 reader compatibility | PASS (with caveat) | s5: `/api/symbols` and `/api/instruments` keys/shapes unchanged; per-broker variant sets identical except the dnse fill and bybit upstream churn. Raw byte diff is not empty because the pre-switch baseline had a failed bybit refresh and a stale relation (honest note in s5) |
| AC-4 dnse + fireant fill | PASS (dev + host) | dev s1: dnse 1 -> 1548, fireant 3800. Host after the 0.3.40 deploy: dnse 1548, fireant 3800, both written by the collector's first pass (`16-01-deploy.txt`) |
| AC-5 caps + one-writer | PASS | s2 caps `0 0 0 0 1 0` before/after (dnse keeps live 1); s3 `updated_at` stamped |
| AC-6 bash collectors retire cleanly | PASS | `grep -r "symbols-loop\|symbols-seed\|symbols-refresh\|symbols-meta" docs ops scripts mise.toml mise-tasks` exit 1 (clean); `svc` usage `svc <redis\|hub> \| svc ready <redis\|hub> \| svc stop redis`; `serve` starts redis + hub; `pitchfork.toml` unchanged |
| AC-7 boot not blocked | PASS | collector spawns (never awaited); first pass runs in the background; `wait_until_ready` PING-polls Redis so a loading RDB does not lose the first pass |

## Must not break

- Sentence: a failed symbol fetch must never empty `symbols:{src}`.
- Red (`16-01-mnb-red.txt`): throwaway worktree at HEAD, uncommitted files copied in,
  planted defect = `replace_set` deletes `symbols:{src}` on an empty fetch.
  `justrust test -p hub-core symbol_catalog` -> **exit 101**, 9 passed / 1 failed:
  `replace_set_refuses_empty_and_keeps_the_old_set` panicked, `left: []` vs
  `right: ["AAA", "BBB"]`.
- Green (`16-01-mnb.txt`): working tree restored, **10 passed / 0 failed, exit 0**.
- UNIFY re-run 2026-12-05: **10 passed / 0 failed, exit 0** (bare command, `REDIS_TEST_URL` set).
- Level: bounded (unit + live refill on dev).

## Gate output lines

Full record in `16-01-gates.txt`.

- `cargo fmt --all --check`: **exit 1, 280 diffs, all pre-existing at HEAD**. A worktree
  at HEAD reproduces 280 under both rustfmt 1.8.0 and 1.9.0; the repo has no
  `rustfmt.toml`. My three files are clean (`rustfmt --check symbol_catalog.rs lib.rs
  config.rs` exit 0) and the repo count is unchanged by this plan -> DEBT-115.
- `justrust clippy -p hub-core --all-targets -- -D warnings`: **exit 0**.
- `justrust clippy -p hub-core --all-targets --features test-idp -- -D warnings`: **exit 0**
  (after two pre-existing test-idp fixes, see Deviations 1-2).
- `justrust clippy --workspace`: **exit 0**.
- `justrust test -p hub-core symbol_catalog` (`REDIS_TEST_URL=redis://127.0.0.1:16379`):
  **10 passed, exit 0**.
- `justrust test --workspace` (`REDIS_TEST_URL` set): **207 passed / 2 failed, exit 101**.
- `justrust test -p hub-core --features test-idp` (`REDIS_TEST_URL` set):
  **305 passed / 2 failed, exit 101**. Both failures are the same two pre-existing
  `bar_cache.rs` cases (see Deviations 4, DEBT-114).

## Deviations and clarifications

1. **Pre-existing test-idp compile error fixed (in-scope file).** `lib.rs`
   `AppState::build_with_auth` (test-idp only) passed six args to `assemble`, which
   takes five. Commit `8401a1c` (MXV full delete) removed the parameter but missed this
   call site, invisible to default-feature builds. Removed the stray `None`. Without
   this the test-idp gate cannot compile.
2. **Pre-existing clippy lint fixed (unrelated test file).** `tests/pairing_routes.rs:667`
   had `let mut refused = false;` whose initializer is never read (`unused_assignments`
   under `-D warnings`); restructured to `let refused = loop { ... break true; }`. Needed
   to make the test-idp clippy gate green; the behaviour is identical.
3. **`wait_until_ready` added during apply (not in the plan).** `mise run up` starts the
   hub as soon as redis's port opens, but redis was still loading its RDB (BusyLoading),
   so the first pass's `ensure_caps` failed and the loop would not retry for a full
   interval. The collector now PING-polls Redis before `ensure_caps`.
4. **Two `bar_cache.rs` tests fail, pre-existing and out of scope.** `8401a1c` deleted
   MXV but `ac5_every_wire_reaches_its_origin` (case `mxv`) and
   `ac5_refused_timeframes_never_call_the_origin` (case `source=mxv`) still assert it.
   Single-threaded, both fail exclusively on the mxv case. The bars path is a plan
   boundary (DO NOT CHANGE); left untouched -> DEBT-114.
5. **Bybit/FireAnt upstream fetches failed during the live run** (`error sending
   request`), a network condition on the dev box (no proxy misconfig). The safe-write
   rule kept their previous sets (bybit 1467, fireant 3800) and logged the cause, which
   incidentally exercised AC-2's live half correctly.
6. **DNSE board codes mapped to exchange names** (STO/STX/UPX -> HSX/HNX/UPCOM) so a
   stock listed by both DNSE and FireAnt merges under one exchange; stale group keys
   deleted by the drop rule.
7. **DNSE pseudo-indices mislabelled** (`HNX, HNX30, UPCOM, VN30, VNINDEX, VNXALLSHARE`
   carry `kind=stock`) noticed in the curated list but not fixed -> DEBT-116.
8. **Extra retirement cleanups (not in the plan's file list).** `mise-tasks/service`
   dropped the `symbols-loop` case and start branch, `mise.host.toml` dropped the
   `symbols:loop` task, and `pitchfork.toml`'s header comment now says two children.
   All are the "no lingering references to the deleted tasks" half of Task 4; the
   supervisor's child list itself is unchanged (children live in serve/svc). The three
   shell scripts are LF (`.gitattributes` `* text=auto eol=lf`).

## Debt

- Discharged: **DEBT-099** (who writes the DNSE symbol list) -> the hub, from the
  bundled curated list (Task 2 option-b); live dnse 1548 / fireant 3800.
- Opened: **DEBT-114** (stale mxv bar_cache tests), **DEBT-115** (repo-wide fmt baseline
  under pinned rustfmt), **DEBT-116** (DNSE pseudo-indices mislabelled).
- Still open, unchanged: **DEBT-063** (owner supplies `SYNC_FIREANT_ACCOUNTS` on the
  host; dev has it), **DEBT-104** (ops/README old `/opt/vtv` layout sections; the
  symbols half is done, the layout half is not).

## Files modified

- `crates/hub-core/src/symbol_catalog.rs` (new)
- `crates/hub-core/src/feeds/dnse_catalog.json` (new)
- `crates/hub-core/src/config.rs`, `crates/hub-core/src/lib.rs`
- `crates/hub-core/tests/pairing_routes.rs` (deviation 2)
- `mise-tasks/svc`, `mise-tasks/serve`, `mise-tasks/service`
- `mise-tasks/symbols-loop`, `symbols-seed`, `symbols-refresh`, `symbols-meta` (deleted)
- `mise.toml`, `mise.host.toml`, `pitchfork.toml`
- `ops/README.md`, `docs/hub-symbols.md` (new)
- `.paul/DEBT.toml` (DEBT-099 discharged; DEBT-114/115/116 opened)
- Evidence: `16-01-live-check.txt`, `16-01-mnb-red.txt`, `16-01-mnb.txt`, `16-01-gates.txt`

## Deploy

Deployed 2026-12-05: **vtv 0.3.40 at e23ee3b** (rollback 0.3.39 at 73a046a). Built with
`cargo zigbuild --release -p hub-server --target x86_64-unknown-linux-musl` (statically
linked), published to `registry.giaodich.online`, then `MISE_ENV=host mise run deploy 0.3.40
e23ee3b` on the host.

Host verification (`16-01-deploy.txt`): health 200 local and public; SOURCE e23ee3b; the
collector's first pass wrote all six sets (dnse 1548, fireant 3800, bybit 1467, biquote 2093,
deriv 43, binance 9) with no errors; dnse FPT M1 bars 200; fireant FPT D1 200; `/api/instruments`
serves dnse and fireant brokers (6,776 instruments); `/admin/` 404; the serve group is redis +
hub with no symbols-loop process.

## Reflect and RSI

- reflect: skipped (reflect: none)
- instruction edits proposed: none
- rsi: skipped (reflect: none)

## UNIFY reconciliation

- Plan vs actual: 5/5 tasks executed; 7/7 ACs pass, AC-4 on dev and host (deploy above).
- Phase position: 16-01 is the first of phase 16's two plans (ROADMAP names 16-02,
  catalog-gated requests, owner scope extension 2026-12-04). 16-02's PLAN.md does not exist
  yet, so phase 16 is **not** closed here: 1 of 2 plans.
- Debt at close: overdue 0, scheduled 2, waiting 42, open 0, done 68, dropped 4 (DEBT-063
  discharged at deploy).
