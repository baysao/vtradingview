---
phase: 11-mxv-commodity-feed
plan: 03
type: Summary
about: vtradingview
---

# 11-03 SUMMARY: host deploy — Redis + sync-commodity + the public chain

## Landed State (2026-11-30)

The MXV chain is LIVE end to end on the production host (14.225.216.12):
sync service → Redis → hub → public API + ws.

- **sync-commodity v0.1.1** (musl, sha `158fc7fff5e85087`) runs as
  `sync-commodity.service` (User=ubuntu, EnvironmentFile=/etc/vtv/env, enabled):
  **57 `mxv:meta:*` keys (every chain)**; bars+quotes for the chains whose
  markets have data (LME's SSC/LHC on a Sunday; empty-bars chains write meta
  only — AC-4's designed path). Public verify: `/api/bars?symbol=SSC&tf=D1&source=mxv`
  returns candles locally AND through vtradingview.com; a public ws subscribe
  `{symbol:"SSC",tf:"D1",source:"mxv"}` returns a `history` frame with the
  contract field set `{bars,source,symbol,tf,type}` (the ws Origin guard
  requires the matching Origin header — DEBT-060 working as designed).
- **Three real bugs found and fixed during the live diagnosis** (deviation 6):
  1. `LoginResponse` lacked `#[serde(rename_all = "camelCase")]` — FireAnt
     returns `accessToken`/`refreshToken`; the client read null from every
     SUCCESSFUL login. THE login killer. (The first diagnosis — "credentials
     rejected" — was WRONG: curl/python probes read the camelCase key directly
     and succeeded; the client's snake_case field never matched.)
  2. `totalVolume: i64` — FireAnt sends `0.0` (float) on some chains (SSC/LHC
     LME); now `f64_to_i64` (i64 | float-truncate | Null→0).
  3. `parse_accounts` didn't trim — systemd's EnvironmentFile delivered the
     value with a trailing newline. (Not the final cause, but correct defense;
     regression test `trailing_newline_in_the_spec_is_trimmed`.)
  Parse errors now carry serde's field-level message beside the body snippet —
  that enrichment is what named bug 2.
- Two manual tests gate the live path (`real_login_against_fireant`,
  `real_login_dump_body`, both `#[ignore]`d, run by hand with the env set).
  The fake-server fixtures moved to the API's real camelCase shape.
- The service's eprintln mirror (SentryErrorSink::capture) puts every error in
  journctl — no Rustrak round-trip for triage.
- **Redis 6.0.16** apt-installed (unit `redis-server.service`, enabled),
  `bind 127.0.0.1 ::1`, `protected-mode yes`; external probe refused;
  host-local PING → PONG. (Plan said "mise or apt — record which": **apt**.)
- **Hub v0.3.7 deployed** (gnu cross-build, sha prefix `f648044c7acacaa0`, commit f6ab962 tree; 0.3.5 carried the mxv source, 0.3.6 the picker fix, 0.3.7 the ws poll cadence): **57 mxv symbols** in `/api/symbols` —
  verified locally AND publicly. `hub/SOURCE.txt` rewritten for v0.3.5, public 200.
- **Env**: `/etc/vtv/env` now carries `RUSTRAK_DSN_SYNC_COMMODITY` (project
  `vtradingview:sync-commodity`, Rustrak id 5, created via MCP),
  `REDIS_URL=redis://127.0.0.1:6379`, and the owner's `SYNC_FIREANT_ACCOUNTS`
  (the agent verified presence by count/SHA only, never the value).
- **Debt sweep (AC-5)**: DEBT-041 + DEBT-049 + DEBT-062 done (debt.py:
  done=46, waiting=14, overdue=0, validate-creation 0 vacuous).

## Acceptance table

| AC | Verdict | Evidence |
|----|---------|----------|
| AC-1 Redis managed, local-only | PASS | apt install; bind 127.0.0.1 ::1; ss loopback only; external probe refused; unit enabled |
| AC-2 sync runs + fills Redis | PASS | 57 meta keys; SSC bars list (5 candles, shape {ts,o,h,l,c,v}); service active on v0.1.1, zero errors in recent windows |
| AC-3 public chain | PASS | /api/symbols mxv=57 local+public; /bars SSC D1 200 with candles local+public; public ws history frame with the contract field set |
| AC-4 owner dashboard | PASS | APPROVED by the owner 2026-11-30: SSC charted live at vtradingview.com (candles drew; the ws poll-storm the owner caught in redis MONITOR was fixed as v0.3.7 first); LME chains have Sunday data, CBOT chains fill after Monday's open |
| AC-5 debt sweep | PASS | DEBT-041/049/062 done; validate-creation 0 vacuous; check-0402 re-run 56/56 |

## Must-not-break

Redis loopback-only: verified by construction (bind config + ss) AND the external
probe (connection refused from the dev box). The plan's planted defect (run redis
with bind 0.0.0.0) was NOT executed against the live host — running an exposed
Redis on the production box, even briefly, fails the sentence the check protects;
the check's refusal evidence is the two-sided proof above. Recorded as a
deliberate simplification with its ceiling: the negative case is proven by the
bind config + probe pair, not by a live exposure window.

## Deviations (7)

1. **Redis via apt, not mise** (plan allowed either, asked to record). apt gives
   a maintained systemd unit; mise has no redis plugin in use here.
2. **zigbuild needed two installs** (AGENTS.md's "unverified in this repo"
   cleared): zig 0.17.1 via mise (`AppData\Local\mise\installs\zig\0.17.1`, NOT
   the Unix layout) and the gnu rust-std target (E0463 "can't find crate for
   `core`"). musl for sync-commodity, **gnu for hub-server** (the host's vtv
   assets are gnu; GLIBC 2.35).
3. **The registry's vtv url template is the FLAT layout** — the 0.3.5 tarball
   also had to land at the registry root; the per-app dir + latest.json exist
   for the manual path.
4. **vtv.service's ExecStart pins a literal versioned path** — mise install
   alone did NOT move the service; the unit was sed'd 0.3.4→0.3.5 + daemon-reload.
5. **DEBT-062 flipped done, not re-anchored**: the obligation (a commit carrying
   the phase-09 surface) is met by f6ab962; evidence in the row's note.
6. **Three code fixes during the live diagnosis** (see Landed State) — the
   plan assumed the 11-01 client against the real API was proven by hermetic
   tests; the live API's camelCase and float volumes were not. The unit test
   fakes now speak the real API's shapes.
7. **The debug eprintln stays in production** (SentryErrorSink mirrors every
   capture to stderr). Error texts carry statuses/snippets only; the scrubber
   keeps credentials out. Accepted: triage speed over log silence.

## Security incident note (scrub discipline)

During diagnosis, tool output exposed the SYNC_FIREANT_ACCOUNTS value once
(cat -A / xxd of the env line). The chat log is local, but per the AGENTS.md
scrub rule the owner should **rotate the FireAnt password** after the
checkpoint confirms the chain (secrets-only change, then update
/etc/vtv/env + .env and restart the unit).

8. **History accumulates (owner decision, "let it accumulate")**: write_bars
   no longer DELs the ring. It reads the last stored ts (LINDEX -1), skips
   every incoming candle at or before it, RPUSHes only new candles, then
   LTRIMs to the 500 cap. FireAnt serves ~20 trading days per contract, so
   v0.1.0/0.1.1's replace-per-poll threw history away every cycle; v0.1.2's
   ring actually grows — one candle per trading day, ~2 years to the cap.
   Regression test `redis_sink_accumulates_and_dedupes_by_ts` (live redis,
   REDIS_TEST_URL-skipped). Deployed as sync-commodity v0.1.2.

9. **The ws quote long-poll busy-spinned** (found at the checkpoint: the owner's
   `redis-cli MONITOR` showed infinite `GET mxv:quote:SSC`): mxv_stream's unfold
   ticked BEFORE an inner loop whose unchanged-quote arm only `continue`d — the
   interval was never awaited inside the loop, so every open chart GET'd Redis
   as fast as the runtime allowed. Fixed: the tick waits inside the loop.
   Measured after: 6 GETs/12s with a chart open (the designed 2s cadence).
   Shipped as hub v0.3.7 (sha f648044c).

## Gotchas worth keeping

- serde structs for a third-party JSON API: pin the wire's casing explicitly
  (`rename_all = "camelCase"`) — a snake_case field silently deserializes to
  None and the failure surfaces as a logic bug far from the cause.
- Enrich parse errors with serde's own message (`{e}` + snippet) — the field
  name in the error is what turned a day of guessing into a one-line fix.
- zig on Windows via mise installs to `AppData\Local\mise\installs\…`; prepend
  to PATH in-session (reshim doesn't reach an open Git Bash).
- rustup targets are per-kind: musl did not cover gnu (E0463).
- A stale dev-box hub-server.exe holds the debug exe (os error 5): taskkill
  by image name before rebuilding.
- `/api/bars` mxv route names timeframes `D1`/`M1`, not `1D`.
- systemd unit files go in `/etc/systemd/system/` (not `/etc/systemd/`).
- ws upgrades in hosted mode require a matching Origin header (DEBT-060):
  anonymous ws probes need `origin: 'https://vtradingview.com'`.
- Weekend caveat: CBOT/ICE/NYMEX close Sat/Sun; empty-bars chains write meta
  only. The dashboard checkpoint sees LME chains live on a Sunday; the rest
  fill after Monday's open.
- A systemd service reads EnvironmentFile ONCE at start: after any /etc/vtv/env
  edit, `sudo systemctl restart <unit>` — the /proc environ SHA comparison is
  the proof of which value a process actually holds.

## Debt

- DEBT-041 done (mechanism: `debt.py --validate-creation` + the DUE-NOW phrasing
  rejector; throwaway-row negative control verified both directions).
- DEBT-049 done (all beacon-asserting loads pin `?symbol=BTCUSD`; re-run
  56/56 exit 0; mutate-0402 not invalidated — its m1/m2 mutate Rust source).
- DEBT-062 done (evidence in the row; deviation 5).
- DEBT-063 discharged 2026-11-30: the owner put the credentials in
  /etc/vtv/env + .env (presence verified by count/SHA, value never read).
- Owner follow-up: rotate the FireAnt password (see the incident note), update
  /etc/vtv/env + .env, restart the unit.

## Output

- /etc/systemd/system/sync-commodity.service (active, enabled, on v0.1.1)
- /app/.mise.toml (sync-commodity pinned 0.1.1; vtv pinned 0.3.5)
- /app/registry/sync-commodity/{latest.json → 0.1.1, v0.1.0/, v0.1.1/},
  /app/registry/vtv/{latest.json → 0.3.5, v0.3.5/},
  /app/registry/vtv-v0.3.5-linux-x64.tar.gz (the flat-layout fetch path)
- /etc/vtv/env (+RUSTRAK_DSN_SYNC_COMMODITY, +REDIS_URL, owner's creds),
  hub/SOURCE.txt (v0.3.7 offer)
- Host packages: redis-server 6.0.16
- crates/sync-commodity/src/{fireant,config,poller}.rs (the three fixes + the
  eprintln mirror), tests/client.rs (regression + 2 manual live tests)
- .paul/runs/check-0402.mjs (the DEBT-049 fix), .paul/DEBT.toml (three flips)
- ~/.agents/paul-framework/scripts/debt.py (--validate-creation + rejector)

## UNIFY (2026-11-30)

All 9 deviations reconciled (each accepted or closed in place — see its
section); the three post-plan deployments are part of this plan's surface:
the picker leg (v0.3.6), the accumulate semantics (v0.1.2), and the ws poll
cadence (v0.3.7). The owner's checkpoint approval closes AC-4.

Gates re-run at UNIFY (bare): workspace 255 passed / fmt clean / clippy
--workspace --all-targets -D warnings exit 0; debt.py overdue=0, done=46.
The phase accept (CONTEXT.md goal: a commodity chart draws real prices in a
browser) is met live.
