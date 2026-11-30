# 09-05 SUMMARY

**Plan:** .paul/phases/09-bridge-manager/09-05-PLAN.md (applied 2026-11-29, single session,
sequential per D-034)
**Status:** ALL TASKS COMPLETE — awaiting UNIFY

## Accomplishments

- **Task 1 (Rust derivation):** `commands/pair.rs` gains `DerivedPairInputs` +
  `derive_pair_inputs<F: Fs>` (reads `installed_summary` for HUB_ORIGIN/BRIDGE_TOKEN and the
  status.rs `.bridge_tunnel` reader for the tunnel URL; label fixed `mt5-host`; exact error
  texts pinned). The `pair` wrapper narrows to `pair(st, code)`; only `{code}` crosses IPC;
  the token never enters webview JS. The BRIDGE_ID/HUB_ORIGIN env write + VTVBridge restart
  sequence kept verbatim.
- **Task 2 (inline form):** the pair dialog (5 fields) is deleted; step 2 holds one inline
  `<form>` (code input: type=text, inputmode=numeric, autocomplete=one-time-code, required,
  maxlength=12, hint ABOVE the input per sms-otp-form; one Pair button). manager.js submitPair
  invokes `{ code }`; the revoke-code reveal + code clearing kept; the stale "re-peeks the
  pending pairing code" comment corrected. Gates: design_lint red 0; axe 0 violations (CDN
  axe-core 4.10.2 via obscura on the file:// page, count read back as 0); polish.py shot round
  3 with the look pass recorded in ui/polish-log.md (no defects introduced).
- **Task 3 (stores):** LEARNINGS swept — L-001..L-043 (43 rows) moved under ## Archive; 25
  active rows remain (L-044..L-068 incl. the new L-068); rows moved, not deleted. DEBT-059
  + DEBT-056 flipped to done; a duplicated DEBT-056 row found and removed.

## Deviations (all recorded, each with evidence)

