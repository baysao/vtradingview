# 15-22 SUMMARY: chart-type dropdown (Vela default)

**Status:** APPLIED (Tasks 1-2). Task 3 (checkpoint:human-verify) waits on the owner's deploy go,
shared with the pending 15-20/15-21 work. DEBT-113 carries it.
**Plan:** `.paul/phases/15-mxv-smart-cache/15-22-PLAN.md`
**Applied:** 2026-12-04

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

## Agent owner-look (pre-deploy, local served page) - verified by agent

`15-22-owner-look-shots.json` records the automated pass. Obscura MCP was requested but its SSRF
guard refuses loopback ("Access to private/internal IP address 127.0.0.1 is not allowed"), so the
repo rule's fallback applied: Playwright MCP drove the served page. Every Task 3 step passed:

1. Bar shows one "Vela" button with a chevron where the three engine buttons were (frame `/vela.html`).
2. Open: Vela, Lightweight, KLineChart in order; Vela highlighted; no dots.
3. Pick KLineChart: `chartHub.engine=klinechart`, frame
   `/klinechart.html?symbol=frxXAUUSD&tf=M1&source=deriv` (instrument, broker and timeframe kept),
   trigger "KLineChart", menu closed, focus on the trigger.
4. Switch back to Vela: frame `/vela.html`, same market, trigger "Vela". (Saved-indicator
   reappearance needs the owner's own indicators; this fresh context had none.)
5. Screenshots light/dark at 1280 and 390 (`15-22-mcp-{light,dark}-{1280,390}.png`): the menu fits the
   phone viewport, matches the tf/broker controls, live candles render.

Also `verify_chart_menu.mjs` 20/20. Remaining for the owner: the deploy go (with 15-20/15-21), the
hosted checks after deploy (`/api/health` 200, `/admin/` 404 signed out, engine pages 200), their
saved indicators on Vela, and the taste judgment. DEBT-113 carries these; result to
`15-22-owner-look.txt`.

## Next

Task 3 is a blocking checkpoint: the owner's deploy go (with 15-20/15-21), then the look. UNIFY for
15-22 runs after that. Nothing else in the plan is open.
