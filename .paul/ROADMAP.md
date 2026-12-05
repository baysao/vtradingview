---
description: "vtradingview: milestone and phase structure"
type: Roadmap
about: "vtradingview"
---

# Roadmap: vtradingview

## Overview

Move TradeX from a local Python hub to a hosted, multi-user service at `https://vtradingview.com`, with a
Rust (Axum) server, Google accounts that sync each user's work, and a Tauri 2 desktop shell. Brief:
`.paul/design/specs/vtradingview.md`.

## Current Milestone

**v0.3 Bridge platform**
Status: In progress
Phases: 2 of 3 complete (08 + 10; 09's exit holds on DEBT-047, the owner host run until 2026-12-04)

The bridge becomes a Rust binary distributed by mise, and a Tauri manager app on the MT5 VPS
installs, pairs (OTP from Settings), controls and monitors it. Deployment stays terminal-local:
the bridge keeps speaking MCP to the MT5 terminal's built-in MCP server; no third-party gateway
(MetaRPC/RustMT5 was evaluated 2026-11-26 and rejected as cloud-mediated). Q2/Q3/Q9, the page
texts and the v0.2 site promotion are explicitly deferred to the milestone after this one.

## Completed Milestones

<details>
<summary>v0.1 Hosted launch - 2026-11-25 (4 phases, 13 plans)</summary>

| Phase | Name | Plans | Completed |
|-------|------|-------|-----------|
| 01 | Rust workspace and hub-server parity | 3/3 | 2026-11-23 |
| 02 | Order flow in Rust | 3/3 | 2026-11-23 |
| 03 | Database and Google sign-in | 3/3 | 2026-11-24 |
| 04 | Public deploy | 3/3 | 2026-11-25 |

</details>

<details>
<summary>v0.2 Accounts everywhere - 2026-11-26 (3 phases, 12 plans)</summary>

| Phase | Name | Plans | Completed |
|-------|------|-------|-----------|
| 05 | Synced state | 4/4 | 2026-11-25 |
| 06 | Tauri desktop | 4/4 | 2026-11-26 |
| 07 | Per-user MT5 bridges | 4/4 | 2026-11-26 |

Full details: `.paul/MILESTONES.md`, archives: `.paul/milestones/`.

</details>

## Milestones

| Milestone | Phases | Goal |
|-----------|--------|------|
| v0.1 Hosted launch | 01 to 04 | the public site with live charts and Google sign-in |
| v0.2 Accounts everywhere | 05 to 07 | synced state, desktop app, per-user MT5 |
| v0.3 Bridge platform | 08 to 10 | Rust bridge via mise, Tauri manager app on the MT5 VPS, auto tunnel and callback pairing |
| v0.4 Commodity feed | 11 to 15 | MXV commodity contracts chartable; the smart tick cache; the biquote feed (gold/forex, REST); phase 14: the two-level theme model (3 system themes + the 4 MT5 schemes as chart-only overrides with `none`) + brand marks; phase 15: MXV on the smart cache (timeframe defect fixed) |

**Launch note:** the hosted site stays at v0.1.1; promoting it to the v0.2 build waits on the owner
rows (data terms Q2, trademark Q3, privacy text Q9 — DEBT-020/026; DEBT-013 and DEBT-018 are
discharged).

## Phases

| Phase | Name | Milestone | Plans | Status | Completed |
|-------|------|-----------|-------|--------|-----------|
| 01 | Rust workspace and hub-server parity | v0.1 | 3 (01-01, 01-02, 01-03) | Complete | 2026-11-23 |
| 02 | Order flow in Rust | v0.1 | 3 (02-01, 02-02, 02-03) | Complete (reflect deferred) | 2026-11-23 |
| 03 | Database and Google sign-in | v0.1 | 3 (03-01, 03-02, 03-03) | Complete | 2026-11-24 |
| 04 | Public deploy | v0.1 | 3 (04-01, 04-02, 04-03) | Complete | 2026-11-25 |
| 05 | Synced state | v0.2 | 4 (05-01..05-04) | Complete | 2026-11-25 |
| 06 | Tauri desktop | v0.2 | 4 (06-01..06-04) | Complete | 2026-11-26 |
| 07 | Per-user MT5 bridges | v0.2 | 4 (07-01..07-04) | Complete | 2026-11-26 |
| 08 | Rust bridge and mise distribution | v0.3 | TBD | Not started | - |
| 09 | Bridge manager app | v0.3 | 7 (09-01..09-07) | In progress (09-01/02 unified; 09-03/04 applied, exit held DEBT-047; 09-05..09-07 planned) | - |
| 10 | Auto tunnel and callback pairing | v0.3 | 4 (10-01..10-04) | Complete | 2026-11-29 |
| 11 | MXV commodity feed | v0.4 | 3 (11-01..11-03) | Planning (all 3 plans created 2026-11-30) | - |
| 12 | Smart tick cache | v0.4 | 2 (12-01..12-02) | Complete (owner checkpoint approved 2026-12-01) | 2026-12-01 |
| 13 | Biquote feed | v0.4 | 1 (13-01) | Complete | 2026-12-01 |
| 14 | MT5 chart schemes (patch) | v0.4 | 2 (14-01, 14-02) | Complete (14-01 superseded by 14-02; owner-approved) | 2026-12-02 |
| 15 | MXV on the smart cache | v0.4 | 15-01..15-09 | Applied in code, not closed (staging checkpoints open); catalog, access ranking and DNSE changes in 15-CHANGES.md | - |
| 16 | Hub-owned symbol catalog | v0.4 | 2 (16-01, 16-02) | Complete (16-01, 16-02 unified 2026-12-05; deployed 0.3.40 and 0.3.41); transition pending | 2026-12-05 |

## Phase Details

Every phase plan first applies the design-doc fixes in its **Gate** row. The findings come from the EGM
review in `.paul/design/reviews/vtradingview/` (owner concluded each stage with them open, 2026-11-23);
the proposed but unapplied fixes are in `goldfish_review_report.md`. A gate is cleared when the spec says
the right thing, not when the code does.

### Phase 01: Rust workspace and hub-server parity
- **Build:** Cargo workspace (`hub-types`, `hub-core`, `hub-server`), static allow-list, existing `/api/*`
  routes except order flow, `/ws` on port 8770, Deriv, Bybit and Binance feeds through FeedHub, log bus,
  `Procfile` + `scripts/dev.sh` (`hub` line), CI.
- **Accept:** a contract suite that diffs raw JSON (key sets and types, websocket `type` values and field
  sets) passes against `python hub/server.py` and `hub-server`; `/.env` is 404; one port only.
- **Gate: cleared 2026-11-23** (D-001, D-002, spec Phase 1 facts rewritten against the code). Was: E1 self-hosting decision, and with it the `mt5`, `arm`, `ws_port` fields
  (R14); websocket protocol kept as today's one subscription per socket or redesigned (R1, N1); per-IP
  socket limit that fits an 8-chart layout (R2); facts about today's server corrected: log ring 12,000
  (R7), logbus and feedlog parity (R8), `/api/health` clock offset and lag (R9), `/` serves
  `hub/index.html` (R11), restart and journal routes (R12); contract oracle is raw JSON, not
  deserialisation (R31, N4); crate list (R17); CI live-upstream rule (R30); clippy command (R29).
- **Risks:** upstream bans of CI and data-centre IPs; protocol drift breaking the frontend.

### Phase 02: Order flow in Rust
- **Build:** delta, footprint and session volume profile ports, Binance USD-M futures trade archives and
  REST trades, the candle-estimate fallback, golden fixtures.
- **Accept:** every fixture matches within the stated relative tolerance; numpy, pandas and pyarrow are no
  longer needed by the hub.
- **Gate: cleared 2026-11-23** (spec Phase 2 facts and items 16 to 18 rewritten against the code). Was: cache
  is parquet under `hub/.cache/binance/` and `hub/.cache/rest_trades/` (R5): new format and path or real
  parquet; `tpo.rs` removed or specified, TPO is browser-side (R6); weight budget and constants (R10);
  deterministic fixture capture, `XAUUSDT` mapping (R32).

### Phase 03: Database and Google sign-in
- **Build:** migrations (users, identities, sessions, desktop codes), pgsqlite `db` line, One Tap and
  redirect sign-in, sessions, admin gate (`/admin/*`), account deletion.
- **Accept:** first Google sign-in creates exactly one user, the second reuses it; CI green on pgsqlite
  and Postgres 17; non-admins get 404 on every `/admin/*`.
- **Gate: cleared 2026-11-23** (spec "Phase 3 facts and decisions"; D-010 to D-013). Was: CSRF approach (C1: derived token, or drop the token per N5 with `Origin` required); full
  column tables with types, indexes and cascades (R3); request and response shapes for every new route
  (R4); session slide, cookie MAC, key separation, issuer rule (R21); `AUTH_ENABLED` behaviour (R18);
  log panel polling gated on admin status (R13); `sync.js` not loaded before Phase 05 (R27).
- **Plans (2026-11-24):** 03-01 config, db, migrations; 03-02 auth and routes; 03-03 frontend sign-in,
  log panel gating, browser check. Contract: `phases/03-auth/03-ARCHITECTURE.md` (D-014 to D-017).

**Phase 03 exit (2026-11-24):** all three plans unified. 03-01 config, schema and the migration runner;
03-02 the auth module, gate and route tables; 03-03 the header control, avatar menu, delete dialog and the
gated log panel. Gates: `cargo test --workspace` 118 passed, fmt and clippy clean in both feature ways,
the browser check 66/66 with four mutations each red then restored, axe 0 violations both themes. The
dev db now binds loopback (`pgsqlite --host`, DEBT-011 discharged). Still open: the first green CI run
(DEBT-005), the real-Google round trip (DEBT-010, blocked on DEBT-013), and the owner's UI look.

### Phase 04: Public deploy
- **Build:** production host, Cloudflare Tunnel `tunnel` line, rate limits, CSP and security headers,
  backups and restore drill, licence and AGPL source notices, privacy page, TTFC beacon.
- **Accept:** live charts through the tunnel; the host has no inbound ports; restore drill done; AGPL
  source link live; TTFC visible on the admin panel.
- **Gate:** Risks & Mitigations section in the spec (C2); CSP string that keeps the inline scripts,
  Google Fonts, Vela Workers and GIS working, and rate-limit values (R19); feed cap counts symbols and
  reserves the default chart (C14, N2); TTFC defined once and persisted (C16); backup destination (R26).
  Launch blocked on Q2, Q3, Q9.
- **Plans (2026-11-24):** 04-01 deploy surface (ops/, tunnel line, load test, .txt ext) UNIFIED 2026-11-24;
  04-02 security + metrics (hashed per-page CSP, four rate buckets, TTFC beacon and admin read,
  reserved default-chart key, DEBT-003 reconnect) UNIFIED 2026-11-25; 04-03 pages, docs, spec C2,
  Python retirement UNIFIED 2026-11-25.

**Phase 04 exit (2026-11-25):** all three plans unified. 04-01 the deploy surface; 04-02 the
hashed per-page CSP, the four rate buckets, the TTFC beacon and the reserved default chart;
04-03 the public pages, the served gate runner, the docs and spec C2, and the Python retirement
(CI proves the Rust-only tree). Gates this phase: check-0402 60/60 (reconnect included),
check-0303 66/66 under the shipped CSP, gate_all 8/8 receipts, m1-m8 and m1-m4 mutations
red-then-green, fmt/clippy/tests green throughout. Still open for the launch: the owner commit
(DEBT-024), the host and the real drill (018/019), Q2/Q3/Q9 (plus 020/021/026), the first green
CI run (005) and the 1,000-socket load target (022).
  Contract: `.paul/runs/architect-0400/SYNTHESIS.md` (arena of 2, corrections measured in code).

### Phase 05: Synced state
- **Build:** migration 0002 `user_state`; `/api/me/state` reads and a versioned `PUT` with `If-Match`
  (409 carries the current value); a daily job expiring 30-day-old backups; `hub/sync.js` with the storage
  wrappers, the iframe channel, per-key debounce and conflict states; the sign-in merge (server wins, the
  local value kept as a restorable backup); the Q5 key inventory.
- **Accept:** a layout drawn signed-out appears after sign-in in a second browser; a concurrent edit is
  refused with 409 and nothing is overwritten silently; clashing keys produce a backup and Restore works;
  cross-user reads and writes are impossible.
- **Gate:** Vela key inventory first (Q5); merge finishes before the iframe loads, merge writes excluded
  from upload (N3); per-tab versions (N7); `tradexDrawFavs` and `tradexFavBar` decision (R16); delete,
  key-limit, backup-collision and offline cases (R23); copy deck and states (C7, C13).
- **Gate status (planning, 2026-11-25):** Q5 **cleared by measurement** — `hub/vela.html:148` passes
  `persist: false`, so no Vela workspace key is written; `vela:` stays as a placeholder prefix and
  `docs/vela-storage-keys.md` records the absence. N3/N7 decided in `05-ARCHITECTURE.md` (one writer per
  tab; versions cached at `vtv:ver:<key>`, never uploaded). R16 cleared: both `tradex*` keys are
  allow-listed exactly, no wildcard. R23's edge cases are 05-01 AC-7 (key limit), 05-03 AC-8 and AC-10
  (backup collision, offline) and 05-02 AC-7 (delete). C7/C13 states are 05-03 AC-4..AC-11. One spec fact
  was found wrong and is carried as **D-024**: the 1 MB value is unreachable behind the gate's
  300,000-byte body cap, so the limit is 256 KiB.
- **Plans (2026-11-25):** 05-01 storage (migration, S15..S21, `Auth::state_*`); 05-02 HTTP
  (`/api/me/state`, the contract table, the prune job, the gate-test fix for templated paths); 05-03 client
  (`sync.js`, the channel, the merge, the notices, the harness); 05-04 the phase's debt (hub.html under the
  gate set, the dev db, SOURCE.txt, the store writeback). 05-04 is wave 1 because 05-03's gate evidence over
  `hub.html` is impossible until that page passes.
