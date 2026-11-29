# 10-01 SUMMARY

**Plan:** 10-01 hub pairing surface (wave 1)
**Applied:** 2026-11-28T21:0x+07:00 (this session, in-session APPLY; pstack_stage = plan)
**Verified by agent, delegated by owner** for the browser-observable halves (the standing R-6
rule); one residual owner row is filed for what a script cannot judge.

## What shipped

- **The announce route** (`POST /api/me/mt5/paired/{id}/announce`, `routes/pairing.rs`): 404 for
  an unknown id BEFORE any unseal work; the presented token joins the redaction set before any
  log could carry it, then a constant-time compare (`store::announce_token_matches`, B11 +
  `constant_time_eq`) answers 401 "token unknown for this bridge"; a stored URL already equal to
  the announcement is a 200 replay with no network and no write; a changed URL runs register's
  middle (`mt5::reannounce` = vet_url(auth-on) → /health → /symbols → `store::update_url`) and
  answers 200 `{url, symbol_count, connected}` / 422 exact cause / 503 db. The route and its
  store helpers follow the store's own rules: single-table SQL (D-014), ascending placeholders
  (DEBT-012), no `RETURNING`.
- **The gate arm** (`routes/gate.rs`): the exemption is now three structural arms (pair, revoke,
  announce) — same slice shape, never a prefix (D-037); the boundary test is renamed to
  `only_the_three_secret_authenticated_paths_skip_the_origin_rule` with the announce matrix
  added; `tests/gate.rs`'s route-origin test pins the three secret paths.
