---
phase: 10-auto-tunnel-pairing
plan: 02
title: "The bridge owns its tunnel: supervisor, discovery, re-announce"
status: applied
applied_at: 2026-11-28T21:54+07:00
type: Summary
about: "vtradingview"
---

# 10-02 SUMMARY — the bridge owns its reachability

## What shipped

The bridge binary now supervises its own cloudflared quick tunnel and re-announces every new
`*.trycloudflare.com` URL to the hub with its own BRIDGE_TOKEN. Three surfaces, all behind
injected seams (D-036):

- `crates/mt5-bridge/src/tunnel.rs` (NEW): `TunnelProc`/`Cloudflared` (tokio::process, stderr
  piped line-delimited, kill-on-drop), the pure `discover_url` parser (substring scan, no regex
  crate), `supervise()` (spawn → stderr scan → publish → respawn with 1/2/5/15/60s capped
  backoff, reset on fresh discovery), `.bridge_tunnel` JSON state file beside `.bridge_offset`
  (write-then-publish, load-or-default), `exe: None` idles after one quiet line.
- `crates/mt5-bridge/src/announce.rs` (NEW): `Announcer`/`HubAnnounce` (workspace reqwest,
  rustls, 30s timeout), `Secret` newtype (Debug never shows the token; never logged, never in
  the state file), `run()` loop (startup seed from the file's last-known URL, then one announce
  per URL change; transient/5xx → capped 5/15/60/300s retry forever; 401/404 → stop with one
  line; 422 → `last_error` in the state file while serving continues; a later success clears
  it; absent HUB_ORIGIN/BRIDGE_ID → idle).
- `crates/mt5-bridge/src/main.rs`: `mod announce; mod tunnel;`, Config gains
  `hub_origin`/`bridge_id`/`cloudflared_exe` (all optional, exe-relative reads, real env never
  overridden, absent never refuses), two tasks spawned beside `offset_task`
  (target = 127.0.0.1:BRIDGE_PORT, never MCP's 22346), module doc names the side-band tasks and
  the env contract.
- `crates/mt5-bridge/Cargo.toml`: `[dev-dependencies] tokio = { workspace = true, features =
  ["test-util"] }` — paused-clock backoff tests (dev-only; D-005's workspace pin unchanged).

The four route bodies are untouched; the reboot chain (task → bridge → tunnel → announce) needs
nothing but files (AC-4 by construction: bridge.env + .bridge_offset + .bridge_tunnel).

## Task results

| Task | Status | Qualify |
|------|--------|---------|
| 1 tunnel.rs supervisor + parser | DONE | PASS — 49/49 (now 50 with Task 3's env test), parser mutation red→green |
| 2 announce.rs re-announce loop | DONE | PASS — sequence tests green, 401-retryable mutation red→green |
| 3 main.rs wiring + env contract | DONE | PASS — parity 33/33 exit 0, http.rs diff empty, clippy 0, fmt 0 |

Executed sequentially (D-034: no worktree isolation in this harness; Task 2 depends on Task 1,
Task 3 on both; both share main.rs's module declarations).

## AC results

- **AC-1** supervisor discovers/publishes/respawns: PASS. `the_supervisor_publishes_respawns_
  and_resets` walks a scripted fake through discovery (respawns 0) → exit (respawns 1) → exit
  undiscovered (respawns 2) → fresh discovery (respawns 0, backoff reset), the file matching the
  watch at every step; backoff progression pinned by `backoff_progression_is_capped`.
- **AC-2** announce loop: PASS. Startup seed from the file, one announce per URL change, empty
  URLs pass through, transient retries under explicit virtual advances (5s then 15s), 401/404
  stop after exactly one call, 422 recorded then cleared on success, idle when unpaired.
- **AC-3** parity surface does not move: PASS. `git diff --stat -- crates/mt5-bridge/src/http.rs`
  empty; `bash .paul/runs/check-mt5c.sh` bare exit 0, `DIFFER: 33/33 cases identical, 0
  differences` both passes.
- **AC-4** reboot durability file-driven: PASS by construction. Every boot input is a file
  beside the exe or in the state dir; the tunnel child and announce loop are the bridge's own
  tasks, so the ONSTART task alone restores all three roles. The live reboot observation
  remains the owner's DEBT-047 host session (phase 09's hold).

## Must Not Break

Sentence: "If the parity surface changes, every existing bridge user's hub integration breaks
on the next deploy." Check: the 33-case parity suite.

- Red (planted defect: additive `"planted":true` field in the /health body):
  `.paul/phases/10-auto-tunnel-pairing/10-02-mnb-red.txt` — `DIFFER: 32/33 cases identical,
  1 differences`, bare exit 1.
- Restore: `git checkout -- crates/mt5-bridge/src/http.rs`; `git hash-object` before and after
  both `3417f925b16022058fafa01ee552f58da6b5df18` (byte-exact, L-052/L-013).
- Green: `10-02-mnb.txt` — `33/33 cases identical, 0 differences`, `MT5C-OK`, bare exit 0.

Judge rounds: not run — `preferences.judge_rounds` unset (0 default).

## Decisions

None new (no `checkpoint:decision` tasks). Interface adjustments are deviations below, not
decisions; the arena candidate-B sketch remains the design authority.

## Deviations (auto-fixed, each verified)

1. **Plan named `crates/mt5-bridge/src/lib.rs`; the crate is binary-only** — `main.rs` holds the
   `mod` declarations, so `mod tunnel;`/`mod announce;` landed in main.rs and Tasks 1/2 wrote
   their modules without a lib.rs. Verified: `justrust test -p mt5-bridge` compiles and runs the
   new modules' tests.
2. **`AnnounceConfig` gained `state_file: PathBuf`.** The plan's sketch carried no path, but
   AC-2's "422 lands in the state file's last_error" is unsatisfiable without one. Verified by
   `records_422_in_the_state_file_then_clears_on_success`.
3. **`TunnelState` gained `last_error: Option<String>`** (plan interface listed url/updated_at/
   respawns). The shared state file needs the 422 record; `#[serde(default)]` keeps older files
   loading. The token never lands in the struct or file.
4. **`TunnelChild.wait` is `Pin<Box<dyn Future>>` outputting `io::Result<ExitStatus>`**, not the
   sketch's `impl Future<Output = ExitStatus>` — a named struct field cannot be impl Trait, and
   a failed wait must respawn the same way as an exit.
5. **BRIDGE_ID is an opaque `Option<String>`, not `Option<Uuid>`** — the hub's `Path<Uuid>`
   validates and answers 404 for a malformed id, which stops the announce loop per contract;
   avoids adding a uuid dependency to the bridge (D-005 discipline).
6. **Unclassified HTTP answers join the transient retry set.** The plan named transport/5xx/503;
   the superset (any non-2xx/401/404/422) prevents tight-loop retries on unforeseen answers
   (e.g. 429). 401/404 stopping is unchanged (mutation-proven).
7. **HubAnnounce's client carries a 30 s timeout** — a hung hub becomes a transport error (and a
   retry) instead of a stuck loop.
8. **`[dev-dependencies]` gained tokio's `test-util` feature** for `#[tokio::test(start_paused)]`
   — the backoff sleeps take no real time; dev-only, workspace pin untouched.
9. **The plan's check line says `python .paul/runs/check-mt5c.sh`; the script is bash** (R-7
   probe before running): executed `bash .paul/runs/check-mt5c.sh`.
10. **The announce loop clears `last_error` on a successful announce** — a later success must
    not leave a stale refusal beside a fresh URL on the status card.
11. ** tokio watch semantics**: the initial channel value is not a change — tests send after
    creation (`watch_at`), and `run()` relies only on real transitions (production-correct: the
    supervisor publishes on discovery/exit).

## Deferred rows

None new. DEBT-040/DEBT-042 live in 10-04; DEBT-047 (owner host run, hold 2026-12-04) is
untouched by this plan.

## Issues

- tokio watch fresh-receiver behavior (deviation 11) cost one test-design round; the production
  loop never depended on it.
- The supervisor's exit arm initially lacked its `break` (`async fn resumed after completion`
  under the scripted fake) — caught by the new tests, fixed before any claim.

