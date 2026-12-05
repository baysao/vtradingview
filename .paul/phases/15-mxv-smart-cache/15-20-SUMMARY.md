---
phase: 15-mxv-smart-cache
plan: 20
status: UNIFIED (late-reconcile 2026-12-04; DEBT-107 owner taste call and the d418180 deploy go stay open)
date: 2026-12-04
---

# 15-20 SUMMARY: timeframe select like TradingView

## What changed
- `hub/hub.html`: the seven `#tfs` chips are replaced by one trigger (`#tfBtn`, short label plus
  a lucide chevron), a strip of starred chips (`#tfFavs`, default 1m 5m 1H D), and a grouped
  `popover="auto"` menu (`#tfMenu`: MINUTES, HOURS, DAYS, collapsible, a star per row).
  `popMenu(trigger, panel, { onOpen, onClose })` with `placePop` inside, and `.pop-menu` CSS, are
  written once for 15-21 to reuse. New `:root` tokens: `--target` (24px), `--pop-w` (180px),
  `--dur-fast` (120ms). An inline lucide sprite holds `chevron-down` and `star`.
  `.lb-btn:focus-visible` now uses `--ring` instead of a raw 2px (the 2 hardcodes predated the plan).
- `scripts/verify_tf_menu.mjs`: the served-hub browser check (49 checks; 8 cases).
- `.paul/runs/15-20-layout-clip.mjs`: the DEBT-110 check.

## How APPLY ran
A jcode session drafted Tasks 1 and 2 earlier (uncommitted). This session reviewed the draft and
rewrote it: the draft nested the star button inside the row button (axe nested-interactive,
against D-proposed-1), reset a saved empty star list to the defaults (against D-proposed-5),
left the popover unstyled, drew the star and chevrons by hand, used `var(--sp-1)` (4px) as a
transition duration, picked on mousedown, and closed the menu on any scroll, including the
menu's own list. All fixed. pstack: disabled in config; plan skills design-component and
a11y-audit loaded at APPLY start. `preferences.judge_rounds: 0`, so no judge rounds.

Local hub: an old hub-server (02:55, outside pitchfork) held port 8770 with a stale CSP hash.
The owner stopped it; `mise run restart` then served the new page (CSP hash match verified).

## Tasks
| Task | Status | Evidence |
|---|---|---|
| 1 Trigger and grouped popover | done | verify_tf_menu AC-1.x lines; `15-20-tfmenu-{1280,360}.png` |
| 2 Stars, chips, collapse, paint() | done | verify_tf_menu cases 3 to 7 |
| 3 Browser check and served gates | done | files below |
| 4 Owner look after deploy | pending (checkpoint, blocking) | DEBT-107 |

## Acceptance criteria (from `15-20-mnb.txt`, 49/49, own server on a clean copy)
| AC | Result |
|---|---|
| AC-1.1 headers MINUTES HOURS DAYS, seven rows in order | pass |
| AC-1.2 header click collapses, second click restores | pass |
| AC-1.3 Enter opens on the current row, ArrowDown skips the collapsed group (H1 > H4 > D1 > H1), Enter picks, Escape closes and focus returns | pass |
| AC-1.4 panel inside the viewport and past the bar at 1280 and 360 | pass |
| AC-1.5 axe 0 violations with the menu open | pass, light and dark (`15-20-axe-open-{light,dark}.txt`) |
| AC-2.1 fresh chips 1m 5m 1H D | pass |
| AC-2.2 star 15m: chips and `tfFavs` exact, kept after reload | pass |
| AC-2.3 star click keeps tf and the menu open | pass |
| AC-2.4 `["M5","X9"]` loads as 5m only, no console error | pass |
| AC-2.5 market echo tf H4 sets "4H" / "Timeframe: 4 hours" | pass |
| AC-2.6 collapsed group stays after reload; the current tf's group opens | pass |
| AC-3.1 verify_tf_menu exit 0 | pass on a clean run; flaky, see DEBT-109 |
| AC-3.2 verify_states on trigger, chip, row, current row, star | pass: "Checked 93 element-state(s) ... OK: every interactive element passes WCAG AA in default, hover, and focus." light and dark, on the open-menu harness (`15-20-harness-*.html`, `15-20-states-*.txt`). The gate prints a summary, not per-element ratios. |
| AC-3.3 gate_all for hub.html | pass: "OK: 8/8 gates receipted (1 pages, 0 failing checks)" and `--check-receipts` "OK: 8/8 gates receipted". Receipts are in `.paul/ds-receipts/current/` (the runner's default), not `04-03/` as the plan wrote. |
| AC-3.4 mutation | pass: see Must Not Break |

## Gate output lines
- `python .paul/runs/gate_all.py --pages hub.html`: `OK: 8/8 gates receipted (1 pages, 0 failing checks)` (`15-20-gate-all.txt`)
- `gate_all.py --check-receipts`: `OK: 8/8 gates receipted` (`15-20-receipts.txt`)
- verify_keyboard (file, hub/hub.html): `OK: 1 file(s), 19 control(s) + 0 composite widget(s): all reachable, Enter/Space and arrow keys answer` (`15-20-verify_keyboard.txt`)
- verify_interactive (file): FAIL, one finding: `button.lb-btn "1 chart": aria-expanded flipped, but the control looks identical`. That is the layout listbox, which is out of scope. The same failure occurs at HEAD (`15-20-verify_interactive-HEAD.txt`), so it predates this plan. DEBT-110.
- check_no_emoji (hub.html, verify_tf_menu.mjs): `OK: no emoji in UI output or taste files, and no em or en dash.`
- lint_native_select: `lint_native_select: ok (hub/hub.html)`
- The kit's file gates (keyboard, interactive) take file paths, not URLs. They ran on
  `hub/hub.html` (the timeframe control builds before any fetch). The served gates ran through
  `gate_all.py`, and the open-menu states through a static snapshot of the served page.

## Task 1 step 1: layout listbox clip (measured)
`#barScroll` clips the layout listbox: 1 of 5 items clickable at both 1280 and 360 px
(`15-20-layout-clip.json`, `15-20-layout-listbox-{1280,360}.png`). This confirms D-proposed-2. Not
fixed here (out of scope); DEBT-110, natural fix with 15-21's popMenu.

## Must Not Break
- Red (`15-20-mnb-red.txt`): planted `st.tf = id === "M15" ? "M30" : id` in a throwaway copy
  of `hub/` served by its own hub-server. Result: exit 1, `FAIL case 1 menu 15 minutes (trigger=30m
  chartHub.tf=M30 chart=M30)`, 48/49.
- Green (`15-20-mnb.txt`): clean copy, own server: 49/49, exit 0.
- The first red run passed because of a bug in my script: it dropped the base argument and
  measured port 8770. The bug is fixed, and the script now prints the base it uses.

## Deviations and deferrals
- DEBT-109: a late `market` echo from the engine (vela `market:changed` through `LabNotify`)
  sometimes reverts the shell's tf after a quick switch (2 of 6 runs failed case 2: chart on the
  new tf, trigger on the old one). Same shell path as HEAD; the fix is in lab.js with DEBT-086.
