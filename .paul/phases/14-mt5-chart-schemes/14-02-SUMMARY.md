---
phase: 14-mt5-chart-schemes
plan: 02
type: Summary
about: vtradingview
---

# 14-02 SUMMARY: the two-level theme model (system buttons + chart-only MT5 dropdown)

## Landed state (2026-12-02)

`hub/theme.js` carries the dual-field settings record: `preset` (system, one of
graphite/black/light, default `light`) and `chartPreset` (chart override, `none`
or one of the four mt5-* keys, default `none`). A saved 14-01 `preset` that is
an mt5-* key migrates to `chartPreset` with the system side restored from its
mode (light schemes to `light`, dark schemes to `graphite`), preserving the
visible chart colours. `HubThemeApply` builds the theme from the SYSTEM preset,
honours `s.overrides`, then overlays ONLY the chart-level keys (`up`, `upBody`,
`down`, `upVol`, `downVol`, `lines`, `grid`) from the MT5 preset when
`chartPreset !== "none"`. Shell keys (`bg`, `panel`, `raised`, `line`, `text`,
`dim`, `faint`, `accent`, `accentInk`) are never copied from an MT5 preset.
`HubThemeKeys` is unchanged: CSS variables still come from the system theme
alone. The four MT5 preset colour objects are verbatim from 14-01.

