# 15-10 SUMMARY: search bar grouped, filtered and ranked (applied; checkpoint open)

**Status: applied in the working tree, not committed. Task 5 (owner look after deploy) not run. Plan not closed.**

## Done
- Exchange and kind read from Redis meta hashes (`symbols:meta:{src}:{SYM}`) and added to each
  instrument as `exchanges` and `kinds` (empty fields are omitted from the JSON, so static rows keep
  their old shape). `/api/instruments` carries a `facets` object: counts per group, exchange and broker.
- `hub/search_logic.js` (new, pure functions): `rank` (exact key, key prefix, name word prefix,
  substring; ties by key), `applyFilters` (AND across types, OR within a type), `facetCounts`.
- `hub/hub.html`: ranked search with filter chips for group, exchange and broker (counts shown, zero
  counts disabled), the count line "showing N of M", and the states: loading, error (with retry),
  empty (with clear filters). Keyboard loop kept (arrows, Enter, Escape) over `.row` elements.
- Both native selects (`#variant` and `#layout`) replaced by one listbox component: button trigger,
  arrow/Enter/Escape keys, aria-selected, same values and same behavior as before.
- `scripts/lint_native_select.py` (new): fails on any native select element in `hub/hub.html`.

## Acceptance criteria
| AC | Status | Evidence |
|----|--------|----------|
| AC-1.1 exact exchange/kind arrays; no invented exchange | Pass | `crates/hub-core/tests/instruments_facets.rs`: `exchanges == ["HSX"]`, `kinds == ["stock"]`, no-meta row has no field |
| AC-1.2 facets equal an independent recount | Pass | same test, exact `assert_eq!` on groups, exchanges, brokers |
| AC-1.3 every synced member listed under its broker, once (must-not-break) | Pass for dnse; live check for all sources not run | same test (dnse count == SCARD symbols:dnse). Other sources are checked on the hosted API after deploy |
| AC-1.4 static rows unchanged | Not run as a fixture test | No fixture snapshot was added. Static rows get empty exchange/kind, which is the only change to their JSON (omitted when empty) |
| AC-2.1 rank order (exact > prefix > name word > substring) | Pass | `scripts/verify_search_logic.mjs`, exact ordered key list |
| AC-2.2 AND across types, OR within a type | Pass | same script, exact key lists |
| AC-2.3 "showing N of M", N = full filtered length | Pass | same script, 400-row fixture: N 400, slice 150 |
| AC-2 mutation (exact-match score broken) | Red then green | `15-10-search-mnb-red.txt` (exit 1, AssertionError), `15-10-search-mnb.txt` (exit 0) |
| AC-3.1 chip contrast per state (verify_states) | Not run | No browser gate run yet. See Deviations (gate is kit `gate.mjs`, served page needed) |
| AC-3.2 chip click changes row count (browser) | Not run | Needs served hub with data |
| AC-3.3 keyboard parity (verify_keyboard) | Not run | Needs served hub |
| AC-4.1 native-select guard: green on page, red on mutant | Pass | `15-10-lint.txt` exit 0 (`ok`); `15-10-lint-red.txt` exit 1 on a copy with an added `<select>` |
| AC-4.2 variant listbox changes ticker and reloads chart (browser) | Not run | Needs served hub |
| Must-not-break: planted defect (drop one symbol per feed) | Red then green | `15-10-mnb-red.txt` (exit 101, panic at the listing assert), `15-10-mnb.txt` (exit 0, 1 passed) |
| Full hub-core suite | Pass | 203 tests passed against dev Redis (REDIS_TEST_URL set) |
| Page script parses; search_logic.js parses | Pass | `node --check` on the extracted inline script and on hub/search_logic.js |

## Measured facts (Task 1)
- Meta coverage per source (members with a `symbols:meta` hash): fireant 3800/3800, bybit 1466/1466,
  biquote 2093/2093, dnse 2133/2133, binance 9/9, **deriv 12/43 (31 without meta)**. The 31 deriv
  symbols list with empty exchange and kind; nothing is invented.
- Live payload size before the change: 8107 instruments. The size after the change was not measured
  (D-proposed-1 threshold of 1 MB not yet checked). Measure after deploy.

## Deviations (auto-fixed, recorded)
1. **Search logic in its own file** (`hub/search_logic.js`), not inside the page script. Reason: the
   pure functions need a Node test. The page loads it with one script tag.
2. **Second native select.** The plan named only `#variant`. `#layout` (chart layout) is also a native
   select on the same page, and the guard fails on it. I replaced it with the same listbox so the
   AC-4.1 guard passes as written.
3. **Verify lines named `scripts/verify_states.mjs`, `scripts/verify_keyboard.mjs` and
   `scripts/accuracy_report.mjs`.** None of these exist in this repo; they are kit scripts behind the
   design-component skill (`gate.mjs`). The browser ACs (AC-3.1, 3.2, 3.3, 4.2) need a served hub and
   are not run in this pass. Plan defect, recorded here for the next plan.
4. **Error state retry** reloads the page (simplest honest retry; the load runs once in `init()`).
5. **Facet counts** on chips reflect the current query, not the active filters (so a chip never hides
   its own count). Recorded as a plan decision.

## Not done (by design of this pass)
- Task 5 checkpoint (owner look after deploy): needs the hub deployed. Deploy is a separate step that
  needs approval.
