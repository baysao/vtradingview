# Phase Context

**Phase:** 09 — Bridge manager app (this context governs plan 09-05)
**Generated:** 2026-11-29 (discuss session; Route B resolved: continue inside the still-open phase 09)
**Status:** Ready for planning

## Goals

- Step 2 "Pair with your account" (`crates/mt5-manager/ui/index.html:192-205`, the
  `pair-dialog` at `:321-346`) collapses to **one always-visible inline input**: the 10-digit
  pairing code minted by the hub Settings "pair a bridge", `required`, plus one **Pair**
  button. No dialog, no "Pair with a code…" reveal button, no multi-field form.
- The dialog's other four fields are derived Rust-side — zero UI overrides (owner decision
  2026-11-29, "code only"):
  - Hub URL ← `bridge.env` `HUB_ORIGIN` (install.rs writes it, 10-03)
  - Bridge token ← `bridge.env` `BRIDGE_TOKEN`
  - Bridge URL ← `.bridge_tunnel` JSON's `url` (status.rs already reads it for `st-tunnel-url`)
  - Bridge label ← a default (plan decides: fixed `mt5-host` vs hostname)
- Side benefit: `BRIDGE_TOKEN` no longer enters webview JS (today the operator types it into
  the dialog and it crosses IPC).
- Inline derivation-failure errors: no `bridge.env` → "run Install or repair first"; no
  tunnel URL in `.bridge_tunnel` → "tunnel not up — check step 3".
- Ship as 0.3.17 (signed build, registry per-app layout, same release dance as 0.3.15/0.3.16).

## Approach

- The pair wire contract is untouched: `POST /api/me/mt5/pair` body `{code, label, url,
  token}` (`crates/mt5-manager/src/commands/pair.rs`, `PAIR_PATH`, `hub_origin()`'s
  https-only rule stays). Only the argument source changes: the Tauri command takes the code
  and derives label/url/token/hub from disk instead of receiving them from the dialog.
- UI: replace the dialog with an inline form in the step-2 section (code input + Pair
  button); keep the "Paired bridge" state row and the `pair-result` live line.
- Error paths keep the CommandError pattern: one LogDir line + one Rustrak event tagged
  `failure_kind` (owner rule, project vtradingview:mt-manager).
- Capability gotcha: if the command signature changes, `build.rs` AppManifest `.commands` +
  `capabilities/manager.json` + `tests/capability.rs` (list AND count) change together.

## Constraints

- D-037 pairing rules unchanged: body-secret auth, no cookie/Origin, https-only hub.
- The code stays expiring and single-use; a refused attempt still spends it — the dialog
  note's copy ("mint a fresh code after any error") moves inline.
- DEBT-052 re-baselines once more: the typed-code checkpoint now verifies this inline
  surface (the owner runs the real flow on the MT5 host).
- Phase-09 exit still holds on DEBT-047 (owner host run, until 2026-12-04); 09-03/09-04
  UNIFY happens after it — 09-05's UNIFY can ride the same session.
- PILE-UP rule: 21 non-discharged rows vs the 12 budget (debt.py 2026-11-29: overdue=0,
  scheduled=5, waiting=16), so this plan schedules at least one discharge; DEBT-059 (the
  LEARNINGS ceiling sweep) is the cheapest.
- Hub-side: `settings.js`/`settings.html` still carry stale "pairing link" copy from the
  reverted flow (unfiled cosmetic, named by the phase-10 security review's housekeeping
  list) — a one-line copy cleanup may ride along, nothing more.
- Dev-hub testing loses the dialog's URL override: acceptable per the owner decision; an
  env override can come later if a need appears.

## Open Questions

- Label default: fixed `mt5-host` vs hostname-derived.
- Command signature: code-only, or keep an optional hub override for tests (tests otherwise
  fake `bridge.env` / `.bridge_tunnel` paths)?
- Should Pair stay enabled before Install has run (error on submit) or disable via the
  probe dots until `bridge.env` exists?

## Additional Context

- Verification sketch: fresh host → Install or repair → Settings mints a code → type it
  into the inline input → Pair → the hub record shows the bridge with the derived URL and
  token → a wrong/expired code shows the spend note inline → the no-`bridge.env` case
  errors inline before any request.
- Ground truth read this session: `ui/index.html` step 2 (`:192-205`) + `pair-dialog`
  (`:321-346`); `pair.rs` contract (`:1-60`); `hub/settings.html:208` (`pairCode`) and
  `hub/settings.js:371`.

---

*This file is temporary. It informs planning but is not required.*
*Created by /paul:discuss, consumed by /paul:plan.*
