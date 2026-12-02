---
phase: 14-mt5-chart-schemes
plan: 01
type: Summary
about: vtradingview
---

# 14-01 SUMMARY: the four MT5 chart schemes are live as presets

## Landed state (2026-12-02)

The plan's code landed before this APPLY session closed the PAUL loop:

- `fe8cec2 feat(14): the four MT5 chart schemes as presets - grouped dropdown, hollow rising candles, transparent grid`
- `eb41e78 chore(14): rollout recorded - v0.3.12 live on vtradingview.com`

`hub/theme.js` carries seven presets. The four MT5 presets are
`mt5-green-on-black`, `mt5-yellow-on-black`, `mt5-black-on-white` and
`mt5-color-on-white`. `HubThemeApply` honors each preset's `upVol`,
`downVol` and `lines[]` instead of deriving them. `HubSettingsLoad` falls
back to `mt5-color-on-white`. `hub/hub.html`'s `renderSettings()` replaces
the preset button row with a button-triggered ARIA listbox: two group
headers, "White background" then "Black background", with full keyboard
parity.

This APPLY session did not re-land the feature. It closed the loop:
fresh gate receipts, an R-6 browser pass, two regression fixes found by
that pass, one debt row, and this record.

## Acceptance table

| AC | Verdict | Evidence |
|----|---------|----------|
| AC-1 four MT5 presets, exact values | PASS | `node` sanity check: 7 keys, 4 `mt5-*` keys present, default `mt5-color-on-white`. Served browser pass: selecting `mt5-green-on-black` put `up=#00ff00` and `lines=["#00ff00","#778899","#ff0000","#00c000"]` into the frame's `HubTheme`, proving the override path. Note the `grid` deviation below. |
| AC-2 grouped dropdown, white first | PASS | Served DOM: trigger `button[aria-haspopup=listbox]` labeled `MT5 Color on White`, `aria-expanded=false`; `ul[role=listbox]` with group headers `White background` then `Black background`, seven options in the AC order, `aria-selected=true` on the current preset. No native `<select>` for the preset control. Keyboard: Enter and Space open, ArrowUp/Down move, Home/End jump, Escape closes and restores focus, `aria-expanded` toggles with `hidden`. Screenshot: `14-01-dropdown-open.png`. |
| AC-3 default is Color on White | PASS | Browser pass: cleared `localStorage`, reload, `HubSettingsLoad().preset=mt5-color-on-white`, frame `bg=#ffffff`, `up=#26a69a`. Garbage preset `not-a-real-preset` also falls back to `mt5-color-on-white`. Saved preset wins. |
| AC-4 applies live and persists | PASS | Keyboard selection of `mt5-green-on-black` wrote `chartHubTheme.preset=mt5-green-on-black`, updated the trigger label and `aria-selected`, closed the popup and restyled the frame in the same turn. Reload kept the stored preset, the trigger label and the frame theme. |
| AC-5 gates stay green | NOT MET AS WRITTEN | `hub.html` is 8/8 green. All three engine pages fail 7 of 8 gates each. The failures are pre-existing and structural, not phase-14 regressions: `fe8cec2`'s diffs to those files were 4, 6 and 10 lines of hollow-candle and grid handling with no hex or font-size changes. Recorded as `DEBT-064` (vela, already scheduled) and new `DEBT-065` (lightweight, klinechart). See the gate table below. |

## Gate run (fresh stamps, 2026-12-02T02:04:53Z)

Runner: `python .paul/runs/gate_all.py --pages hub.html,vela.html,lightweight.html,klinechart.html`
Stamp: commit `eb41e78`, port `32561`, static `00fc930e5e39`, started
`2026-12-02T02:04:53Z`. Bare exit `GATE_EXIT=1`, 21 failing checks.

| Gate | hub.html | vela.html | lightweight.html | klinechart.html |
|------|----------|-----------|------------------|-----------------|
| verify_states | pass | FAIL | FAIL | FAIL |
| axe_audit | pass | FAIL | FAIL | FAIL |
| measure_render | pass | FAIL | FAIL | FAIL |
| lint_intent | pass | FAIL | FAIL | FAIL |
| verify_responsive | pass | FAIL | FAIL | FAIL |
| lint_hardcodes | pass | FAIL | FAIL | FAIL |
| validate_tokens | pass | pass | pass | pass |
| design_lint | pass | FAIL | FAIL | FAIL |

`python .paul/runs/gate_all.py --check-receipts` printed `1/4 pages
receipted` for seven gates and `4/4` for `validate_tokens`, then
`FAIL: receipt set incomplete`, bare `CHECK_EXIT=1`. No stale or
foreign-stamped receipts remain; the 21 failures are the recorded engine
rows only. Per R-9 the engine pages stay in the page list; they were not
dropped to make the receipt check green.

Engine failure shapes: vela 8 covered focusables, 258/95px overflow at
320px, 13px/11px text, "FR" at 2.79 contrast; lightweight 1 unnamed
focusable, 168px overflow, 11px status text; klinechart 6 unnamed
focusables, 620/172px overflow, 11px status text and a 3:1 ratio on "1m".

## Must-not-break

Planted defect (invert preset validation in `HubSettingsLoad` so a saved
MT5 preset falls back to `graphite` and ignore `t.lines`/`t.upVol`) red:
`14-01-mnb-red.txt` prints `RED RUN CONFIRMED: true - preset: graphite`.
Restored green: `14-01-mnb.txt` prints
`GREEN RUN: true - preset: mt5-green-on-black upVol: #32cd32`.

## Two regressions found and fixed in this APPLY session

