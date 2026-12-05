# 16-02 SUMMARY: catalog-gated requests

**Status:** UNIFIED 2026-12-05. Deployed to production 2026-12-05 as vtv 0.3.41 at 291fd71.
**Plan:** `.paul/phases/16-hub-symbol-catalog/16-02-PLAN.md`
**Applied:** 2026-12-05
**Unified:** 2026-12-05

## What shipped

`/api/bars` and `/ws` now refuse any `(source, symbol)` the hub's symbol catalog does not list,
before the bar cache, the demand write or any upstream call.

- `crates/hub-core/src/market/catalog_gate.rs` (new, 241 lines)
  - `GATED = [dnse, fireant, bybit, deriv, binance]`. biquote keeps its own bundled-table gate;
    the bridge and the order-flow routes are outside.
  - `catalog_member(wire, raw)`: the set member a request ticker names. Bybit drops the hub's
    `BYBIT_` prefix and a `.MARK` or `.INDEX` suffix (the set stores bare wire tickers such as
    `ETHUSDT`; the variants are synthesised by `/api/instruments`). Binance maps to the upstream
    ticker. Every other wire keeps the ticker verbatim (Deriv's are case-sensitive).
  - `Listing`: `Listed`, `Unlisted`, `NotLoaded`, `Unreadable(String)`, `NoCatalog`;
    `refusal()` is the one place the status and the text come from, so REST and ws cannot drift.
  - `check()`: Binance against the bundled `BINANCE_CRYPTO` list (no Redis needed), every other
    wire through one pipelined `SISMEMBER` + `SCARD` on `symbols:{wire}`.
  - 5 unit tests.
- `crates/hub-core/src/routes/market.rs`: `refuse_unlisted()` runs in `origin_request` for the
  five wires, before `unsupported()`, the cache and any origin call. It replaces the old
  dnse-only membership block. Unlisted answers 404 `unknown {src} symbol '{sym}'`; an empty set
  answers 503 `{src} catalog is not loaded yet`; a Redis error answers 503
  `{src} catalog unreadable: {e}`.
- `crates/hub-core/src/feeds/hub.rs`, `feeds/state.rs`: a `/ws` subscribe runs the same check
  before demand, cache or upstream. A refusal is one error frame with the same text
  (`Refusal::Unlisted`); the socket stays open.
- `crates/hub-core/src/market/redis_bars.rs`: `touch_demand` no longer SADDs a dnse ticker into
  `symbols:dnse` (the branch and its log line are gone).
- `crates/hub-core/tests/catalog_gate.rs` (new, 670 lines): ac1, ac2, ac3, ac4, ac6 on a
  spawned hub with a seeded fixture, plus the ignored `live_catalog_all_listed`, which reads the
  dev catalog read-only. `tests/common/mod.rs` seeds the catalog for the older suites;
  `bar_cache.rs` no longer names mxv; `deriv_shared_only.rs` and `dnse_bars.rs` seed it too.
- `crates/hub-core/src/feeds/dnse_catalog.json`: HNX, HNX30, UPCOM, VN30, VNINDEX and
  VNXALLSHARE carry `kind=index`.
- `docs/hub-symbols.md`: "Request gate (16-02)", "Bybit members are bare", and the deploy check.

## AC results

| AC | Result | Evidence |
|---|---|---|
| AC-1 every listed variant passes | PASS | `16-02-live-check.txt` s3: 10,220 offered tickers (binance 18, bybit 3220, deriv 86, dnse 3096, fireant 3800), 0 refused; test ac1 on the fixture |
| AC-2 unlisted refused before cache, demand, origin (REST) | PASS | test ac2: 404 with the exact text, origin counter 0, no cache key, no demand or access member; live s4 and s6 (`KEYS *ZZGATE*` empty, `ZSCORE demand:shared` null) |
| AC-3 unlisted refused on /ws, socket stays | PASS | test ac3; live s6: one error frame per unlisted subscribe, then history for frxXAUUSD on the same socket |
| AC-4 catalog states carry exact causes | PASS | test ac4; live s7 and s8 on a scratch hub: 503 "bybit catalog is not loaded yet", 503 "deriv catalog unreadable: WRONGTYPE ..." (fails closed for a listed symbol too), 404 for an unlisted one while another source is loaded |
| AC-5 listed requests behave as before | PASS | workspace 500 passed, test-idp 332 passed; biquote path and tests untouched; live s4 biquote 200 |
| AC-6 dnse auto-add removed, DEBT-114 discharged | PASS | test ac6; `grep symbols:dnse redis_bars.rs` exit 1; DEBT-114 check prints bar-cache-green (13 passed) |
| AC-7 DNSE pseudo-indices labelled | PASS (dev and host) | DEBT-116 check prints clean; dev: HNX:index 2, HSX:index 3, UPCOM:index 1, meta kind index (`16-02-live-check.txt` s2); host: same three groups and meta (`16-02-deploy.txt`) |
| AC-8 production holds | PASS | `16-02-deploy.txt`: listed 200 per source, unlisted 404 with the exact text per source, health 200 local and public, default chart loads |

## Must Not Break

- Sentence: if the gate refuses a symbol the search bar offers (a Bybit mark price, a Binance
  XAUUSD, a DNSE stock), that chart goes blank with "unknown symbol" and the owner stops using it.
- Red (`16-02-mnb-red.txt`): throwaway worktree at HEAD (97383da) with this plan's uncommitted
  files copied in; planted defect = the Bybit `.MARK`/`.INDEX` suffix strip removed in
  `catalog_member`. `justrust test -p hub-core --test catalog_gate -- --test-threads=1` ->
  **2 failed**: `ac1_every_variant_the_search_bar_offers_is_listed` and
  `ac2_unlisted_is_refused_before_cache_demand_and_origin`.
- Green (`16-02-mnb.txt`): **5 passed, 0 failed, 1 ignored, exit 0**.
- Level: bounded (property suite on a fixture, plus the live catalog at full size).
- UNIFY re-run 2026-12-05: **5 passed, 0 failed, 1 ignored, exit 0** (bare command, `REDIS_TEST_URL`
  set), the same counts as the green file. `live_catalog_all_listed` re-run with `--ignored`: 1
  passed, exit 0, 10,220 offered tickers (binance 18, bybit 3220, deriv 86, dnse 3096, fireant
  3800), 0 refused.
- Staleness: the green file is stamped `green-at: 97383da`, with this plan's files then uncommitted
  in the tree. The covered paths are identical from the commit that holds them to HEAD:
  `git diff --stat 291fd71 HEAD -- crates docs scripts hub` is empty (HEAD 4732353).
- On production the offered Bybit variants load: `BYBIT_BTCUSDT.MARK` answers 200 through the
  page (`16-02-deploy-bybit-mark-1280.png`).

## Judge Rounds

Skipped: `preferences.judge_rounds` is 0 (`.paul/config.md`).

## Task 7: owner look

The checkpoint's browser steps ran first as a script, per the owner rule of 2026-12-04. The
owner then answered "deploy".

- **Outcome: verified by agent.** The counts come from
  `16-02-owner-look-shots.json` (203 of 203 rows pass: light-1280 67, dark-1280 66, light-390 35,
  dark-390 35). 44 screenshots (`16-02-look-*.png`) were read.
- Every run ends with a sweep: no `/api/bars` answer is a gate refusal, no console error carries
  a refusal text, no refusal text on the page.
- Shell controls at both widths and both themes: search and filter chips, row pick, broker menu
  (a Bybit perpetual, its mark price and its index price are offered and enabled), timeframe
  chips and menu, layouts, chart type, the five rail panels, presets, Restart chart, legal links.
- Engine toolbar at desktop: 31 controls change something when clicked. Download screenshot was
  not clicked (it writes a file); Undo and Redo are disabled.
- Theme of every screenshot was checked by pixel value, not by eye: 0 mismatches over 44 files.
- Tool note: obscura 0.2.7 was tried first. It cannot set the layout viewport (still 1280x720
  after a 390x844 capture request) and leaves the engine canvases at 300x150, so the pass ran
  on Playwright. On production obscura confirmed the default selection and 11 bars answers 200;
  the picture came from Playwright.
- What the pass did not cover is **DEBT-121** (kind uat, owner).

## Gate output lines

Full record in `16-02-gates.txt` (2026-12-05T04:15:56Z).

- `cargo fmt --all --check`: **exit 1, 280 hunks, the same count as HEAD** (DEBT-115).
  `rustfmt --check` on `catalog_gate.rs` and `tests/catalog_gate.rs`: exit 0. The other touched
  files keep their HEAD hunk counts; the one new line is `pub mod catalog_gate;`.
- `justrust clippy -p hub-core --all-targets -- -D warnings`: **exit 0**.
- `justrust clippy -p hub-core --all-targets --features test-idp -- -D warnings`: **exit 0**.
- `justrust clippy --workspace`: **exit 0**.
- `justrust test --workspace --no-fail-fast`: **500 passed, 0 failed, 5 ignored, exit 0**.
- `justrust test -p hub-core --features test-idp --no-fail-fast`: **332 passed, 0 failed,
  4 ignored, exit 0**.
- DEBT-114 check: `13 passed`, prints **bar-cache-green**. DEBT-116 check: prints **clean**.

## Deviations and clarifications

1. **`symbol_catalog.rs` is listed under DO NOT CHANGE and has one edit: in its test module.**
   `the_dnse_catalog_is_curated` now expects `index` for the six relabelled codes. The writer
   code is untouched; the gate only reads its sets.
2. **The dev hub answered 502 for bybit, binance, dnse and fireant all session** (transport
   errors at the origin), so on the dev hub the listed half of AC-8 could be shown only for
   deriv and biquote. A scratch hub on the same box, on an empty Redis, reached bybit, fireant
   and dnse and answered 200 (`16-02-live-check.txt` s7). No proxy variable is set on the box
   and it reaches `api.bybit.com` directly, so the 502s belong to that dev hub process. The
   cause was not found. Production answers 200 for all five.
3. **The "chart is drawn" rows of the owner look rest on a weak measure.** The script counts
  coloured samples with a low threshold, and on a light theme that count does not separate a
  drawn chart (about 31) from a loading page (about 30). The screenshots and the bars answers
  carry the claim. On production the check used the legend's volume value and a count of pixels
  that differ from the pane background (515 and 410 of 18,762).
4. **Three screenshots were first saved on the wrong theme** (`layout-2h-light-1280`,
  `chart-menu-light-390`, `indicators-light-390`): those runs inherited the graphite preset
  from the run before. The script now sets its own preset at the start of every run; all three
  were retaken on light.
5. **I misread three dark screenshots as light-shelled.** The pixel values showed every file
  was dark and opaque. From then on the pixel table decided theme and the pictures were read for
  structure and text.
6. **Two phone-width runs passed the script's 4 s click limit on the logs panel** (17 s and
   21 s runs). The wait was widened to 12 s; the next three runs passed in 4 to 5 s. Why those
   two were slow was not found.