- **Status: ✅ Complete 2026-11-25** — 4/4 plans applied and unified. Accept evidence: a signed-out
  layout appears in a second browser after sign-in (harness CUJ3/CUJ4); a concurrent edit 409s with
  both values recoverable (CUJ5, A17/A18 cases); clashing keys back up and Restore works (AC-8);
  cross-user reads impossible (05-02's 401-before-key-check ordering). Verification at close:
  check-0503 22/22, harness 19/19, gate_all 8/8 + receipts, check-0402 56/56, CHECK_0303=1 → 66/66,
  workspace 139 passed, fmt+clippy clean, phase-05 debt gate clear. Reflect panel: 20 accepted
  (3 code fixes A15-A17, D-026/D-027/D-028, L-037 validated, 5 new candidate rows); rsi: 1 experiment
  run and passed (L-037).

### Phase 06: Tauri desktop
- **Build:** `crates/desktop`, deep-link sign-in handoff, tray, capability lock-down, installers.
- **Accept:** the installed app signs in through the system browser and shows the same synced layout.
- **Gate:** how the page gets or avoids `desktop_key` (K4, N6, R25); webkit2gtk in CI (R27); signing (Q4).
- **Planned 2026-11-25** (4 plans, `06-ARCHITECTURE.md` is the contract). The gate is answered:
  **N6 chosen by the owner** — `start_sign_in` returns the in-memory `desktop_key` to the page and the page
  POSTs the existing `/auth/desktop/exchange`, so the server surface is unchanged; K4 (Rust navigating the
  webview to a new GET route) was rejected because a navigation reloads the page and destroys the key the
  one-time code is bound to. R25 (capabilities) resolved to **one** permission for the remote origin
  (D-029): the deep link is delivered by a Rust-side `eval`, which needs no ACL entry, so the spec's "two
  permissions" shrinks by one. R27 (webkit2gtk) is confined to a dedicated Linux CI job because the crate
  is its own workspace (D-030). Q4 (signing) stays open by design: the installer job ships unsigned betas
  and the new debt row is its trigger.
  Plans: 06-01 shell + capability + guard + tray · 06-02 deep-link handoff (warm, queued, cold start) ·
  06-03 `hub/auth.js` desktop branch + the four-state overlay + driver · 06-04 CI, installers, `docs/api.md`
  and `docs/desktop.md`, and the phase-06 debt writeback (including repairing DEBT-033's vacuous check).

**Phase 06 exit (2026-11-26):** all four plans unified. 06-01 the shell + capability + guard + tray
(16 tests, 2 mutations, live CDP pass — three live-only defects found and fixed); 06-02 the
`vtradingview://` hand-off (31 tests; m4 exposed a vacuous test then bit; warm, queued and cold
paths proven over the real OS protocol); 06-03 `hub/auth.js` desktop branch + the four-state
overlay (33 driver assertions over 12 served cases, 3 mutations red-then-green, gate receipts 8/8);
06-04 CI (`desktop.yml`, `ci.yml` fmt covers the crate) + unsigned tag installers + `docs/api.md` +
`docs/desktop.md` + the debt writeback (DEBT-033's vacuous check repaired with a negative control;
034/037 discharged; 036 Q4 and 038 first-push proof open). Checkpoint approved 2026-11-25: owner
looked at the window. Still open after the phase: DEBT-036 (Q4 signing, owner), DEBT-038 (first CI
push, agent), and the launch-waiting owner rows.

### Phase 07: Per-user MT5 bridges
- **Build:** bridge token and HTTPS mode, `mt5_bridges`, SSRF guard, bridge routes, settings screen.
- **Accept:** a real bridge streams candles for its owner; every SSRF case is refused; no other user can
  see or use the bridge.
- **Gate:** how bridges reach the symbol picker and the subscribe format (R24); start only after Phase 04
  has live users (Z5).
- **Planned 2026-11-26** (4 plans, `07-ARCHITECTURE.md` is the contract). R24 answered by proposed
  D-032: the ws subscribe JSON gains an optional `bridge` field (`source=mt5` without it keeps the
  Binance fallback, so D-009 parity and the anonymous surfaces hold); the bridge's `/symbols` answer is
  cached at every successful Test and merged into `/api/symbols` for the session owner only; live
  updates come from one server-side poller per (bridge, symbol, tf) long-polling `/wait`; failures
  surface the exact cause verbatim (CUJ 7); cross-user is 404; no new rate bucket. Proposed D-033 gives
  D-001's loopback-when-auth-off exception its mechanics: local mode reads `VTV_LOCAL_BRIDGE_URL` /
  `VTV_LOCAL_BRIDGE_TOKEN` as the implicit bridge `local`, which is also the served-test seam. 07-02
  schedules the phase's debt discharge (DEBT-032, DEBT-035); DEBT-039 (owner real-bridge uat) was filed
  at plan time and blocks phase-07-exit. Z5 confirmed satisfied at the plan approval 2026-11-26
  (the live site serves v0.1.1; owner approval).
  Plans: 07-01 bridge core (migration, crypto, guard, client) · 07-02 Python bridge hardening + user
  docs + debt discharge · 07-03 routes, symbols merge, bars + ws poller, suites · 07-04 settings
  screen, picker wiring, gates, served driver, owner checkpoint.

**Phase 07 exit (2026-11-26):** all four plans unified; the loop closed at 07-04's UNIFY with the
phase reflect (pstack panel: 8 accepted, 1 rejected, 2 backlog — L-024/L-029 validated at hits 3,
L-027 generalized, L-048..050 added, D-034 parallel_agents-false, R-12 automated-falsifiers-first,
DEBT-040/041 filed). The build is proven: 313 workspace tests exit 0, m1-m3 red-then-green (07-03),
a11y mutation red-then-green (07-04), gate receipts 8/8 x 5 pages including settings.html,
check-0704 14/14 served, the SSRF 17-case table green auth-on and auth-off, cross-user 404s,
logbus redaction proven by the ECHO fake. **The phase's accept is discharged: DEBT-039 done
2026-11-26** — the owner ran the real bridge on the MT5 host (Exness-MT5Real28), registered it in
Settings, and watched live XAUUSDm candles stream; the agent verified the public half through the
tunnel (health/bars/wait/symbols all 200, 358 symbols). /security-review --full ran at the
transition gate: no Critical/High, 2 Medium + 1 Low filed as DEBT-042. Also closed after the
milestone: DEBT-038 done (first-push CI green, both workflows).

### Phase 08: Rust bridge and mise distribution
- **Status: ✅ Complete 2026-11-26** — 3/3 plans unified (08-01 crate 21 tests; 08-02 served
  bridge 40 tests; 08-03 parity proven: 33/33 contract cases identical across plain + SSE passes,
  six mutations red-then-green, distribution wired, `bridge/mt5_bridge.py` retired). Phase commit
  `feat(08)` = 7317378. Deferred to phase 09's checkpoints: stale-session behavior on the real
  terminal, `time_ms` ms-digit confirmation, ONLOGON-vs-ONSTART, the mise leg's real install.
- **Build:** the Rust rewrite of `bridge/mt5_bridge.py` — MCP client (initialize handshake,
  session behind a lock, reopen-once on a dead session) to the MT5 terminal's built-in MCP
  server, the four HTTPS routes with identical JSON shapes (`/health`, `/symbols`, `/bars`,
  `/wait`), bearer-token auth with constant-time compare, one shared poller per symbol+tf,
  20 s long-poll, server-time offset state file, UTC everywhere. Release binary distributed
  through a mise registry entry (GitHub releases), so the VPS install is `mise install`.
- **Accept:** a contract suite diffs the Rust bridge's four routes against the running Python
  bridge (phase 01's pattern) and passes; the Python file retires after parity.
- **Research: Likely** — the MCP client is a reimplementation of the five tools the Python
  bridge calls (get_time_information, get_chart_history, get_chart_ticks_history,
  get_marketwatch_symbols, get_trading_account_info); session/SSE handling details come from
  `bridge/mt5_bridge.py`, the live oracle.
- **Depends on:** Phase 07 (the bridge surface D-032 froze is the compatibility contract).

### Phase 09: Bridge manager app — In progress (09-01 UNIFIED 2026-11-26; 09-02 and 09-03 next)
- **Build:** a second Tauri app (the v0.2 desktop shell stays as is) running on the MT5 VPS as a
  local control panel wrapping mise and the other CLIs (cloudflared, schtasks):
  **Install** — set up or repair the stack on a fresh VPS: mise tools, bridge binary, cloudflared,
  the two AT-STARTUP scheduled tasks, the named Cloudflare tunnel (absorbs DEBT-043).
  **Register/unregister with OTP** — Settings mints a short-lived single-use session-scoped code;
  the app submits it with the bridge URL and BRIDGE_TOKEN over HTTPS to a new pairing endpoint;
  unregister works from either side; the `bridge-registration.txt` console handoff dies.
  **Control** — start/stop/restart bridge and tunnel services. **Status** — tunnel state, bridge
  /health, reachability as vtradingview.com sees it. (09-06 added: the config API
  `POST /api/me/mt5/paired/{id}/config` serves dynamic app config — first payload the bridge's
  Rustrak DSN — so DSN rotation needs no app release; the bridge reports errors to its own
  Rustrak project, DEBT-053 discharged.)
- **Accept:** a fresh VPS reaches a registered, streaming bridge using only the app plus the
  code shown in Settings; unregister from either side removes the bridge; status matches reality.
- **Gate:** OTP pairing must not weaken D-032's auth (codes expiring, single-use, session-scoped;
  URL + token over HTTPS only); the app's own capabilities stay as locked down as the v0.2 shell's.
- **Depends on:** Phase 08 (the binary it installs and controls).

### Phase 10: Auto tunnel and callback pairing
- **Build:** the manager auto-runs the no-login cloudflared quick tunnel, parses the assigned
  `https://*.trycloudflare.com` domain from its output (the v0.3.5 reader-thread plumbing; the
  named-tunnel login UX it fed is retired), and re-announces every new domain with the held
  BRIDGE_TOKEN so the server's bridge record always matches the running tunnel. Settings mints
  a callback URL with the token embedded that replaces the OTP: clicking it on the VPS
  redirects to the manager's own deeplink scheme, and with no browser the user pastes it into
  the panel (input hidden behind a button) where the app fetches and verifies it.
- **Accept:** a fresh pair completes with no browser through the paste path; killing cloudflared
  auto-restarts the tunnel and the hub keeps streaming on the new domain; revoke works from
  either side; every new error path captures a Rustrak event.
- **Gate:** the callback token obeys D-037 (expiring, single-use, session-scoped) and is
  redacted from server logs; the manager's own deeplink scheme plus OS protocol registration;
  capability ACL updated in build.rs, manager.json and capability.rs together.
- **Context:** full discussion in `.paul/phases/10-auto-tunnel-pairing/CONTEXT.md` (bore
  explored and rejected 2026-11-28: unencrypted data plane, no mapping API).
- **Plans (2026-11-28):** 10-01 the hub pairing surface (courier page /mt5/pair, announce route
  POST /api/me/mt5/paired/{id}/announce, Settings shows the callback URL) · 10-02 the bridge
  owns its tunnel (cloudflared child supervisor + announce loop behind seams, parity untouched)
  · 10-03 the manager (bridge-only install, deeplink + paste pairing, the login UX trio
  retired) · 10-04 the phase debt (DEBT-042 + DEBT-040). Contract: the arena synthesis at
  .paul/runs/architect-1000/ (candidate B base, A's grafts); the callback URL wraps the
  existing 10-digit code in the /mt5/pair#c= fragment.
- **Depends on:** Phase 09's manager app (shipped through v0.3.6); does not wait on DEBT-047.
- **Complete 2026-11-29:** 10-01..10-04 applied + unified (the pstack reflect + the whole-diff
  security review ran; no Critical/High; dispositions in DEBT-057/058/060). Deviation worth
  reading later: the callback-URL pairing shipped in 10-01/10-03 and was REVERTED by the owner
  mid-phase to the typed 10-digit code (Settings shows the code, the manager types it) — 10-01's
  summary describes a surface that no longer exists, and the owner's checkpoint (DEBT-052) was
  re-baselined to the shipped flow.

### Phase 11: MXV commodity feed — Planning (plans created 2026-11-30)
- **Build:** `crates/sync-commodity` (Rust, 5th root-workspace member): FireAnt documented
  REST API client (api.fireant.vn — login + programmatic refresh, DISCOVERY.md
  MEDIUM-HIGH), the pinned 44-code→29-chain mapping, Redis writes (mxv:bars/quote/meta).
  Then the hub: source=mxv in /api/symbols, ws subscribe + bars/wait reading Redis only,
  DEBT-060's ws Origin guard discharged in the same surface. Then the host: Redis +
  sync-commodity as mise-managed units on 14.225.216.12, Rustrak project
  `vtradingview:sync-commodity`, live chain verified.
- **Accept:** a chart on vtradingview.com draws an MXV code's candles; the 15 micro/mini/
  nano codes alias their base chain's stream.
- **Multi-account:** SYNC_FIREANT_ACCOUNTS = "user1:pass1|user2:pass2" (round-robin per
  chain; DEBT-063 owner input).
- **Context:** .paul/phases/11-mxv-commodity-feed/CONTEXT.md + DISCOVERY.md.
- **Plans (2026-11-30):** 11-01 the sync service (wave 1) · 11-02 hub source=mxv +
  DEBT-060 (wave 2, consumes 11-01's Redis contract) · 11-03 host deploy + DEBT-041/049
  sweep + the owner checkpoint (wave 3).
- **Depends on:** nothing in-flight; phase-09 close-out (DEBT-062/047) proceeds in parallel.

### Standing note on inherited debt
DEBT-040/041 were filed with `phase:08` anchors before this milestone existed; their anchors
now collide with Phase 08 (Rust bridge) and must be re-pointed at milestone creation. They are
NOT absorbed by v0.3. DEBT-043's `owner-wants-permanent-bridge` event fires with Phase 09 (the
app's install function IS the permanent bridge), so its discharge moves into this milestone.
Q2/Q3/Q9 and DEBT-020/026 (launch decisions), DEBT-014, DEBT-036, DEBT-006/008/010, DEBT-012
stay outside v0.3.

---
*Roadmap created: 2026-11-23*
### Phase 12: Smart tick cache (added 2026-11-30)

- **Goal:** every bar the hub touches (deriv, bybit, binance, mt5-bridge)
  lands in Redis (bars:{source}:{tf}:{symbol}, tf-sized caps, ts-dedupe) and
  charts read Redis first; upstream failures degrade to stale candles, never
  a 502. Trigger: the cryETHUSD 502s (Deriv's ticks_history_expensive rate
  limit + the limit=10000 passthrough).
- **Plans:** 12-01 the Redis bars layer (writer/reader/clamp) · 12-02 wiring
  (/api/bars + ws history + /api/status metrics) + host deploy + checkpoint.
- **Context:** .paul/phases/12-smart-tick-cache/CONTEXT.md.
- **Depends on:** the host's Redis unit (11-03) — running.
- **Complete 2026-12-01:** 12-01..12-03 applied + unified; the owner
  APPROVED the checkpoint; the cache + the shared ring + HUB_SYMBOL_MAP
  live on vtradingview.com (hub v0.3.8).

### Phase 13: Biquote feed (added 2026-12-01)

- **Goal:** a fourth free feed, `biquote` (https://biquote.io): REST-only
  OHLC for 2,093 symbols (gold, forex, crypto, commodities, indices,
  stocks) with no API key — the spot-gold/forex use case the free feeds
  miss. Served through the phase-12 Redis cache
  (`bars:biquote:{tf}:{symbol}` + the shared ring): stale-on-error and
  restart-proofing inherited.
- **Plans:** 13-01 the whole source (client + pinned catalog + hub-side
  poller + ws/bars/symbols wiring) · DEBT-057/058 discharge · gates + host
  deploy + the owner checkpoint.
- **Complete 2026-12-01:** 13-01 applied + unified; the owner checkpoint
  APPROVED (live XAUUSD M1 candles; the picker chip green). Deployed as
  hub v0.3.11 (0.3.9/0.3.10 were taken); two live-found bugs fixed en
  route (Bar.time seconds; tickVolume serde rename); the status-lights +
  instrument-join gap the checkpoint caught, fixed in the same deploy.
  8 deviations in 13-01-SUMMARY; DEBT-064 filed (vela gates, pre-existing).
- **Owner decisions (CONTEXT.md):** full catalog; the hub polls (no new
  service); ~5 s freshness with the rate limits MEASURED first; volume =
  tickVolume.
- **Context:** .paul/phases/13-biquote-feed/CONTEXT.md.
- **Depends on:** the host's Redis unit (11-03) + the cache layer (12) —
  both running.

### Phase 14: MT5 chart color schemes (patch on v0.4, added 2026-12-01) — COMPLETE (2026-12-02)

- **Goal:** the two-level theme model (owner direction 2026-12-02, superseding
  14-01): the three stock themes (Graphite & amber, Pure black, Light) are the
  SYSTEM choice for the hub shell, restored as the original three-button row;
  the four MT5 color schemes (fresh port of branch 503917d's theme.js block)
  are a CHART-canvas-only override in a separate button-triggered dropdown
  with `none` (chart follows the system theme). Fresh default: Light + none.
- **Plans:** 14-01 shipped the superseded grouped-dropdown surface (v0.3.12
  live); 14-02 is the corrective plan that replaces it with the two-level
  model (presets kept verbatim, dual-field settings with migration, gates +
  owner checkpoint re-anchored).
- **Context:** .paul/phases/14-mt5-chart-schemes/CONTEXT.md.
- **Owner decisions (CONTEXT.md):** fresh port, not cherry-pick; patch on
  v0.4; system/chart split; 3 buttons + dropdown with `none`; fresh default
  Light + none; 14-01 superseded, not revised in place.
- **Out of scope:** any TradingView design-system surface; DEBT-064/065
  (engine gate failures, scheduled 2026-12-31); per-line price-line theming.

### Phase 15: MXV on the smart cache (added 2026-12-02) — Applied in code (9cc1f58); not closed, staging checkpoints open (see 15-CHANGES.md)

- **Goal:** MXV commodity bars go through the Phase 12 Redis smart cache (`redis_bars`, key
  `bars:mxv:{tf}:{code}`) with the same Fresh/Stale/Miss semantics, stale-on-error and
  `/api/status` counters as the other sources. Fixes a live defect: `bars_mxv` parses `tf`
  and discards it, so every timeframe returns the same 500-candle ring.
- **Plans:** 15-01..15-09 (see phases/15-mxv-smart-cache/). 15-01 code complete; 15-02 applied except AC-2; 15-03..15-08 applied in code; staging checkpoints not run. Changes after the plans: 15-CHANGES.md.
- **Context:** .paul/phases/15-mxv-smart-cache/CONTEXT.md (open questions: timeframes FireAnt
  serves, freshness thresholds, cutover window, metric names).
- **Depends on:** Phase 11 (the sync writer and `mxv:*` keys), Phase 12 (the cache layer).
  DEBT-063 (owner FireAnt credentials) gates a live verification run.

### Phase 16: Hub-owned symbol catalog (added 2026-12-04): unified 2026-12-05, transition pending

- **Goal:** the hub owns the symbol catalog. It collects every source's list itself and writes
  the Redis `symbols:*` sets (the bash collectors are retired), and every `/api/bars` and `/ws`
  request is checked against that catalog before any cache read, demand write or upstream call.
- **Plans:** 16-01 the hub-owned catalog (collector, bundled DNSE list, bash retirement) · 16-02
  catalog-gated requests (REST and ws refuse an unlisted `(source, symbol)` and name the cause).
- **Owner decisions:** the dnse list is a bundled curated JSON (option-b, 2026-12-04); "all source
  need catalog list, based on it built search bar with group. client request only symbol listed
  in search bar" (2026-12-04T08:21+07:00); G1 to G5 were not decided by the owner and stand as
  the defaults recorded in 16-02-PLAN.md.
- **Context:** .paul/phases/16-hub-symbol-catalog/CONTEXT.md.
- **Depends on:** the host's Redis unit (11-03) and the shared bar cache (phase 12, 15-18).
- **Unified 2026-12-05:** 16-01 and 16-02 applied, deployed (vtv 0.3.40, 0.3.41) and unified.
  Production: a listed request per source answers 200, an unlisted one 404 with the exact text,
  0 refusals over the 10,220 offered tickers. Open rows from this phase: DEBT-118 to DEBT-125.
  Transition pending.

---
*Roadmap created: 2026-11-23*

*Last updated: 2026-12-05 phase 16 unified (16-01, 16-02; transition pending). 2026-12-03: phase 15 changes recorded (15-CHANGES.md); phase 15 plans applied in code, not closed. Phase 14 COMPLETE (14-02 two-level model landed, owner-approved, unified; 14-01 superseded). Milestone v0.4 reopened for 15; 11-14 done.*
 (10-01..10-04 applied + unified; the reflect ran; DEBT-047 still holds phase 09's exit)*