- DEBT-110: layout listbox clipped, with no visual open state.
- `.seg`-wide states were not changed. The new active and focus-visible states apply to `#tfFavs` only.
- AGENTS.md has an unrelated uncommitted change (the "Unharnessed" section deleted). It was left
  as is. The stray root files `dump.rdb`, `nul` and `fpt-hub-chart.png` were left as well.

## Modern Web Guidance
- viewport-aware-dropdowns: I used `popover="auto"` for the top layer and light dismiss, and
  feature-detect it with `Object.hasOwn(HTMLElement.prototype, "popover")`, falling back to a
  hidden fixed panel with an outside-mousedown close. I set no `aria-haspopup` and no
  `role="menu"`, because the menu does not implement that keyboard contract. The guide's rule is
  "do not leave `inset:auto` on the popover ungated" without anchor positioning. Here the panel
  is `position:fixed` and placed from the trigger's rect in JS, so no anchor CSS is used.

## Skill audit
pstack: disabled in config; plan skills poteto-mode/architect not applicable. design-component
and a11y-audit loaded. uxui per-task rows were satisfied by the gate_all receipt run plus the
served browser pass (SPECIAL-FLOWS gate-runner satisfaction rule). The polish-log entry has been added.

## Deploy (owner go, 2026-12-04)
- Commit `ed3f191` pushed to `feat/15-17-redis-cache`. `MISE_ENV=host mise run deploy 0.3.38 ed3f191`
  reported `DEPLOY OK: vtv 0.3.38 at ed3f191`. The binary is unchanged, since only static files changed. Rollback: the same command with `3229323`.
- Hosted checks on https://vtradingview.com: `/api/health` 200, `/admin/` 404 signed out,
  `/api/bars?source=binance&symbol=BTCUSDT&tf=H1` 200. On the host, the served hub.html has `#tfBtn`
  and the sprite, and the CSP hash matches the inline script.
- verify_tf_menu against production (`15-20-prod.txt`, `15-20-prod-shots.json`): 48/49. Every
  timeframe case passes. The one failure is a console error from Cloudflare's Web Analytics beacon,
  which the CSP blocks. It is injected at the edge for real browsers and is not in the origin HTML. DEBT-111 (owner decision).

## Task 4: agent-run look (owner delegated: "auto test via playwright")
- Script: `.paul/runs/15-20-owner-look.mjs` runs how-to-verify steps 1 to 5 and the step 6 screenshots
  (light and dark, 1280 and 390 px, menu open). Results: `15-20-owner-look-shots.json`.
- Production run on ed3f191 (16/16 reported) had a hollow pass. At light 390 px the menu was
  already closed when measured (rect 0x0) and the check still passed. Probe: on a phone the
  bar's scroll event (the browser bringing the button into view) lands after the tap, and popMenu
  closed the menu on any bar scroll. Fixed in hub.html: close only when the trigger moved; the panel
  lives under body; rows focus with `preventScroll`. The check now asserts the menu is still open
  and has a real size.