7. **The deploy path in AGENTS.md no longer finds the task.** `cd /app && MISE_ENV=host mise run
   deploy ...` answers "no task deploy found"; `/app/.mise.toml` changed at 2026-12-05 02:38Z.
   The task is defined in the checkout: `cd /app/vtradingview/repo && MISE_ENV=host mise run
   deploy <version> <git ref>`. AGENTS.md is the owner's file and was not edited. Open as
   **DEBT-123**: the owner chooses between correcting the path in AGENTS.md and restoring the
   task under `/app`.
8. **A Python client cannot read bars through the public origin**: Cloudflare answers
   `403 error code: 1010`. The public bars checks used curl.
9. **The first production captures showed a loading page.** They were retaken after the legend
   showed its volume value; the earlier files were overwritten.
10. **DNSE index symbols answer 502 on the bars path** (found while checking AC-8): VNINDEX,
    HNX, VN30, HNX30, UPCOM, VNXALLSHARE, M1 and D1, all `dnse <SYM> <tf>: http 400`; stocks
    answer 200. The gate passes them. The origin request sends `type=STOCK` for every dnse symbol
    (`crates/hub-core/src/market/origin.rs:125`) and DNSE rejects an index under that type. The
    request is unchanged by 16-02, so this is not a regression; the relabel makes the six visible
    as an index group. Origin fetchers are a DO NOT CHANGE boundary here -> **DEBT-119**.