- Browser checks AC-3.1, 3.2, 3.3, 4.2 (served hub).
- Payload size measurement after the change (D-proposed-1).
- Commit: the working tree is not committed (commit only on request).

## Files changed
- `crates/hub-types/src/market.rs` (Instrument: exchanges, kinds; Facets; InstrumentsResponse.facets)
- `crates/hub-core/src/market/instruments.rs` (empty exchange/kind on static rows; facets None)
- `crates/hub-core/src/routes/market.rs` (synced items with meta; facets computed; `facets_of`)
- `crates/hub-core/tests/instruments_facets.rs` (new)
- `hub/search_logic.js` (new)
- `hub/hub.html` (search UI, listbox, styles, script tag)
- `scripts/verify_search_logic.mjs` (new), `scripts/lint_native_select.py` (new)
- Phase files: 15-10-PLAN.md, this SUMMARY, the lint and mutation outputs

## Next
Deploy (needs approval), then the owner checkpoint (Task 5), then the browser ACs on the served hub.

## Post-deploy fixes (found by the live browser check, not yet deployed)
- **FireAnt short code:** `SHORT` had no `fireant` entry, so the chip showed the raw id and the status bar showed "undefined". Added `fireant: "FAN"`.
- **Filters persist:** a filter could hide every row with no visible way out except the empty-state button. Added a "Clear filters" chip, shown whenever a group, exchange or broker filter is on.
- **Contrast (measured):** broker codes in the list were the amber accent, 3.39:1 on the light panel (fails AA for small text). Now the dim text token: 5.01:1 light, 5.25:1 dark. Dark theme was measured at 5.25 to 13.13:1 for all list text.
- **Verification status:** the lint guard passes and the page script parses. The fixes are not yet checked in the served hub. That needs a deploy, which needs approval.

## Post-deploy verification (vtv 0.3.21, commit 5b45a7a, served on vtradingview.com)
- Health 200; served SOURCE.txt commit 5b45a7a; instruments 8107; Binance bars 200; no panics in the last 3 minutes.
- FireAnt chip reads "FAN 280"; the status bar no longer shows "undefined" (checked by the served page's SHORT map).
- Clear filters chip appears when a group filter is on, and clicking it clears all chips (pressed count 0).
- Broker-code color in light mode: 5.01:1 on the list background (was 3.39:1).
- Open item: two group chips both read "Index" (the `indices` and `index` groups share the same label). Not fixed in this pass.

## vtv 0.3.22 (commit b3dfad1, served on vtradingview.com)
- Deriv index group chip reads "CFD index"; the Bybit and static group still reads "Index" (both were "Index" before, which was the open item above).
- Live check: health 200; served commit b3dfad1; instruments 8107; Binance bars 200; no panics in the last 3 minutes; the browser shows "Index 7" and "CFD index 6".

## vtv 0.3.23 (commit 1e27ff0, served on vtradingview.com)
- Chart frame now passes `source=<broker>`, so a Deriv symbol no longer falls back to binance (which 502s for it). Live: the frame reads `symbol=cryBTCUSD&source=deriv` on a fresh load.
- Live check: health 200; served commit 1e27ff0; instruments 8107; Deriv bars 200; no panics in the last 3 minutes.
- 4-chart layout on Bybit BTCUSDT: no chart data warning in the console (only Google's sign-in notice).
- Open: after the 4-chart layout, switching broker in the list did not update the chart frame (frame stayed on the Bybit symbol). Not yet checked whether this predates 0.3.23.
- The original "data fetch failed ... <!DOCTYPE" log line is not reproduced on the current build.

## vtv 0.3.24 and 0.3.25 (multi-pane broker switch; served commit 6e7efba)
- Cause: the hub's chart frame changes one market in place. In a multi-pane layout only the active pane moved, so the other panes kept the old symbol.
- Fix: a broker or symbol switch in a multi-pane layout reloads the chart and restores the layout. 0.3.25 resends the layout command every 0.5 s (up to 10 tries) until the chart's selector matches, because a single resend was sometimes dropped.
- Live check on 6e7efba: 4 charts on Deriv, switch to Bybit, then back to Deriv. Both settle at 4 panes showing the chosen symbol, layout 4. The first reading after each switch is one pane while the chart reloads.
- Build: justrust zigbuild (1.7 s, 270 cached units). Earlier deploys used cargo zigbuild directly; the code is the same.

## vtv 0.3.26 to 0.3.28 (CSP and sign-in; served commit 4907d44)
- 0.3.26 (commit 2454e27): CSP adds `manifest-src 'self'`; the sign-in stylesheet origin is allowed only when sign-in is on. Live: policy served with `manifest-src 'self'`; console clean except Google's FedCM notice.
- 0.3.27 (commit dd280c9): One Tap opts into `use_fedcm_for_prompt`. Live: the Google `GSI_LOGGER` FedCM notice still shows.
- 0.3.28 (commit 4907d44): One Tap prompt no longer passes a status callback. Live: the notice still shows; the callback is gone from the served file.
- Trade-off: the "dismissed once this session" memory no longer gets set, so One Tap may show again in the same session. Not restored; owner decision.
- Full hub-core suite: 203 passed (`justrust test -p hub-core`) with REDIS_TEST_URL set from the mise dev Redis (same local URL as REDIS_URL). The earlier single failure was an unset variable.