`hub/hub.html`'s `renderSettings()` restores the original three-button system
row (`.set .presets`, `.on` state, `aria-pressed`) and adds a separate
button-triggered ARIA listbox for the chart override: `none` first ("None
(follow system theme)"), then the four MT5 schemes (white-background first).
Full keyboard parity copied from the 14-01 listbox: Enter/Space open, arrows +
Home/End move, Enter/Space select, Escape closes and refocuses the trigger,
`aria-expanded`/`aria-activedescendant` wired. No native `<select>` for either
theme control. Font `<select>`, colour overrides (with the 14-01
`i.dataset.unset` fix) and `indicatorBars` are unchanged. The system buttons
save `preset` only; the dropdown saves `chartPreset` only; neither clears the
other.

Brand integration (owner ask 2026-12-02, mid-apply): favicon links on all seven
pages (`hub/brand/`), the hub bar shows the square icon mark, and each engine
(vela/lightweight/klinechart) shows the lockup logo bottom-left instead of the
library's own mark (Vela's attribution anchor hidden by CSS, lightweight's
`layout.attributionLogo: false`, klinecharts-pro's `watermark: ""`). `theme.js`
exposes `HubLogoIcon`/`HubLogoLockup` and swaps `img[data-hub-logo]` sources on
theme change (dark wordmark on light themes, white on dark). Serving
`brand/<file>` required `resolve()` to allow the `brand/` subdirectory (one
segment, web extensions, `.webmanifest` added to `STATIC_EXT`), with the test
table extended; `justrust test -p hub-core static_files` 7/7 and
`justrust clippy -p hub-core` clean.

## Acceptance table

| AC | Verdict | Evidence |
|----|---------|----------|
| AC-1 three-button system row restored | PASS | Served browser pass: three buttons (Graphite & amber, Pure black, Light (white)) with `.on` + `aria-pressed` on the active one; the grouped seven-preset dropdown is gone. Screenshot `14-02-settings-dark.png`. Clicking a button changes only shell CSS variables; the chart colours follow the system theme while `chartPreset` stays untouched (measured: preset black click kept `chartPreset=mt5-color-on-white`, chart `up` unchanged, `--bg` went `#000000`). |
| AC-2 chart-only override dropdown, chart-only scope | PASS | Trigger `button[aria-haspopup=listbox]` + `ul[role=listbox] aria-label="MT5 chart scheme"`, options `none` + 4 MT5 schemes (white first), keyboard open/arrow/select/Escape verified in the served pass (Enter opened, two ArrowDowns + Enter selected, End/Escape closed with focus back on the trigger, `aria-expanded` toggled with `hidden`). Selecting `mt5-color-on-white` put `up=#26a69a`, `lines=["#56ba84",...]`, `upBody=rgba(...,0)` into the frame's HubTheme while shell `--bg` stayed `#ffffff` and `panel`/`text` stayed the system's. Node mnb run: `{"up":"#00ff00","bg":"#ffffff","cp":"mt5-green-on-black"}` (chart applied, shell preserved). |
| AC-3 `none` resets the chart to the system theme | PASS | Node mnb variant: `preset=graphite, chartPreset=none` gives `up=#e3a33a` (the graphite amber), `bg=#151412`, stored `cp=none`. Served pass: after `none`, frame `up` returned to `#1d1b18` (light's derived) and the trigger read "None (follow system theme)". |
| AC-4 fresh default Light + none; saves persist and migrate | PASS | Node runs: empty and garbage `localStorage` both give `{preset:"light", chartPreset:"none"}`; garbage `chartPreset` falls back to `none`. Migration: a 14-01 save `{preset:"mt5-green-on-black"}` loads as `{preset:"graphite", chartPreset:"mt5-green-on-black"}` with chart `up=#00ff00` and graphite shell (`text=#e6dfd2`, `panel=#1b1a17`); `{preset:"mt5-black-on-white"}` migrates to `{preset:"light", chartPreset:"mt5-black-on-white"}`. Served reload kept both fields (graphite + green-on-black persisted, trigger label and active button restored). |
| AC-5 live apply, gates, and bookkeeping | PASS WITH RECORDED RESIDUALS | `themeChanged()` rebuilds and posts to the frame in the same turn (measured live). `hub.html` passes 8/8 gates with fresh served receipts. The three engine pages show exactly the 21 failing checks recorded at 14-01 (same gates, same shapes; vela's verify_states counts moved 126->130 checked/78->82 hidden with covered=8 identical, from load-timing in the renderer, not a new failure). 14-01 carries the SUPERSEDED note; DEBT-066 re-anchored to this SUMMARY (`debt.py --validate-creation` prints it red, not vacuous); ROADMAP phase-14 row rewritten to the two-level model. |

## Gate run (fresh stamps, 2026-12-02T05:19Z run over the LF tree)

Runner: `SKIP_BUILD=1 python .paul/runs/gate_all.py --base http://127.0.0.1:18780 --pages hub.html,vela.html,lightweight.html,klinechart.html`
against an auth-off hub-server built from this tree (`justrust build -p hub-server`),
`/SOURCE.txt` digest `00fc930e5e39` matching the tree. Bare `GATE_EXIT=1`, 21 failing
checks, all on the three engine pages (the recorded DEBT-064/065 rows). `hub.html`
is 8/8 PASS, including `axe_audit` and `design_lint`.

`python .paul/runs/gate_all.py --check-receipts` bare: `CHECK_EXIT=1`,
`FAIL: receipt set incomplete` listing exactly the 21 engine rows. No stale,
missing or foreign-stamped receipts. Per R-9 the engine pages stay in the list.

## Must-not-break

Planted defect (chart overlay copies ALL MT5 preset keys, shell recoloured):
`14-02-mnb-red.txt` prints `{"up":"#00ff00","bg":"#000000","cp":"mt5-green-on-black"}`
(red: `bg` became black under a Light shell). Restored green:
`14-02-mnb.txt` prints `{"up":"#00ff00","bg":"#ffffff","cp":"mt5-green-on-black"}`
and the `none`/graphite variant gives `up=#e3a33a`. Both saved beside the plan.

## Deviations

1. **The light preset's `accentInk` changed from `#ffffff` to `#1a1407`.**
   The fresh default is now `light`, whose accent pair (white ink on the amber
   `#b8761a` accent) measures 3.72:1 on the 13px segment buttons (`Deriv`,
   `1m`, `Vela`), failing axe `color-contrast` on the hub page. At HEAD the
   default preset was `mt5-color-on-white` (7.0:1) so the pair never failed
   before. `#1a1407` (the graphite preset's own ink) on `#b8761a` measures
   4.92:1 (WCAG AA pass, computed with the kit's formula, not eyeballed).
   This is a system-preset value change inside `theme.js`, which the plan's
   boundaries did not name; it is required by AC-5's "hub.html passes all 8
   gates" and keeps the ink in the preset's own colour family.
2. **`--q-w` (search field width) 240px -> 220px.** The bar logo icon adds
   20px at 1280px viewport and pushed the last engine button's centre under
   the sticky header, failing `verify_states` (covered=1, at HEAD covered=0).
   Trimming the search field keeps the bar's visible layout at 1280 identical
   to 14-01 (D-019's sideways scroll still starts below 1280).
3. **Brand integration rode along (owner ask, mid-apply).** The plan's
   `files_modified` did not name the favicon/logo work: `hub/brand/` (8
   assets), favicon links on seven pages, the bar icon, three engine logo
   mounts, `theme.js` logo keys, and `crates/hub-core/src/static_files.rs`
   (`brand/` served + `.webmanifest` extension + test rows). Rust side
   verified: static_files tests 7/7, clippy clean, hub-server rebuilt.
   Engine hardcode-lint counts are unchanged from HEAD (5/3/4 = DEBT-064/065
   rows); `theme.js`'s 121 hardcoded hex are the preset colour objects
   themselves (unchanged count from HEAD; the lint's token rule does not fit
   a colour-preset data file - pre-existing shape, not introduced here).
4. **Working-copy line endings.** The session's edits landed with CRLF; the
   inline-script CSP hash is computed over raw disk bytes while Chrome hashes
   LF-normalised text, so the served page failed its own policy
   ("Executing inline script violates..."). All edited files normalised back
   to LF (HEAD state); after the restart the console is clean and
   `design_lint.hub.html` passes. Gotcha recorded: after editing a hub page,
   restart the hub-server (CSP hashes scan at boot) and keep the tree LF.
5. **vela.html carries the 14-01 recursion guard restored from the dropped
   stash.** The stash-pop recovery lost `vela.html`'s `chart.hubApplying`
   guard (14-01's regression fix); it was restored verbatim from the dropped
   stash commit (`2aa87a7e`, verified by diff against the stash tree) together
   with the DEBT-065/066 rows and D-040 that the same stash held. The final
   `hub/vela.html` diff vs HEAD is exactly the recursion fix (4 lines).
6. **DEBT-063's validate-creation flag is pre-existing.** `debt.py
   --validate-creation` prints `VACUOUS DEBT-063` (its ssh-based check is
   green today). That row is not this plan's; DEBT-066, the row this plan
   re-anchored, prints `ok ... red (can fail)`.

## Served browser pass (Playwright; obscura refuses loopback, per project rule)

Base `http://127.0.0.1:18780` (auth-off, own build). Recorded:

- Fresh profile: Light button active, dropdown reads "None (follow system theme)", shell `--bg #ffffff`.
- Keyboard: Enter opens, ArrowDown x2 + Enter selects (dropdown closed, trigger updated, frame repainted same turn), End highlights last, Escape closes with focus restored to the trigger.
- System button click (Pure black): shell `--bg` -> `#000000`, chart canvas unchanged, dropdown value unchanged, saved record carries both fields.
- MT5 scheme (mt5-green-on-black on graphite): chart `up=#00ff00`, hollow `upBody`, `lines` pinned; shell stayed graphite (`--bg #151412`, amber accents). Screenshots: `14-02-settings-dark.png`, `14-02-settings-green-on-black.png`.
- `none` reset: chart returned to the system theme's colours on the next tick.
- Reload: both fields persisted, active button and trigger label restored.
- Brand: bar icon renders light/dark variants by theme; engines show the lockup mark bottom-left with the libraries' own marks gone (vela attribution anchors `display:none` x2, `tv-attr-logo` absent, klinecharts moneybag innerHTML empty); dark theme swaps the engine lockup to the white variant.
- Console: zero errors (CSP intact over the LF tree).

## Debt

- `DEBT-066` re-anchored then DISCHARGED by the owner's `approved` at the
  checkpoint (2026-12-02): `status = "done"`, its `text_present` check anchors
  on the "Owner look: done" line in the Checkpoint status section above.
  `debt.py --run-checks` after the flip: `overdue=0 scheduled=2 waiting=14
  open=0 done=49 dropped=1`. This plan filed no new rows.
- `DEBT-064`/`DEBT-065` untouched (scheduled 2026-12-31; the engine rows in
  the gate table above are their recorded shape).

## Checkpoint status

The R-6 agent browser pass is complete and recorded above. The blocking
`checkpoint:human-verify` is RESOLVED: the owner compared the MT5 overrides,
the `none` reset and the brand marks against their MetaTrader 5 captures and
typed `approved` (2026-12-02, at the checkpoint). The mechanical steps
(buttons, dropdown, keyboard, live apply, persistence, migration, brand
marks) were executed by the agent and recorded above.

Owner look: done (owner `approved` at the 14-02 checkpoint, 2026-12-02).
DEBT-066 discharged by the owner's approval; this line is its check anchor.

## Summary

All three code tasks landed and qualify PASS (Task 1 with the light-ink
deviation 1, Task 2 with the q-w trim deviation 2, Task 3 complete). AC-1
through AC-4 pass on measured evidence; AC-5 passes with the 21 engine-page
failures parked in DEBT-064/065 exactly as at 14-01 and the bookkeeping
written. The must-not-break pair bites and restores. The owner-visual
checkpoint was approved (2026-12-02); DEBT-066 discharged.

## Reflect and RSI

- reflect: skipped (reflect: none; lite config)
- instruction edits proposed: none
- rsi: skipped (reflect: none)
- ledger: added hub.html (appearance ledger, uxui huashu-design row)