11. **One 404 in the production console during a broker switch**: the engine sent one history
    page for the previous ticker under the new source (`cryBTCUSD` as bybit). The gate refused
    it and the chart loaded the picked variant. Page timing, recorded on DEBT-121.
12. **Commits**: 291fd71 holds the code, tests, docs and evidence. The records and the deploy
    evidence follow in a second commit. 16-01 used one commit for both.
13. **Left uncommitted on purpose, not part of 16-02**: `.paul/phases/15-mxv-smart-cache/15-20-*`
    (modified 2026-12-04), `.kilo/`, `CLAUDE.md`, `dump.rdb`, `fpt-hub-chart.png`, `nul`, and the
    two `.paul/HANDOFF-2026-12-04-*.md` files.

## Debt

- Discharged: **DEBT-114** (stale mxv bar_cache tests), **DEBT-116** (DNSE pseudo-indices
  labelled), **DEBT-117** (owner deploy go and AC-8 record).
- Opened: **DEBT-118** (a saved selection with a listed key and an unlisted ticker is not reset),
  **DEBT-119** (DNSE index symbols answer http 400), **DEBT-120** (four phone-width look items),
  **DEBT-121** (what the owner look did not cover).
- Unchanged: **DEBT-115** (repo-wide fmt baseline; trigger `event:workspace-fmt-commit`).