1. **DEBT-051 discharged here (scope deviation):** the drive watched the response-loss risk
   materialize — pair AND status hung with no reply (the status card never left "not checked
   yet"). Fix: client creation moved inside the blocking() closures of the async
   pair/status/revoke (`http::Real::new()` on the blocking thread, `Failure::Transport` on
   build failure). install/check_mcp/installed_config are SYNC commands (Tauri's command
   thread, not tokio workers) — their `real_http()` stays; DEBT-051's check re-pointed to
   count exactly those 2 sync sites (a new async site makes it 3 and fails). The owner's
   article (rfdonnelly.github.io/posts/tauri-async-rust-process/) confirms the runtime
   mechanics; recorded as L-068.
2. **DEBT-061 filed and discharged here (owner report mid-plan):** install.rs wrote
   mt5-bridge.exe BEFORE ending the VTVBridge task → the running bridge locked its own exe
   → "Access is denied. (os error 5)" on the host. Fix: the pre-copy `/End` now lands before
   `fs.write_bytes(&bridge_exe, ...)`; the unconditional `/Run` near the end restarts the
   bridge; the six install tests' FakeRunner vectors gained the leading ok(SUCCESS) for the
   /End and the suite re-ran green. Owner workaround until 0.3.17 ships: stop the bridge
   first, then Install or repair.
3. **Bug-report toggle (owner ask mid-plan):** the Bug report section hides its form by
   default; a "Report a bug…" toggle (aria-expanded + aria-controls, focus moves to the
   textarea on open) reveals it. No dialog; state announced to a11y.
4. **Updater UX (owner ask mid-plan) routed to 09-07** (Task 1b added to that plan):
   auto-check at startup (exists), automatic download with a progress bar, and a click-gated
   "Restart & update" — no auto-restart. Not implemented in 09-05.

## AC Results

- AC-1 inline form: PASS (UIA: pair-form present, no dialog elements, no f-hub/f-token;
  required state exposed; axe 0; design_lint 0; drive + polish-log round 3).
- AC-2 code-only IPC: PASS (JS invoke `{ code }` only; the derivation unit tests prove
  hub/label/url/token come from disk).
- AC-3 exact-text failures: PASS (5 derive tests; the drive rendered the no-env refusal
  verbatim inline: "C:\Users\Administrator\project\vtradingview\bridge\bridge.env does not
  exist; run Install or repair first, then pair again").
- AC-4 pairing lands: PASS (the full pair suite green; the BRIDGE_ID/HUB_ORIGIN write +
  restart sequence unchanged; the live happy-path pair remains DEBT-052's owner checkpoint).
- AC-5 stores: PASS (active 25 ≤ 30; DEBT-059/056/051 flipped done; DEBT-061 filed+done;
  the duplicate row removed).

## Must Not Break

- Sentence: if pairing breaks, a fresh host can never reach the hub.
- Red: mutation m1 (hub_origin's https guard neutralized with the `MUTATION 09-05 m1`
  marker) → `justrust test an_http_hub_url_is_refused_before_any_request` exit 101, 1
  failed / 91 filtered; marker grepped as landed (L-009). Green: verbatim restore, marker
  0, exit 0. Both outputs saved under /tmp (mut-red2.log, mut-green.log) and re-runnable.
- Level: bounded. Waiver: the runtime drive is evidence, not an automated window-event check.

## Verification (all bare exits)

- justrust test --all-targets exit 0 (100 tests incl. the 5 new derive tests; gui-feature
  run also exit 0); clippy gui -D warnings exit 0; cargo fmt --all --check exit 0.
- Drive (agent-desktop, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS relaunch per L-064): inline
  form renders; empty submit blocked by required (pair-result stayed empty); typed code →
  the exact inline refusal; the bug-report toggle expands/collapses with aria state.
- The response-loss fix proven live: the status card fills ("checked 4:01:28 PM in 2.1s",
  "error sending request for url (http://127.0.0.1:8797/health)") where it hung before.

## Skill Audit

| Skill | Invoked | Notes |
|-------|---------|-------|
| context-budget, ultracave, ponytail, antislop, i-have-adhd | yes | loaded at session start (AGENTS.md rule) |
| /architect (pstack, Checked: plan) | yes (plan) | Interfaces block in the plan; pstack_stage: plan → APPLY ran in-session, no poteto-mode |
| /modern-web-guidance | yes (plan-time) | sms-otp-form + validate-input-after-interaction retrieved and applied |
| /design-taste-frontend, /huashu-design, /a11y-audit | via rows | design_lint 0, polish shot + log round 3, axe 0 (CDN axe-core via obscura) |
| /paul-security | n/a | optional row; Task 1 touches secret handling — the token-never-crosses-IPC shape is test-pinned |

## Debt Motion

- DEBT-051 → done (deviation 1), DEBT-059 → done, DEBT-056 → done (+ duplicate removed),
  DEBT-061 filed + done (deviation 2). DEBT-052 (the owner checkpoint) re-baselines at this
  plan's UNIFY per R-15: the checkpoint's steps become this inline surface.
- debt.py --run-checks at session start: overdue=0. After: 3 rows flipped, 1 filed.

## Modern Web Guidance

- sms-otp-form: single input, never type=number, hint above the input ("Place instructional
  hints above the `<input>` … so autofill popovers and mobile virtual keyboards never cover
  the instructions"), autocomplete=one-time-code kept from the dialog.
- validate-input-after-interaction: server errors render post-submit through the existing
  result line — no premature error state; nothing else needed (:user-invalid CSS skipped).

## Reflect and RSI

- Reflect: **deferred to phase close (reflect: pstack)** — 09-05 is not the phase's last plan
  (09-06, 09-07 pending); the pstack panel + rsi run at the UNIFY of 09-07.
- Learnings delta: **+1 added (L-069 gui-gated app.rs gate leg), +1 bumped (L-009 hits 7 —
  the non-landing mutation), +1 added at APPLY (L-068, hits 2), 0 promoted, 43 archived**
  (the DEBT-059 sweep, rows moved not deleted; Archive table separator restored).
- Debt motion at UNIFY: DEBT-051/056/059 done, DEBT-061 filed+done; **DEBT-052's checkpoint
  steps re-baselined to the inline surface per R-15** (Install → inline Pairing code → Pair;
  derivation failures render inline). debt.py --run-checks after the store edits:
  **overdue=0, scheduled=3, waiting=16, done=41, dropped=1** (parser-verified: 61 rows).
- One store repair: a **duplicated DEBT-056 row removed** (it existed twice; debt.py had
  printed it twice).
- No new Session Rules or D-NN rows: the session's judgment calls (code-only form, tray
  shape, config-API shape) are plan-level decisions recorded in the plans; nothing rose to a
  cross-skill rule.

## Landed State

**UNIFIED ≠ LANDED:** all 09-05 files are UNCOMMITTED (auto_commit: false; the phase-09
commit lands at phase close per the loop — the DEBT-054 precedent). Files: crates/mt5-manager
(app.rs, commands/pair.rs, commands/mod.rs, commands/install.rs, ui/index.html, ui/manager.js)
+ .paul stores. The open-risk line rides the phase commit; no separate artifact row (the
phase-commit convention is recorded in STATE's Current Position, not duplicated as debt).

## Next

UNIFY done for 09-05. Next: /paul:apply .paul/phases/09-bridge-manager/09-06-PLAN.md (wave-1
sibling), then 09-07 (tray + updater UX + the 0.3.17 release) → the phase commit → the
phase-09 reflect (pstack) → the owner host run (DEBT-047) closes the phase.
