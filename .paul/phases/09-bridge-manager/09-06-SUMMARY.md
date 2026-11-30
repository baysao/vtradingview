# 09-06 SUMMARY — the config API + bridge Rustrak (DEBT-053)

**Applied:** 2026-11-29 (one session, in order; auto-continued from the session-reset marker).
**Gates:** fmt 0; clippy `--workspace --all-targets -D warnings` 0; clippy mt5-manager `--features gui` 0 (its own workspace); `justrust test --workspace` 0; hub-core pairing/gate (test-idp) 24 tests green; mt5-bridge suite 57 tests green (incl. the `#[ignore]` live self-check); mnb red 101 → green 0; hosted-mode: `/api/health` 200, signed-out `/admin/logs` 404 on a real server.

## What shipped

- **Hub:** `POST /api/me/mt5/paired/{id}/config` serves `{rustrak_dsn, rustrak_environment}` (null fields when the hub env carries none, never absent keys) to a caller that proves the bridge token: the announce contract's order verbatim (404 unknown id → redaction set → constant-time compare → 401 `token unknown for this bridge`). Mounted beside announce in `table.rs`.
- **Gate:** `is_secret_authenticated` gains the one `config` action literal; unit test renamed to `only_the_four_secret_authenticated_paths_skip_the_origin_rule` with the config positive + `paired//config` + `paired/x/config/extra` negatives (L-024).
- **Config:** `Config` gains `rustrak_dsn_bridge: Option<Secret>` + `rustrak_environment: Option<String>` (`RUSTRAK_DSN_MT5_BRIDGE`, `RUSTRAK_ENVIRONMENT`), read in both modes.
- **Bridge:** `src/config.rs` — `ConfigFetcher` seam (D-036) + `HubConfig` (reqwest, rustls, 30 s timeout), `fetch_at_boot` (unpaired = one quiet line, no fetch; any failure = exactly one log line, no retry; L-062 untouched), `init_sentry` error-only (no logs/metrics bridge compiled in) with a `before_send` scrubber masking ≥8-char needles (token, DSN) from `event.message` and `event.exception` values. `main.rs`: rustls ring provider install once at boot, fetch + sentry init AFTER config, BEFORE the side-band tasks; DSN precedence `RUSTRAK_DSN_MT5_BRIDGE` (bridge.env override) > fetched > none.
- **Task 3:** Rustrak project `vtradingview:mt5-bridge` created (id 4) via MCP; DSN in `.env` (git-ignored) and appended to `/etc/vtv/env` on the host (no restart — the 0.3.2 binary ignores it until a vtv release ships the route); live self-check event **verified: issue VTRADINGVIEW-MT5-BRIDGE-1** (id `10fa2fbc-7a92-4219-a8b7-b7a3d1460363`), resolved as the proof; `docs/rustrak-projects.md` row + log entry; **DEBT-053 flipped done** (bridge half; the widened hub-server half stays DEBT-058).

## AC results

| AC | Result | Evidence |
|---|---|---|
| AC-1 | PASS | `config_serves_null_fields_and_refuses_exactly` (200 null-shape, 404-first, 401 exact text, empty token not a bypass) + `config_scopes_by_the_row_the_token_unlocks` + the env-set half in config.rs's `rustrak_fields_parse_when_set_and_stay_absent_otherwise` |
| AC-2 | PASS | `only_the_four_secret_authenticated_paths_skip_the_origin_rule` (positive + 3 new negatives); foreign-Origin loop in tests/gate.rs covers config never-403; the mnb's red run IS this negative control |
| AC-3 | PASS | 4 `fetch_at_boot` tests (served/unpaired/refusal/transport — exactly one attempt each) + main.rs order (fetch + init before the side-band spawns) |
| AC-4 | PASS | live event issue VTRADINGVIEW-MT5-BRIDGE-1 (MCP read-back), docs row, DEBT-053 done |
| AC-5 | PASS | hub side: `the_config_token_is_redacted_in_the_live_ring` (L-027 shape); bridge side: `the_before_send_stage_masks_the_stored_secrets` + `the_panic_hook_shape_is_masked` |

## Deviations

