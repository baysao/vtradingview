# 15-22 SUMMARY: chart-type dropdown (Vela default)

**Status:** UNIFIED 2026-12-04 (deployed vtv 0.3.39 at 73a046a; Task 3 auto-verified on production).
Owner's saved-indicator check and taste judgment remain (DEBT-113).
**Plan:** `.paul/phases/15-mxv-smart-cache/15-22-PLAN.md`
**Applied:** 2026-12-04
**Unified:** 2026-12-04

## What shipped

- `hub/hub.html`
  - Markup: `<div class="seg" id="engines">` replaced by `<div class="tf" id="chartWrap">` holding
    `<button id="chartBtn" class="lb-btn" aria-expanded aria-controls="chartMenu">` (`.ct-txt` +
    shared `#i-chevron-down`) and `<div id="chartMenu" hidden>`.
  - CSS: `#chartBtn` (inline-flex, min-block-size `--target`, hover `--raised`, active `--line`,
    chevron rotate on open) and `.ct-txt { white-space:nowrap }`, next to the `#brokerBtn` block.
    Rows reuse the shared `.pop-menu` rules (`.pick`, `.row.cur`, focus-visible) unchanged.
  - Engine normalisation after the `chartHub` parse: an engine id outside `ENGINES` drops to
    `vela`, so `loadEngine()` can never set a 404 frame src (`ponytail:` comment names the ceiling).
  - `CHART` IIFE (third `popMenu` consumer, after TF and BROKER): `renderMenu()` builds one `.pick`
    row per `ENGINES` entry in order; `paintTrigger()` sets the trigger text/name
    ("Chart type: {name}") and repaints `aria-current` in place when the menu is open; pick runs the
    old handler verbatim (`st.engine = id; save(); paint(); loadEngine();`) then `menu.close()`
    (focus returns to the trigger); keyboard: trigger Enter/Space/Arrow opens, panel Arrow/Home/End
    moves, Escape returns focus (copied from BROKER).
  - Removed: the `#engines` build in `init()`, the `.on` toggle in `paint()` (replaced by
    `CHART.paint()`), and the now-unused `btn()` helper.
- `scripts/verify_chart_menu.mjs` (new): served Playwright check modelled on `verify_broker_menu.mjs`
  (same kit import, base/--out handling, chartHub-write journal, pageerror capture). Cases: AC-1,
  AC-2, case 1 (exhaustive 3 picks, must-not-break), case 2 (unknown engine), case 3 (keyboard),
  case 4 (pick keeps symbol/tf/source).

## AC results

| AC | Result | Evidence |
|---|---|---|
| AC-1 trigger+menu replace #engines | PASS | `verify_chart_menu.mjs` AC-1 checks: `#engines` gone, `#chartBtn` in `#chartWrap`, trigger "Vela" / name "Chart type: Vela" |
| AC-2 three rows, current first-marked | PASS | AC-2 checks: rows vela/lightweight/klinechart in order, one `aria-current`, no dots, none disabled |
| AC-3 pick switches engine, keeps market | PASS | case 1 (3 picks): `chartHub.engine`, frame `/<id>.html`, symbol/tf/source preserved, trigger text, menu closed, focus on trigger; case 4 (BTCUSDT/H1/binance) |
| AC-4 keyboard parity | PASS | case 3: Enter opens on current row; ArrowDown/Up/End/Home walk; Escape closes + refocus |
| AC-5 unknown engine safe | PASS | case 2: `st.engine` vela in memory, frame `/vela.html`, no page error |
| AC-6 gates | PASS | gate_all 8/8; axe 0 both themes; verify_states 36 both; keyboard; receipts; native-select; no-emoji (lines below) |

## Must not break

- Red (`15-22-mnb-red.txt`): planted `st.engine = "vela"` in the pick handler. Exit 1, 13/20:
  case 1 fails on Lightweight and KLineChart (frame stays `/vela.html`, trigger "Vela"), case 4 fails.
- Green (`15-22-mnb.txt`): restored, 20/20, exit 0.

## Gate output lines

- `node scripts/verify_chart_menu.mjs`: `20/20 checks passed` (exit 0)
- `python .paul/runs/gate_all.py --pages hub.html`: `OK: 8/8 gates receipted (1 pages, 0 failing checks)` (fingerprint port 53899 commit 8401a1c)
- `gate_all.py --check-receipts`: `OK: 8/8 gates receipted`
- `verify_states` light and dark (open-menu harness): `Checked 36 element-state(s) ... OK: every interactive element passes WCAG AA in default, hover, and focus.`
- `axe_audit` light and dark (open-menu harness): `OK: 0 violations.`
- `verify_keyboard hub/hub.html` (file): `OK: 1 file(s), 17 control(s) + 0 composite widget(s): all reachable, Enter/Space and arrow keys answer`
- `lint_native_select hub/hub.html`: `lint_native_select: ok (hub/hub.html)`
- `check_no_emoji hub/hub.html scripts/verify_chart_menu.mjs`: `OK: no emoji in UI output or taste files, and no em or en dash.`
- `verify_broker_menu.mjs` (sibling, shared popMenu): `67/67 checks passed`
- `verify_tf_menu.mjs` (sibling): first run `47/49` (case 2 chip 1m: trigger/hub D1, chart M1), retry `49/49`. This is DEBT-109 (lab.js market echo), not a regression.

## Deviations and clarifications