- After the fix, on the local served hub: 20/20 (`15-20-owner-look-shots.json`), verify_tf_menu 49/49,
  gate_all 8/8. Screenshots read: `15-20-look-{light,dark}-{1280,390}.png`. The menu is placed right,
  stays inside the viewport, and the current row and stars are clear in both themes.
- The production redeploy of the fix is NOT done: the auto-mode classifier blocked the second
  deploy, which waits on the owner's go. Production still runs ed3f191, which has the phone bug.
- Against the recording (frame 00:00:00.756), for the owner to judge: TradingView's trigger is a
  plain borderless "5m" with a tooltip and no chevron, while ours is a bordered `.lb-btn` with a
  chevron. TradingView's menu uses a proportional font; ours uses the hub's mono, like the other dropdowns.
- Status: verified by agent, delegated by owner. Look and feel stays with the owner in DEBT-107
  (`kind = "uat"`), which is not discharged.

## Redeploys (owner "deploy", 2026-12-04)
- `e131dc8` (scroll-close fix) deployed: `DEPLOY OK: vtv 0.3.38 at e131dc8`. On production the
  hosted checks returned health 200, `/admin/` 404 and binance H1 bars 200. Owner-look 20/20;
  verify_tf_menu 48/49 (only the DEBT-111 beacon). Files: `15-20-owner-look-prod.txt`, `15-20-prod.txt`.
- Reading the production 390 px screenshot showed a second phone defect. The account control
  loads after Google's script and narrows `#barScroll` (358 to 209 px), so the trigger moves
  off-screen (x 312 to 771) with no scroll event, and the open menu stayed where it was.
  Fixed in `c1f74fc`: popMenu watches the trigger's scroll box with a ResizeObserver, re-places the
  panel while the trigger is in view, and closes it when the trigger is pushed out. A local simulation
  (a 150 px element added to `#authSlot` after opening) shows the panel follows the trigger. Local runs:
  verify_tf_menu 49/49, owner-look 28/28 (new checks: an early open stays attached or closes; the
  panel sits under a visible trigger), gate_all 8/8 (one run timed out on networkidle in
  measure_render; the re-run passed).
- `c1f74fc` is pushed but NOT deployed: the auto-mode classifier blocked the deploy. Production
  runs `e131dc8`.

## Redeploy of `c1f74fc` and the production owner-look re-run (2026-12-04)
- Owner gave the deploy go. The deploy ran on the host (`ssh 14.225.216.12`, `MISE_ENV=host mise
  run deploy 0.3.38 c1f74fc`); the dev box had no route (a dead user-level proxy was removed
  first). Health 200 local and public; the served hub.html carries the fix.
- Production owner-look re-run (`15-20-owner-look-prod.txt`): 48/49, one FAIL: case 6's early-open
  check (a menu opened during page load stayed at its old position when the trigger moved; the
  ResizeObserver re-place did not fire on that path). Also noted on prod: DEBT-111 (the Cloudflare
  beacon script is CSP-blocked; owner decision).
- The look-and-feel taste call (TradingView's borderless trigger and proportional font vs ours)
  stays with the owner in DEBT-107 (kind = "uat"), which is not discharged.

## UNIFY reconciliation (2026-12-04, late-reconcile)
SUMMARY already existed (APPLY wrote it) and carried the deploy history; this pass reconciled it
against the repository and closed the loop.

- Case-6 early-open FAIL: fixed, not deferred. Root cause: a late layout shift moves the trigger
  with no scroll event, and the scroll box's own size does not change, so neither the scroll
  listener nor the ResizeObserver fired. popMenu now runs one rAF follow loop while open (re-place
  on any trigger move, close when the trigger is no longer visible); the two watchers are gone
  (`d418180`). Verified on the dev hub: verify_tf_menu 49/49, verify_broker_menu 67/67, owner-look
  28/28 including case-6 (trigger 330 to 454, menu followed). Gotcha recorded in the commit: an
  edited page's new inline script is CSP-blocked until the hub restarts (boot re-scans hashes).
- Deviation from the plan's prose, not the AC: 15-21 (broker select) reused popMenu and hardened
  it; its verify suite (67 checks) now guards the shared component. AC-3.1's "exit 0" holds on the
  clean run; the flake stays DEBT-109.
- Open after UNIFY: DEBT-107 (owner taste call, kind = "uat", by design), DEBT-108 (15-21 owner
  look), DEBT-111 (Cloudflare beacon CSP, owner decision), and the owner deploy go for `d418180`
  (prod runs `c1f74fc`, which still has case-6). UNIFIED does not mean landed: `d418180` and
  `4da97b9` are pushed to the branch, not deployed.
- Reflect: none (config `preferences.reflect: none`); learnings: off (config); rules: +0,
  decisions: +0; debt: +0 added, 0 discharged this pass (DEBT-107/108/111 already filed).

## Next
Owner deploy go for `d418180`, then DEBT-107 taste call, then 15-21's DEBT-108 owner look.
