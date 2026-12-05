# 15-11 SUMMARY: One Tap sign-in investigation (closed, no code change)

**Status: closed. Cause measured; decision recorded; no code change.**

## Acceptance criteria
| AC | Status | Evidence |
|----|--------|----------|
| AC-1 cause measured | Pass | `15-11-onetap-measure.txt`: "Not signed in with the identity provider", FedCM NetworkError, prompt `displayed=false`, `skippedReason=unknown_reason`. With a Google session, One Tap shows (owner confirmed). |
| AC-2 dismissed-once memory works both ways | Not tested | Not exercised in this plan. Code unchanged (commit d0e3334 restored it). |
| AC-3 button works when One Tap is hidden | Not tested | Not exercised in this plan. |
| AC-4 no deploy without go | Pass | No deploy from this plan. |

## Decision
Task 2 option-b: keep the "Sign in with Google" button as the main path. One Tap appears only when the browser has an active Google session. No change to `hub/auth.js`.

## Deviations
1. Plan filed under phase 15 because the owner typed "15". Login is not MXV work.
2. Task 3 (apply fix) was not needed.

## Open
- AC-2 and AC-3 not exercised (dismissed memory, button sign-in end to end).
- DEBT-010 (owner's full sign-in check on the hosted site: avatar menu, account deletion) still open for the owner.

## Files
- `.paul/phases/15-mxv-smart-cache/15-11-PLAN.md`
- `.paul/phases/15-mxv-smart-cache/15-11-onetap-measure.txt`
- `.paul/phases/15-mxv-smart-cache/15-11-SUMMARY.md` (this file)

## Must Not Break
| Sentence | Kind | Level | Red run | Green run |
|----------|------|-------|---------|-----------|
| If the sign-in button or the One Tap prompt is wrong, the owner cannot save layouts and stops using the hub. | main-flow | exhaustive | `15-11-mnb-red.txt`: planted copy prints 0 (check fails) | `15-11-mnb.txt`: real `hub/auth.js` prints 1 |

## Reflect and RSI
- reflect: skipped (reflect: none)
- instruction edits proposed: none
- rsi: skipped (reflect: none)

## Debt store (UNIFY)
- Discharged by this plan: none.
- DEBT-010 (owner's full sign-in check on the hosted site, trigger `phase:04`): still open. Owner's One Tap confirmation covers only the prompt, not the avatar menu or account deletion.
- Store counts after reconcile: 57 done, 21 open, 2 waiting, 1 dropped.

## Loop close
- Phase 15 is not complete (held on owner staging checkpoints, `phase-15-exit`), so no phase transition runs.
- Session reset: the config is `session_reset = plan`. This plan is closed, not followed by a planned next plan here, so no reset was run. Start the next plan in a fresh session if you want one.