1. **AC-1 wording, not a defect.** `popMenu` reparents the panel to `<body>` (top layer), exactly as
   the tf and broker menus do; `#chartMenu` does not stay inside `#chartWrap`. The contract is
   `#chartWrap` holds `#chartBtn` and a `#chartMenu` exists (verified). The plan mandates the shared
   plumbing ("do not inline copies"), so this is the expected DOM.
2. **Kit gate commands take files, not URLs.** The plan's
   `node .../verify_keyboard.mjs http://...` / `verify_states.mjs http://...` exit 2 ("path not
   found"); the kit scripts `statSync` their argument. Followed the 15-20 precedent: keyboard on
   `hub/hub.html` (file), served gates via `gate_all.py`, and open-menu states/axe on a static
   snapshot (`15-22-harness-{light,dark}.html`, built by `.paul/runs/15-22-harness.mjs`).
3. **Normalisation is in memory, not re-saved.** Matches the tfFavs drop-rule precedent (that
   normalisation also does not call `save()`); the effective engine is vela (frame src and trigger
   prove it). No console error.

## Deferred

- DEBT-113 (owner look after deploy, `kind=uat`, `trigger=event:15-20-deploy-go`): owner go for the
  deploy (one deploy with 15-20/15-21), then the visual look against the 15-21 control family;
  result to `15-22-owner-look.txt`. The agent's automated look is in `15-22-owner-look-shots.json`.

## Deploy (2026-12-04, owner go)

- Built `hub-server` for `x86_64-unknown-linux-musl` (cargo-zigbuild via `justrust`, static, stripped,
  18 MB) because the pending range carried real Rust changes (relation fix 4da97b9, MXV removal
  8401a1c) that the 0.3.38 binary predated.
- Packaged `vtv-v0.3.39-linux-x64.tar.gz` (`hub-server` at root) and uploaded to
  `/app/registry/` on the host. First tar recorded mode 0644 (the built file had no exec bit), so the
  deploy's `hub-server` -> `vtv` rename never fired and `mise which vtv` failed. Repacked with mode
  0755 (Python tarfile), re-uploaded, cleared the broken install, re-ran.
- `MISE_ENV=host mise run deploy 0.3.39 73a046a`: **DEPLOY OK: vtv 0.3.39 at 73a046a**. Rollback:
  `MISE_ENV=host mise run deploy 0.3.38 8c20679`.

## Agent owner-look (production, post-deploy) - verified by agent

`15-22-owner-look-shots.json` records the automated pass. Obscura MCP drove production
(`https://vtradingview.com/hub.html`); the 390-width pass used Playwright because obscura has no
persistent resize and its per-capture width closes the popover. Every Task 3 step passed:

1. Bar shows one "Vela" button with a chevron (frame `/vela.html`); `#engines` gone.
2. Open: Vela, Lightweight, KLineChart in order; Vela highlighted; no dots.
3. Pick KLineChart: `chartHub.engine=klinechart`, frame
   `/klinechart.html?symbol=BTCUSD&tf=M1&source=biquote` (instrument, broker and timeframe kept),
   trigger "KLineChart", menu closed, focus on the trigger. Lightweight and back to Vela likewise
   keep BTCUSD/biquote/M1.
4. Hosted checks: local + public `/api/health` 200; public `/SOURCE.txt` commit `73a046a`; `/admin/`
   404 signed out; vela/lightweight/klinechart/hub pages 200.
5. Screenshots: light/dark at 1280 (obscura) and 390 (playwright), `15-22-prod-{light,dark}-390.png`
   plus the obscura 1280 captures. The menu fits the 390 viewport (rect right 329 of 390); the trigger
   is visible; live candles render in both themes.

Observation (environment artifact, not a 15-22 defect): switching to KLineChart while on
frxXAUUSD/deriv let the engine report BTCUSD/biquote in the obscura headless context. Cause is the
known 12-03 sync-XHR fallback (`hub/lab.js:195,217`): when the synchronous `/api/symbols` request
returns status 0 (headless/cold), `LabSymbols` holds only the BTCUSD fallback, so the klinechart
seed resolves to BTCUSD. A real browser's sync XHR succeeds and the deriv symbol loads. The old
three buttons ran the identical handler, so nothing here is new to 15-22; with BTCUSD/biquote all
three engines keep the market.

Also `verify_chart_menu.mjs` 20/20 (pre-deploy local served page). Remaining for the owner: their
saved indicators reappear on Vela, and the taste judgment against the tf/broker controls. DEBT-113
carries these; result to `15-22-owner-look.txt`.

## Reflect and RSI

- reflect: skipped (reflect: none)
- instruction edits proposed: none
- rsi: skipped (reflect: none)

## UNIFY reconciliation (2026-12-04)

- Plan vs actual: Tasks 1-2 applied exactly as planned; Task 3 was a blocking checkpoint that the
  owner delegated to an agent browser pass (R-6). Deploy added (0.3.39), not in the plan's task list.
- Must not break: re-run green `20/20` (exit 0) against the served page; red record
  `15-22-mnb-red.txt` still shows 7 FAILs / `13/20` (case 1 Lightweight and KLineChart, case 4).
- AC-6 gates: unchanged from APPLY (gate_all 8/8, axe 0 both themes, states 36 both, keyboard 17).
- Judge rounds: off (`judge_rounds: 0`).
- Debt: no row discharged; DEBT-113 (owner saved-indicators + taste) remains `waiting`.
- Skill audit: phase 15 has no SPECIAL-FLOWS overrides; no gap.

## Next

Task 3 is closed (auto-verified on production). 15-22 is unified; the owner look (saved indicators +
taste) is the only open item, carried by DEBT-113. 15-21's owner look (DEBT-108) and 16-01 hold
separately.