1. **hub.html:539 hardcoded hex**. `fe8cec2` added
   `i.value = canHex ? t[key] : "#000000"` to let the color picker tolerate
   the presets' `grid: "transparent"`. That is one hardcoded value and
   failed `lint_hardcodes`. Fixed by leaving the input unset when the theme
   value is not a hex: `<input type="color">` defaults to `#000000` per the
   HTML spec, so the swatch is unchanged and no literal hex remains in
   source. Direct gate rerun: `OK: no hardcoded values found`, exit `0`.
2. **vela.html infinite recursion**. `fe8cec2` changed `colorChart` to set
   `candles.upColor = t.upBody || t.up`, but `guardCandleColours` kept
   comparing `c.upColor !== HubTheme.up`. For the three presets with a
   transparent `upBody`, every `applyConfig` fired `onConfigChanged`, which
   called `colorChart` again. The browser pass caught
   `RangeError: Maximum call stack size exceeded` on selecting
   `mt5-green-on-black`; the gates had not. Fixed with a `chart.hubApplying`
   guard set around `applyConfig` and checked at the top of the config
   callback. Re-verified in the served browser under `mt5-green-on-black`:
   no recursion error, frame keeps `upBody=rgba(0,255,0,0)` and the preset's
   `lines[]`. `lightweight.html` and `klinechart.html` have no
   `onConfigChanged`/`applyConfig` path, so they carry no such loop.

## Deviations

1. **The code was already committed and live when APPLY began.**
   `.paul/STATE.md` still said "awaiting approval" and phase 14 0%, while
   `fe8cec2` and `eb41e78` were in `main` and `v0.3.12` was on
   vtradingview.com. This summary reconciles the record with the tree.
2. **`grid: "transparent"` in all seven presets.** The plan called for the
   four MT5 preset objects to be copied verbatim from `503917d`, whose grid
   values were colored (`#778899`, `#c0c0c0`, `#ebebeb`). The shipped build
   uses transparent grids. Kept: it is the owner's recorded ceiling and the
   engine files were adapted for it. The exact-value claim in AC-1 holds
   for candle, volume, line and accent colors, not for grid color.
3. **Engine files changed despite the DO NOT CHANGE boundary.** The plan
   said `vela.html`, `lightweight.html` and `klinechart.html` needed no
   edit. `fe8cec2` changed all three for hollow rising candles and
   transparent grid, and this session changed `vela.html` again for the
   recursion fix. Without those edits the four MT5 captures would not
   render as specified.
4. **Extra deployment work rode along in `fe8cec2`.** The same commit
   retired `Procfile`, added `mise-tasks/`, rewrote `ops/README.md`,
   changed `mise.host.toml`, `scripts/dev.sh` and `AGENTS.md`. Those files
   are outside this plan's `files_modified` and are recorded here, not
   re-litigated.
5. **The plan's Task 1 verify command does not run under plain Node.**
   `theme.js` calls bare `HubThemeApply()` at load, which needs `window` and
   `document`. Verification used a small DOM stub
   (`global.window=global; global.document={documentElement:{style:{setProperty(){},colorScheme:""}},head:{appendChild(){}},getElementById(){return null}}`) and printed `count: 7`, the seven keys, `default: mt5-color-on-white`, `4MT5: true`.
6. **Obscura could not reach the served hub.** It refuses both
   `127.0.0.1` and `localhost` by policy. Per the project's browser rule the
   R-6 pass fell back to Playwright MCP against an auth-off hub on port
   18780 whose `/SOURCE.txt` digest matched the gate run's tree.
7. **AC-5 is not literally met.** See the gate table and the two `DEBT`
   rows. The owner is asked to accept the engine-page failures as
   out-of-scope debt, not as evidence that this plan's surface regressed.

## Owner waiver carried forward

`mt5-color-on-white` accent `#26a69a` is 2.997:1 non-text on white. Kept
verbatim by owner decision in `CONTEXT.md`; `--link` stays `#1d7d72`.

## Debt

- `DEBT-064` (existing): vela.html gate failures, due 2026-12-31.
- `DEBT-065` (new): lightweight.html and klinechart.html gate failures,
  due 2026-12-31. Its check is red against today's tree, as DEBT-041
  requires for a new row. Store after filing: `overdue=0 scheduled=2
  waiting=14 done=48 dropped=1`.

## Checkpoint status

The R-6 agent browser pass is complete and recorded above. The residual
`checkpoint:human-verify` is owner-judgment only: compare each MT5 scheme
against the owner's own MetaTrader 5 captures (bars, grid, volume, price
lines) in a real browser. The mechanical steps (group order, default,
keyboard, live apply, persistence) were executed by the agent. The owner
has not yet typed `approved`; the checkpoint stays blocking.

Owner look: pending. Carried by DEBT-066 (owner-only; R-11).

## Summary

All code tasks landed, AC-1 through AC-4 pass, the must-not-break pair
bites and restores, `hub.html` is 8/8 green, and two regressions found by
the browser pass are fixed. AC-5 is not met as written: 21 engine-page
gate failures are pre-existing and parked in `DEBT-064`/`DEBT-065`. The
owner-visual checkpoint remains open.

## SUPERSEDED (2026-12-02, 14-02)

The owner reversed this plan's direction on 2026-12-02 (CONTEXT.md): the grouped
seven-preset dropdown, the default `mt5-color-on-white`, and the whole-shell MT5
presets are replaced by the two-level model (three system buttons + a chart-only
MT5 override dropdown with `none`). 14-02-PLAN.md landed the replacement in the
same files. This plan's `checkpoint:human-verify` is closed as OVERTAKEN, not
approved; the owner's visual UAT is re-anchored to `14-02-SUMMARY.md`
(DEBT-066). The shipped v0.3.12 keeps the superseded surface until the owner
deploys the 14-02 build.

Owner look: overtaken by the revised direction (2026-12-02); the UAT now lives
in 14-02-SUMMARY.md.