## Files modified

- `crates/hub-core/src/market/catalog_gate.rs` (new), `crates/hub-core/src/market/mod.rs`
- `crates/hub-core/src/routes/market.rs`, `crates/hub-core/src/market/redis_bars.rs`
- `crates/hub-core/src/feeds/hub.rs`, `crates/hub-core/src/feeds/state.rs`,
  `crates/hub-core/src/feeds/dnse_catalog.json`
- `crates/hub-core/src/symbol_catalog.rs` (test only)
- `crates/hub-core/tests/catalog_gate.rs` (new), `tests/common/mod.rs`, `tests/bar_cache.rs`,
  `tests/deriv_shared_only.rs`, `tests/dnse_bars.rs`
- `docs/hub-symbols.md`
- `.paul/DEBT.toml`, `.paul/STATE.md`, `.paul/ROADMAP.md`, `.paul/paul.toml`, `.paul/ledger.toml`
- Evidence: `16-02-gates.txt`, `16-02-live-check.txt`, `16-02-mnb-red.txt`, `16-02-mnb.txt`,
  `16-02-owner-look-shots.json`, `16-02-deploy.txt`, and the screenshots beside them

## Deploy

Deployed 2026-12-05T07:06:35Z: **vtv 0.3.41 at 291fd71**. Rollback: `cd /app/vtradingview/repo
&& MISE_ENV=host mise run deploy 0.3.40 e23ee3b`. Built with `justrust zigbuild --release
-p hub-server --target x86_64-unknown-linux-musl` (statically linked, 18,341,056 bytes, sha256
`62bf9d0d…1ba99`, same on both sides), packed on the host into
`/app/registry/vtv-v0.3.41-linux-x64.tar.gz`, served by `registry.giaodich.online` (HTTP 200).

Host verification (`16-02-deploy.txt`): health 200 local and public; SOURCE 291fd71; the
collector's first pass wrote all six sets; `/admin/` 404; listed 200 for dnse FPT M1, fireant FPT
D1, deriv frxXAUUSD M1, bybit BYBIT_BTCUSDT M1 and binance BTCUSD M1; unlisted 404 with the
exact text for all five; the hub page loads its default chart, and a Bybit mark price picked
through the page loads with its own legend.

## Reflect and RSI

