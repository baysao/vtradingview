# Phase 14: MT5 chart color schemes — CONTEXT

*Created 2026-12-01 via /paul:discuss. Handoff to /paul:plan.*

## Vision

The chart Settings dock gains the four MT5 color schemes the owner uses
in MetaTrader 5, beside the three existing presets (Graphite & amber,
Pure black, Light). Same four captures the owner supplied
(Green-on-Black, Yellow-on-Black, Black-on-White, Color-on-White).

This is a REBUILD of work that already exists once: commit `503917d`
("feat(14): the four MT5 chart schemes as presets") on branch
`phase-14-design`. It shipped inside the phase-14 TradingView design
system the owner REJECTED and reverted on main (`c1eb389`). The preset
block itself was a separate owner request and was never rejected; it
comes back as a fresh port, decoupled from the rejected restyle.

## Owner decisions (confirmed 2026-12-01, this discussion)

1. **Fresh port, not cherry-pick**: copy the 4-preset block plus the
   `HubThemeApply` tweak onto main's `hub/theme.js` in a new phase. No
   rejected-wave context, receipts or theme.js drift ride along.
2. **Placement: patch on v0.4** — a small standalone phase; no new
   milestone row. ROADMAP gets a v0.4 patch note at plan time.
3. **Preset picker becomes a grouped dropdown** (owner update, second
   pass): 3 + 4 = 7 presets no longer fit as a button row. Dropdown
   lists presets grouped by background — white-background schemes
   first, then black. Group headers like the MT5 capture's own
   grouping.
4. **Default preset = Color on White** (`mt5-color-on-white`): the
   fallback in `HubSettingsLoad` (no saved setting) becomes
   `mt5-color-on-white` instead of `graphite`. Saved settings always
   win; existing users keep their current preset.
5. Standing rule from the revert: do NOT re-propose the TradingView
   design system. This phase touches theme.js presets + the Settings
   preset picker only; no chrome restyle, no token sheet, no DESIGN.md
   adoption.

## The work (already designed once; copy verbatim from the branch)

Source of truth: `git show 503917d -- hub/theme.js` on `phase-14-design`.

- Four `HubPresets` entries: `mt5-green-on-black`,
  `mt5-yellow-on-black`, `mt5-black-on-white`, `mt5-color-on-white`.
  Exact MT5 values (lime/yellow bars, LightSlateGray grid, OrangeRed
  stops, teal/red Color-on-White candles); panel/raised/line/dim/faint
  are derived surfaces (MT5 has no chrome concept).
- `HubThemeApply` change: `t.upVol = t.upVol || hexA(t.up, 0.42)` and
  `t.lines = t.lines || (...)` so presets may pin solid volume colors
  and a `lines[]` override (bid/ask/last/stop price lines) while the
  three stock presets derive them as today.
- **Grouped dropdown picker** replaces the preset button row in
  `hub.html` `renderSettings()` (hub.html:469-472): a button-triggered
  ARIA listbox (house rule: never a native `<select>`), chevron padded
  from tokens, full keyboard parity (typeahead, arrows, Home/End,
  Escape, `aria-expanded` toggles something visible). Two group
  headers: "White background" (Light, MT5 Black on White, MT5 Color on
  White) then "Black background" (Graphite & amber, Pure black, MT5
  Green on Black, MT5 Yellow on Black). Grouping keyed off a small
  static group map in theme.js (or each preset's existing `mode`
  field, which already splits light/dark exactly along the owner's
  white/black line — plan picks one). Selected preset shows its label
  on the trigger; a color swatch per row is optional (plan decides).
- **Default switch**: `HubSettingsLoad` (theme.js:34) fallback preset
  `graphite` becomes `mt5-color-on-white`; validation whitelist gains
  the four mt5 keys (already implied by `HubPresets[s.preset]` check).
- The engines (vela/lightweight/klinechart colorChart paths) need no
  edit; the branch commit re-stamped gate receipts for all four engine
  pages, which the plan regenerates.

## Accepted ceilings (owner-waivered in the branch build)

- Color-on-White teal accent `#26a69a` is 2.997:1 on white as a
  non-text color; kept verbatim by owner decision, `--link` darkened to
  `#1d7d72` (4.97:1) instead.
- MT5 hollow bull candles (Black-on-White) render filled; the engines
  have no hollow style.
- bid/ask/last/stop price lines are not per-line themed by the engines
  yet: stops ride `bad`, the rest ride `lines[]`.

## Constraints / boundaries

- hub/theme.js presets + HubThemeApply + the Settings preset picker
  (hub.html) only; the hub-native rule (new screens use only hub theme
  variables) is untouched.
- House rules: no emoji, no em or en dashes, no native `<select>`, no
  one-sided coloured borders.
- Gates: the design-gate set runs served over the four engine pages
  (hub, vela, lightweight, klinechart), receipts re-stamped; contrast
  claims limited to the already-waivered values above.
- Scope guard: if the port surfaces any conflict with main's theme.js
  (the branch base included the rejected token layer), resolve in favor
  of main's current file and adapt the patch minimally.

## Open questions for /paul:plan

1. Plan numbering under v0.4 (e.g. 14-01 in a new phase dir vs a 13-x
   patch plan); ROADMAP v0.4 row gains the patch note.
2. Dropdown mechanics detail: group map in theme.js vs reusing the
   existing `mode` field (light/dark already equals white/black here);
   swatch per row or label only; listbox pattern per the house rule
   (button trigger + ARIA listbox, keyboard parity).
3. Default-switch blast radius: `graphite` fallback also lives in
   mt5-manager's copied theme comment and possibly docs; grep at plan
   time and decide which mentions update.
4. Label wording in the Settings dock ("MT5 Green on Black" vs
   "Green on Black" as in MT5's own dropdown).