## Skill audit

| Skill | Invoked | Notes |
|-------|---------|-------|
| /architect | plan-time | the plan's Interfaces block (pstack stage = plan; APPLY ran in-session) |
| /paul-security | not loaded (optional row) | substance applied in-design: Secret newtype, token never logged or state-filed, argv-only spawn, rustls client; whole-diff review is UNIFY's |
| context-budget, i-have-adhd, ultracave, antislop, ponytail | yes | loaded at resume, applied through the session (AGENTS.md rule) |

## Reflect and RSI

reflect: pstack, but 10-02 is not the phase's last plan — deferred to the phase close (the
UNIFY of 10-04). No findings routed to experiments.

Learnings delta: +2 added (L-061 tokio watch initial-value, L-062 select! completed-future
re-poll), 0 bumped, 0 promoted, 0 removed. The store stays over its 30-row ceiling (62 active)
— the one-time archive sweep remains owed housekeeping, recorded at 10-01's close.
rules: +0, decisions: +0, debt: +0 added, 0 discharged.

### Verification caveats

- Tests and the parity suite ran on the working tree, which also carries 10-01's uncommitted
  hub-core changes; neither enters the bridge binary's inputs (the suite builds only
  crates/mt5-bridge with its fake MCP terminal and the Python oracle), so the shared-tree
  caveat is nominal for this plan's surfaces. Both applies stay UNIFIED != LANDED until the
  phase-close commit (auto_commit false).

## Next-phase readiness

- The bridge side of phase 10 is complete: tunnel + announce + env contract all behind seams.
- 10-03 (manager shrink) can code against the shipped contract: CLOUDFLARED_EXE, HUB_ORIGIN,
  BRIDGE_ID in bridge.env; `.bridge_tunnel` JSON {url, updated_at, respawns, last_error}; the
  announce route is 10-01's `POST /api/me/mt5/paired/{id}/announce` {token, url}.
- CI-unproven on this tree (auto_commit false; the phase commit lands at phase close).