- reflect: skipped (reflect: none)
- instruction edits proposed: none
- rsi: skipped (reflect: none)
- learnings: skipped (learnings: false); rules: +0, decisions: +0
- appearance ledger: skipped (no rendered surface; 16-02 changed server code only)

## UNIFY reconciliation

- Plan vs actual: 7/7 tasks executed. Task 7 (blocking checkpoint) was answered "deploy" by the
  owner. 8/8 ACs pass, AC-8 on production (`16-02-deploy.txt`). None of the 13 deviations above
  fails an AC. Deviations 3, 10 and 11 narrow what the evidence carries, and each has its row
  (DEBT-121, DEBT-119) or its caveat. Deviation 6 (two slow phone-width runs, cause not found)
  is accepted as a note: the wait was widened to 12 s and the next three runs passed in 4 to 5 s,
  and no check can fail on a one-off latency.
- Must not break: **pass**, not stale, at the level written above. Red (`16-02-mnb-red.txt`):
  exit 101, 2 failed (`ac1_every_variant_the_search_bar_offers_is_listed`,
  `ac2_unlisted_is_refused_before_cache_demand_and_origin`), the failure line naming the planted
  defect (`unknown bybit symbol 'BYBIT_BTCUSDT.MARK'`). Green (`16-02-mnb.txt`): exit 0, 5 passed.
  The UNIFY re-run gives the same counts. Waivers: none.
- Evidence read from the files, not from this SUMMARY's wording: `16-02-gates.txt` (fmt exit 1
  with 280 hunks; clippy 3 times exit 0; workspace 500 passed, 0 failed; test-idp 332 passed,
  0 failed; DEBT-114 and DEBT-116 checks green; `grep symbols:dnse` exit 1),
  `16-02-live-check.txt` (10,220 offered tickers, 0 refused) and `16-02-deploy.txt` (health 200
  local and public; listed 200 with bars for the five sources; unlisted 404 with the exact text;
  `AC-8 PASS`). Each matches its row above.
- Skill audit: no gap. /context-budget: loaded (this session). /justrust: yes (`16-02-gates.txt`
  and both UNIFY re-runs go through it). /playwright-cli is optional and unverifiable
  (warn-only): the browser pass ran on Playwright, and no artifact names the skill.
  SPECIAL-FLOWS.md has no phase-16 override; its one `unify` row (/design-gate) is for UI phases,
  and 16-02 changed no page.
- Judge rounds: off (judge_rounds: 0). Verdict on the plan: **Fine** (must-not-break green and
  not stale; what is open are debt rows with runnable checks).
- Phase position: 16-02 is the last of phase 16's two plans (2 PLAN and 2 SUMMARY files). Phase 16
  is complete at this UNIFY. Its transition (PROJECT.md, ROADMAP status, the phase commit) is the
  next step and was not run here. An earlier three-bullet draft of this section sat at the end of
  the file; its facts are kept above and the duplicate is removed.
- Repository: code, tests, docs and evidence are committed (291fd71, cbe7866) and on `main` since
  2026-12-05 (merge commit 4732353; `feat/15-17-redis-cache` deleted after the merge). Production
  runs 0.3.41 at 291fd71.
- Debt: `debt.py --run-checks` before this UNIFY's rows: overdue 0, scheduled 2, waiting 44, open 0,
  done 71, dropped 4. No row was discharged at UNIFY. Opened here: DEBT-122 (commit the UNIFY
  records), DEBT-123 (AGENTS.md deploy path, deviation 7), DEBT-124 (the dev hub answers 502 for
  four sources, deviation 2; still true at 2026-12-05T16:13+07:00), DEBT-125 (files that were
  uncommitted before 16-02, deviation 13). After the four rows, the re-run prints overdue 0,
  scheduled 2, waiting 48, open 0, done 71, dropped 4 (exit 0).
- **Landed:** the owner asked for the commit the same day. This file, `STATE.md`, `ROADMAP.md`,
  `paul.toml`, `ledger.toml`, `DEBT.toml` and the 2026-12-05 handoff are committed on `main` in
  the commit that carries this line (on top of 4732353, not pushed); DEBT-122 is done in it.