- **The poller follow** (the probe's measured answer): the per-(bridge,symbol,tf) pollers PIN
  their URL/vetted/token at subscribe time (`feeds/bridge.rs:141-149`, resolved once in
  `ws.rs::bridge_stream`) — they do not re-read the row per attempt. So the announce path stops
  the bridge's pollers (`BridgePollers::stop_bridge`, `feeds/bridge.rs`) after a successful
  update: each stopped want's viewers get a status frame, their `BridgeSub::next` ends, and the
  next subscribe re-resolves the fresh row (AC-1's "follow" is mechanically "stop + re-resolve").
- **The courier page** (`GET /mt5/pair`): `PAIR_PAGE_HTML` + `pair_page()` in `routes/pairing.rs`,
  registered in `table.rs::shared()` (both modes, outside every gate area, no DB, never burns the
  code). The 10-digit code rides the fragment only; the body never carries a ten-digit run. Its
  inline script is CSP-covered because its hash joins the default policy at boot
  (`CspSet::with_script_hashes` + `lib.rs` wiring from the same bytes).
- **Settings shows the callback URL** (`hub/settings.js` + `hub/settings.html`): openPair wraps
  the minted code as `location.origin + "/mt5/pair#c=" + code`, the copy button copies the FULL
  URL (proven served: the clipboard carried `http://127.0.0.1:8774/mt5/pair#c=8097346154`), the
  note names both delivery paths (click on the VPS, or paste into BridgeManager), the countdown
  and error/again states unchanged, `aria-label="Copy the pairing link"`, and every fetch path
  still reads its body (L-048). The dialog keeps the native `<dialog>` (D-020); the readout is
  mono/wrapped/selectable with token variables only.
- **The ws viewer fix** (measured defect, see Deviations): `routes/ws.rs`'s upgrade handler now
  resolves the session cookie itself (`super::gate::session_cookie` over `&HeaderMap`), because
  the gate resolves the viewer only inside its areas and `/ws` is outside every one — without
  this, EVERY hosted named-bridge subscribe answered "unauthorized".

## AC results

| AC | Verdict | Evidence |
|---|---|---|
| AC-1 announce updates the row and the pollers follow | **PASS** | `check-1001.sh` green: pair → announce fb-b → 200 {url, symbol_count 3, connected} → GET /api/me/mt5 url = fb-b → **ws frame close 222.2** (fb-b's bar; fb-a broadcasts 111.1 — the frame names the dialed URL). Mutation (announce skips update_url): RED "the row did not move" → restore → green (`.paul/runs/10-01-mnb-red.txt` / `10-01-mnb.txt`). |
| AC-2 refuse exactly, and redact | **PASS** | in-crate: unknown-id 404-first, wrong-token 401 exact text, replay 200 via a counting listener (0 dials), private-URL 422 with the guard's exact text (L-055 — mutation-proven below), DNS 422 verbatim; the token redacted through the LIVE ring (`the_announce_token_is_redacted_in_the_live_ring`, L-027). |
| AC-3 the gate arm widens by exactly one | **PASS** | boundary test (three arms + matrix); routes origin test extended; **guard-text mutation (L-055): planted → `announce_vets_the_changed_url_like_register` FAILED (exit 101) → restored → green (exit 0)** — the exact text was the only discriminator. |
| AC-4 the courier page never sees the code | **PASS** | route test (200 anonymous, script + fallback present, no ten-digit run); L-024 mutation: route line removed → red (exit 101) → restored → green. Served: browser showed the fallback page (courier-nofrag.png) and the script fired on #c= (the deeplink navigation attempt). |
| AC-5 Settings shows the callback URL | **PASS** | served browser pass: URL shape exact (origin + /mt5/pair#c= + 10 digits), clipboard = the full URL, countdown ticks (8:50 → 8:49), aria-label, axe **0 violations light AND dark**, screenshots read (L-050): `settings-light-dialog.png` / `settings-dark-dialog.png` / `courier-nofrag.png` in `.paul/runs/shots-1001/`. |

## Deviations (each with its verification)

1. **The hosted ws named-bridge path was dead since 07-03 (measured defect, fixed in-plan).**
   The plan assumed the existing ws bridge path works; check-1001 measured otherwise: `/ws` is
   outside every gate area (`gate.rs` `area("/ws") == None`, pinned by test), so the gate never
   inserts the viewer extension, and `ws.rs::upgrade` read `Option<Extension<Viewer>>` — always
   `None` → `bridge_stream`'s user None → **every hosted named-bridge subscribe answered
   "unauthorized"**. The parity/contract suites never drove this path (local or non-bridge
   subscriptions). Smallest fix: `ws.rs::upgrade` resolves the session cookie itself
   (`super::gate::session_cookie` over `&HeaderMap`; the gate's helper is now `pub(crate)` over
   `&HeaderMap`). Discriminator test `the_hosted_ws_bridge_subscribes_with_the_session_cookie`:
   the seeded row's URL is loopback https, so a passing owner check surfaces the GUARD's exact
   text — "unauthorized" would mean the cookie was never resolved (L-055 shape). The plan's
   premise (the ws half works) was a wrong assumption (R-7); the fix is the smallest one that
   makes AC-1 mechanically true. The 07-03 owner observation (DEBT-039's live bridge) most
   plausibly rode the REST `/bars` half; the ws half is now actually real.
2. **The CSP could not cover a route-served page.** The plan's task text assumed the phase-04
   CSP "keeps the hub's inline scripts" for the courier page; measured: `CspSet::scan` hashes
   only static-dir `.html` files into per-file policies, and the DEFAULT policy (which route
   bodies carry) carries NO script hashes (`script-src 'none'`) — the courier script would have
   been blocked. Smallest fix: `CspSet::with_script_hashes` adds the courier script's hash to
   the default policy at boot, computed from the same bytes the route serves
   (`routes/pairing.rs` `PAIR_PAGE_HTML`), wired in `lib.rs`. The CSP contract tests were
   updated to the new reality (script-free pages carry no hash; the default does).
   Corresponding gate tests updated: `each_page_carries_its_csp...` (index.html names no hash;
   default ≠ per-file now), `every_hosted_route_is_in_a_gate_area` (two ungated routes now: the
   beacon + the courier page).
3. **justrust has no `fmt` subcommand** — the plan's verify names `justrust fmt`; the check ran
   as `cargo fmt --all --check` (bare exit 0). Noted so the next plan words its verify right.
4. **The fake bridge lives on the registry host.** The auth-on guard refuses every address this
   dev box owns (loopback/private/CGNAT), so check-1001.sh seeds the fake bridge as static
   contract files (`/app/registry/fb-a/`, `/app/registry/fb-b/`) on 14.225.216.12 — inert JSON,
   idempotent seeding, nothing removed, the row/f ra me assertions name the dialed URL by the
   frame's close price (fb-a 111.1 vs fb-b 222.2). The production mutation is two tiny file
   sets on our own registry root; the driver is self-contained per run.

## The probe Fact (recorded per the plan's Facts section)

**Measured (R-7):** the per-(bridge,symbol,tf) pollers pin the URL/vetted/token at subscribe
time (`feeds/bridge.rs:141-149`; resolved once by `ws.rs::bridge_stream`, which reads the row's
url and re-vets) — **the poller caches the URL; it does not re-read the row per attempt.** The
plan's guess-tier Fact resolved to "cached"; the announce path stops the bridge's pollers
(`BridgePollers::stop_bridge`) after a successful update so the next subscribe re-resolves the
fresh row. Recorded in the SUMMARY as the plan instructed.

## Must Not Break

- Kind: server-invariant; check `python .paul/runs/check-1001.sh`.
- Red run: the announce skips `update_url` → the driver fails on "the row did not move" (exit 1,
  `.paul/runs/10-01-mnb-red.txt`); restore unconditional (backup copy back); re-verify green
  (exit 0, `.paul/runs/10-01-mnb.txt`). Judge rounds: not run — `preferences.judge_rounds` is
  unset (missing = 0), so no judge ran (recorded per the apply skill).
- L-055 guard-text mutation: planted → the announce exact-text test FAILED (exit 101) → restored
  → green. L-024 route mutation: removed → red (exit 101) → restored → green.

## Modern Web Guidance

- **copy-button** (retrieved at plan time, rules quoted in the plan's task action): "the copy
  target becomes the full URL; feedback is a role=status bubble shown with opacity (not
  display:none), both outcomes announced, no disabling while showing feedback; aria-label names
  what is copied" — the copy target is the full URL, feedback rides the #live role=status
  region (say() announces both outcomes), no disabling, aria-label="Copy the pairing link".
- **search-hidden-content** (plan-time): "the dialog's structure stays a native `<dialog>`
  (D-020/D-022 precedent); no new hidden region is needed because the URL replaces the code in
  place" — applied verbatim: the URL replaces the code in the existing readout element.

## Skill audit

| Expected | Invoked | Notes |
|----------|---------|-------|
| context-budget, ultracave, ponytail, antislop, i-have-adhd | yes | AGENTS.md session load (context-budget 2-request shape; caveman/ponytail on prose) |
| /architect | yes (plan) | the plan's Interfaces block is the sketch |
| /design-code | yes | loaded for Task 3; the dialog edit reuses the existing pairDialog component (no new component specced — design-doctrine/component/tokens rows cited as reuse) |
| /modern-web-guidance | yes (plan) | retrieved at plan time; rules quoted in the plan's action |
| /design-taste-frontend, /huashu-design, /a11y-audit | via gates | the gate_all receipt set (8/8 over settings.html) + the served browser pass satisfy these per-task uxui rows (the phase-04 gate-runner satisfaction note) |
| /paul-security (optional, security_audit on) | partial | trust-boundary rules applied in code (constant-time compare, redaction before any log, 404-first, no token in text); the whole-diff /security-review runs at UNIFY (the phase-09 override) |
| pstack | plan stage | `pstack_stage: plan; APPLY ran in-session` (config) |

## Deferred

None new. The plan's own scheduled rows (DEBT-040/042) live in plan 10-04. The open owner calls
(MIRROR_TOKEN rotation, the old public repo's fate) predate this plan and stay in STATE's
Deferred.

## Reflect and RSI

Deferred to phase close (`reflect: pstack`) — 10-01 is not the phase's last plan; the pass runs
at the UNIFY of 10-04 (10-03 ends on a human-verify checkpoint, so 10-04 is the last plan to
close). Close-out writes ran at this UNIFY:

- rules: +0, decisions: +0 (the ws fix and the CSP wiring are measured defect fixes with their
  verification in Deviations, not owner judgment calls)
- learnings: +4 added (L-057 the outside-the-gate viewer rule, L-058 tungstenite 0.26 custom
  requests, L-059 justrust has no fmt, L-060 the CSP default-policy rule), 6 bumped
  (L-026, L-027, L-029, L-039, L-050, L-055), 1 promoted (L-027 → validated at hits 3;
  L-055 was already validated and hit its third occasion), 0 removed/narrowed (the scan found
  nothing this loop's evidence contradicts). Store note: the 30-active-row ceiling is exceeded
  (60 rows) — the one-time archive sweep is housekeeping owed outside this plan; not filed as a
  debt row because it has no landing condition the loop can fail on.

## Loop Close

- Must-not-break graded from FILES at UNIFY: `check-1001.sh` re-run green (exit 0), the red file
  names the failure ("the row did not move", exit 1) — **Pass, level bounded**. Waivers: none.
- Debt store at close: `overdue=0 · scheduled=0 · waiting=16 · open=0 · done=33 · dropped=1`.
  Nothing discharged by this plan; no new rows. The pile-up stays over the budget of 12, so the
  next PLAN (already planned as 10-04) carries the scheduled discharges (DEBT-042 + DEBT-040).
- **Artifact inventory (untracked operational files):** the whole plan is UNCOMMITTED
  (auto_commit: false — the phase commit lands at phase close per the loop). Source + hub
  changes: `crates/hub-core/src/{routes/{pairing,gate,mt5,ws,table}.rs, bridges/store.rs,
  feeds/bridge.rs, static_files.rs, lib.rs}`, `hub/settings.{js,html}`,
  `crates/hub-core/tests/{pairing_routes,gate}.rs`. Bookkeeping: this SUMMARY, STATE.md,
  paul.toml, ledger.toml. Gitignored-by-design (the `.paul/runs/` working area, re-runnable,
  paths are the evidence): `.paul/runs/check-1001.sh`, `.paul/runs/10-01-mnb-{red,}.txt`,
  `.paul/runs/shots-1001/*.png`. No artifact debt rows: every artifact is named here and in the
  ledger, and the gitignored ones are re-runnable drivers, not deliverables.
- **UNIFIED ≠ LANDED (open-risk):** every file above stays uncommitted until the phase close's
  commit; the smoke evidence ran against this one plan's uncommitted tree (no other plan was in
  flight — no contamination caveat applies).

## Next-phase readiness

10-02 (bridge-owned tunnel) and 10-03 (manager shrink) consume the announce contract
(`POST /api/me/mt5/paired/{id}/announce` with {token, url}; 200 replay semantics). 10-03 also
retires the v0.3.5 named-tunnel login UX (the trio tunnel-login/open-url) and adds
pair-callback-peek + deep-link:default. The ws viewer fix is a **contract input to 10-03**: the
manager's deeplink lands on the courier page → the app opens `vtradingview-manager://pair?c=`
— and 10-03's pair flow must expect the code in the fragment, not a typed field. The driver
check-1001.sh is re-runnable (SKIP_BUILD=1 after a build) and is the must-not-break for the
phase.
