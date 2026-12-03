---
phase: 15-mxv-smart-cache
plan: 19
status: unified 2026-12-04 (Task 6 rejected by the owner; AC-6 unverified, DEBT-105; AC-3 fails on dev, DEBT-106)
date: 2026-12-04
type: Summary
about: "vtradingview"
---

# 15-19 SUMMARY: mise and pitchfork run dev and host the same way, no systemd

## What changed (623de8e, 3229323, 0d470e7)
- `pitchfork.toml`: one daemon `vtradingview` = `mise run vtv:serve`. `mise-tasks/serve` runs redis, the hub and
  symbols-loop as one group (owner: "One daemon, one group"); any member exiting restarts the group; redis saves on
  a clean stop. `mise-tasks/svc` starts each member with host settings (/etc/vtv/env, mise vtv, REDIS_DIR) or dev
  settings (.env, debug hub). `mise-tasks/stack` behind `mise run up|down|status|logs|restart`.
- Host: `/app/pitchfork.toml` (copy `ops/app/`) holds `caddy` and `vtradingview` as peers (owner: the repo is a
  daemon at caddy's level). `/app/.mise.toml`: pitchfork pin, `caddy:cap` (file capability, owner choice), up/down/status.
  Boot: ubuntu crontab `@reboot cd /app && mise run up`.
- `mise-tasks/deploy`: `deploy <version> <ref>`, pin in git-ignored `mise.host.local.toml`, restart, smoke. No systemctl.
- Removed the systemd generator (service-units, serve-all). `ops/redis.conf` shared. Windows: `scripts/native.ps1`,
  `scripts/redis-cli-win`, pid record for `serve --stop`.

## Acceptance criteria
| AC | Result | Evidence |
|----|--------|----------|
| AC-1 same files | PASS | one pitchfork.toml and task set; host differs by MISE_ENV and /etc/vtv/env |
| AC-2 dev up/down | PASS | 15-19-dev-updown.txt (redis on 16381: 16379 held by a stray dev redis) |
| AC-3 crash restart | PASS host, FAIL dev | host 2.55 s, 4.59 s; dev (Windows) 11, 15, 17 s wall clock, over 15 s (DEBT-106) |
| AC-4 host cutover | PASS | units disabled, one of each process, site codes unchanged |
| AC-5 redis data | PASS | 5344 = 5344 and 5346 = 5346 across group restarts |
| AC-6 boot | NOT RUN | owner rejected the reboot test (DEBT-105) |
| AC-7 deploy | PASS | `mise run deploy 0.3.38 623de8e` -> DEPLOY OK |
| AC-8 hosted checks | PASS | health 200, /admin/ 404 signed out |
| must-not-break | PASS (bounded) | red: plant retry = 0, health not back; green: back; check fixed at UNIFY to a wall-clock deadline (15-19-mnb.txt) |

## Deviations
- Design amended twice by the owner during APPLY: one group daemon as a peer of caddy under /app; `mise run`
  instead of `bash` in the daemon (needed a `vtv:serve` name: a bare `serve` resolves to /app's caddy task).
- Cutover started hub 0.3.33 from a stale pin for about 30 s; redeployed 0.3.38; pin raised.
- /etc/vtv/env had no final newline; the appended REDIS_DIR joined the last line; repaired.

## Debt
- DEBT-103 (hub sandbox gone, owner decides), DEBT-104 (stale /opt/vtv README sections), DEBT-105 (boot unverified), DEBT-106 (dev restart over 15 s).
- Stray dev redis pid 26572 on 16379 (owner to stop). apt redis package and backup dumps still on the host.

## Unify
- Skill audit: SPECIAL-FLOWS rows are all UI (design and frontend); no task built or changed a page, so every row is n/a.
- The must-not-break check counted loop iterations, not seconds; fixed in the plan, and the dev result corrected to FAIL.

## Reflect and RSI

- reflect: skipped (reflect: none)
- instruction edits proposed: none
- rsi: skipped (reflect: none)