1. **`rustrak_dsn_bridge: Option<Secret>`** (plan sketch: `Option<String>`) — a DSN is a credential; the house `Secret` type Debug-redacts it, and `debug_shows_no_rustrak_dsn` pins it. paul-security guidance applied to the trust surface.
2. **sentry transport = reqwest+rustls(ring), not the manager's ureq** — the plan said "copy mt5-manager's feature set"; shipped manager's set minus ureq. Measured: hub-server's sentry already pulls reqwest 0.13 → rustls-platform-verifier → aws-lc-rs, and a ureq dependency would harden that split; with reqwest transport the bridge adds no new TLS family. The two-provider graph is a pre-existing workspace state (see deviation 3), not widened by this choice.
3. **The workspace-run contract test panicked on rustls' provider auto-choice** — pre-existing, proven: `git worktree` at HEAD + `cargo tree -i aws-lc-rs --workspace` shows aws-lc-rs via hub-server's sentry (reqwest 0.13 → rustls-platform-verifier) at HEAD. A test binary has no main(), so the two TLS-dialing contract tests install the ring provider themselves (`crates/hub-core/tests/contract.rs:488` and `:627`, the hub-server/desktop/bridge mains' own boot line), and hub-core gains the matching `rustls` dev-dep. `-p hub-core` runs were always clean; only the feature-unified `--workspace` graph carries both providers.
4. **Two stale gate.rs tests re-baselined** (R-15's pattern applied to gate assertions): `every_hosted_route_is_in_a_gate_area` still expected the courier page's `/mt5/pair` among the ungated routes, and the CSP test still expected the default policy to carry the courier hash — both surfaces left with the phase-10 pairing revert (owner decision 2026-11-29). Both now assert the shipped reality: only the beacon is ungated; the default CSP is hash-free and equals index.html's.
5. **AC-5's bridge-side pipeline proof** — sentry 0.49's in-memory helper takes no options (`with_captured_events_mut` does not exist), so the test drives the exact `before_send` closure `init_sentry` installs; the live-ingest proof is AC-4's real event.
6. **Host env without restart** — `/etc/vtv/env` carries `RUSTRAK_DSN_MT5_BRIDGE` for the route's future binary; the running 0.3.2 hub ignores it, so no restart was needed (one lands at the release deploy).

## Deferred

None new. DEBT-053 flipped done (the discharge is the diff); DEBT-058 (hub-server's own reporting) untouched, scheduled 2026-12-15.

## Skill audit

| Expected | Invoked | Notes |
|----------|---------|-------|
| context-budget, i-have-adhd, ultracave, ponytail, antislop | yes | loaded at session start (AGENTS.md) |
| /paul-security | yes | guidance mode on the trust surface: config route joins the body-secret family (D-037), DSN as `Secret`, before_send scrubber, negative controls |
| /architect | plan | sketch consumed from the plan (pstack_stage: plan → APPLY ran in-session) |
| uxui design rows | n/a | no page changed; the plan's scope limits exclude the design-gate set |

## Reflect and RSI

Deferred to phase close (reflect: pstack) — 09-06 is not the phase's last plan (09-07 pending); the phase-09 reflect runs at the phase transition, per `unify-phase.md`'s `phase_reflect`.

## Close-out deltas (UNIFY 2026-11-29)

- rules: +0 new, **R-15 amended** (the enumeration half: a revert's UNIFY sweeps every test that enumerates the deleted surface — SPECIAL-FLOWS.md Session Rules)
- decisions: +0
- learnings: **+2 added** (L-070 the test-binary rustls provider install / no ureq-family deps in root-workspace crates; L-071 a revert re-baselines its enumerating tests), **1 bumped** (L-065 hits 2 — the own-workspace clippy refusal), 0 promoted, 0 removed (28 active ≤ the 30 ceiling)
- debt: **+1 added** (DEBT-062, artifact — commit the phase-09 surface, trigger event:phase-09-commit), **1 discharged** (DEBT-053)
- mnb graded from the files at UNIFY: red file carries the assertion failure (`!is_secret_authenticated("/api/me/mt5/paired/x/other")`), green file exit 0 — verdict PASS
- judge_rounds: 0 (unset in config) — not run

### Deferred Items (view of the store, 2026-11-29)

| Row | What | Trigger/hold |
|---|---|---|
| DEBT-047 | The owner host run on 103.93.92.204 (checkpoint) | hold until 2026-12-04, blocks phase-09-exit |
| DEBT-052 | The human-verify checkpoint (typed-code flow, re-baselined 09-05) | waits on the owner |
| DEBT-058 | hub-server's own Rustrak reporting + test event | scheduled 2026-12-15 |
| DEBT-062 | Commit the phase-09 surface | event:phase-09-commit |

**Open-risk: UNIFIED ≠ LANDED.** The whole 09-06 surface (hub-core config route + gate + env fields, mt5-bridge sentry/config fetch + tests, docs, and this bookkeeping) is uncommitted — `auto_commit: false`; DEBT-062's check holds until the phase-09 commit lands. Phase commit 6870567 also remains unpushed (R-12).

## Next-phase readiness

UNIFY 09-06 (reconciles deviations 1-6), then APPLY 09-07 (tray + updater UX Task 1b + the single 0.3.17 release shipping 09-05 + 09-06), then the phase commit → the phase-09 reflect (pstack). DEBT-047 still holds the phase-09 exit until 2026-12-04. Phase commit 6870567 remains unpushed (R-12).
