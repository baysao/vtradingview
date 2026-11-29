# 10-04 SUMMARY — the phase's debt rows: DEBT-042's dispositions + DEBT-040's gate probe

Applied 2026-11-29 (same session as the 0.3.15/0.3.16 manager deploys; resume → the owner's
"go" routed to /paul:apply 10-04). Both tasks DONE, both qualify PASS on the first full pass
(Task 1's tests needed two test-side fixes before qualify — see Deviations).

## What shipped

### Task 1: DEBT-042's three dispositions — DONE (qualify PASS)

- **(a) Boot re-arm (Medium 1)** — `rearm_bridge_token_secrets(st)` in `crates/hub-core/src/lib.rs`,
  called in the hosted `AppState::start` after assemble, before the first request can be served.
  New store statement **B13** (`list_all_sealed`: `SELECT id, token_enc, url FROM mt5_bridges`,
  single-table, no function — D-014). Each row's seal opens once (`crypto::open` with
  `bridge_key(st)`); the token and the URL's query join the ring via `add_secret`. A corrupted
  row is one warn line, never a boot failure. The discharge anchor is the boot line
  `VTV-BRIDGE-REARM: {n} named bridge token(s) joined the log redaction set at boot` — exactly
  one line in lib.rs, which is what DEBT-042's check greps (debt.py's `expect` is substring
  containment, so the marker must appear on exactly one line).
- **(b) Row cap + eviction (Medium 2)** — `store::MAX_BRIDGES_PER_USER = 8` (const, not a knob;
  rationale below). The cap check sits in `register_for_user` (`routes/mt5.rs`) BEFORE the vet
  and any dial, refusing with **409** and the exact cause "bridge cap reached: at most 8 bridges
  per account (you have N); unregister one first" — `register_for_user` is the ONE registration
  sequence both the session route and the pairing route call, so one check covers every creation
  path. The count rides B2 (`list_for`) because D-014 forbids COUNT functions. Eviction:
  `BridgeClient::evict(id, Option<(host, port)>)` retains out every pinned client for the
  deleted (host, port) (the key carries vetted addrs a delete cannot know; another live bridge
  on the same host merely rebuilds on next use) and always removes the bridge's permit pool;
  `evict_deleted_bridge(st, id, url)` also calls the existing `BridgePollers::stop_bridge`
  (10-01's announce hook), so no orphaned per-(bridge, symbol, tf) task outlives the row. Wired
  on BOTH delete paths: the owner `DELETE /api/me/mt5/{id}` (fetches the row for its URL first)
  and the revoke path (`announce_view` for the URL, then evict).
- **(c) Guard classes (Low)** — `bridges/guard.rs`: v4 gains `0.0.0.0/8` non-exact ("this-network
  (0.0.0.0/8) address"), `240.0.0.0/4` ("reserved (240.0.0.0/4) address", broadcast 255.255.255.255
  stays the earlier broadcast reason), `198.18.0.0/15` ("benchmarking (198.18.0.0/15) address");
  v6 gains the `::/96` IPv4-compatible form ("ipv4-compatible (::/96) address") that
  `to_ipv4_mapped` does not cover, ordered after `is_unspecified` so `::` keeps its existing
  reason. The 17-case fixture table grew 6 cases (both ends of each range).

### Task 2: DEBT-040's identity probe — DONE (qualify PASS)

`.paul/runs/gate_all.py`:
- **The runner builds and starts its OWN fresh hub-server** (auth-off, the DEBT-035 base) on a
  port it chose — build via justrust (cargo fallback), spawn with `HUB_HTTP_PORT`/`HUB_STATIC_DIR`
  /`HUB_LOG_DIR=<tmp>/vtv-gate-logs`, wait /api/health up to 60 s, kill in a finally. Early exit
  or a dead port refuses with the L-029 cause. `SKIP_BUILD=1` keeps the caller's server but
  **refuses the default base blind** (`SKIP_BUILD=1 needs an explicit --base`).
- **`probe_server(base, expected)`** — the identity probe (DEBT-040; the debt check greps the
  one def line for `identity`, count must be 1): the base's port must be the runner's own, and
  the served `/SOURCE.txt` digest must equal the repo file's; mismatch refuses with the named
  cause before any gate runs.
- **Receipt stamps**: every receipt and the manifest carry `stamp {port, commit, static_sha,
  started}`; `--check-receipts` fails a receipt stamped for another run, an unstamped manifest
  (pre-DEBT-040 receipts), plus the existing missing/stale/failed rules.

## Verification (bare exits, R-8)

**Contamination caveat (shared tree):** every check below ran on the working tree that also
carries the uncommitted 10-01..10-03 applies and this session's 0.3.15/0.3.16 manager work
(auto_commit false; the phase commit lands at phase close). Green here proves the CURRENT tree,
not any single plan's commit in isolation — the same caveat every phase-10 plan's verification
carries; the phase commit is what makes the state durable.

| Check | Result |
|---|---|
| `cargo fmt --all --check` | exit 0 |
| `justrust clippy --workspace --all-targets -- -D warnings` | exit 0 |
| `justrust test --workspace` | exit 0 (hub-core suites incl. the three new engines tests, both engines; Postgres leg SKIPPED without `VTV_TEST_PG_URL`) |
| ECHO redaction-from-boot test (AC-1) | green; mutation m1 (skip the re-arm) red — the raw token lands verbatim |
| Cap refusal test (AC-2) | green; mutation m2 (cap removed) red — 422 instead of 409 |
| Eviction test (AC-2) | green — the poller sends its status frame and the stream ends after DELETE |
| Guard fixture table (AC-3) | green; mutation m3 (::/96 dropped) red — its case fails |
| gate_all on its own server (AC-4) | green — 8/8 gates, stamped receipts, `--check-receipts` exit 0 |
| gate_all negative controls | foreign server (serves a different SOURCE.txt) refused exit 2 "fingerprint mismatch … a stranger's server"; SKIP_BUILD without base refused |
| `debt.py --run-checks` | DEBT-042 + DEBT-040 discharged (done=35, waiting 17→15, 0 overdue) |

## AC Result

| Criterion | Status | Evidence |
|-----------|--------|----------|
| AC-1: redaction is live from boot | Pass | `redaction_from_boot_echo` green on the REAL `AppState::start` path; m1 red; the anchor line `VTV-BRIDGE-REARM` fires at boot |
| AC-2: the cap is preventive and eviction is clean | Pass | `the_cap_refuses_before_any_row_exists` (409 + exact cause, count unchanged) + `delete_evicts_the_poller` (status frame, then stream end) green; m2 red; `evict_removes_the_deleted_bridges_caches` green |
| AC-3: the guard closes the review's classes | Pass | the extended fixture table green (6 new cases, exact cause texts); m3 red |
| AC-4: gate_all certifies the server it started | Pass | own-server run 8/8 with stamped receipts; foreign server refused exit 2 before any gate; `--check-receipts` validates stamps; mnb red/green |

Mutations were surgical edits with verbatim restores (L-003/L-052/L-013); after every restore
the touched suites re-ran green.

## Must Not Break

Sentence: "If gate_all measures a stranger's server, every design receipt it stamps certifies
nothing." The mnb vehicle is the foreign-server negative control (the plan's `--check-receipts
against a mismatched base` shape has no base parameter; the refusal path is the run path, so the
negative control exercises the same comparison — recorded here as the vehicle).

- RED (`10-04-mnb-red.txt`): comparison inverted to always-true → the stranger's server was
  measured and its receipts stamped (6 failing checks, exit 1) — no refusal. Exactly the
  certification-nothing defect.
- GREEN (`10-04-mnb.txt`): restored → refused exit 2 with the fingerprint-mismatch cause.
- After the mutated run, `current/` held foreign-stamped receipts; the real run regenerated
  them (`--pages hub.html,settings.html`, 8/8 green, check-receipts exit 0).

Judge rounds: `preferences.judge_rounds` unset (0) — not run, per the skill.

## Decisions made at apply

- **`MAX_BRIDGES_PER_USER = 8`**: the default layout is eight charts and one bridge per host is
  the measured norm, so eight seats fit a host-heavy owner with room to spare while a
  compromised session cannot fill the table. A const per the plan's scope limits; revisit as a
  knob only if a real owner hits it.
- **Cap refusal is 409 Conflict** (the resource-state conflict; the cause names the remedy).
  The Settings panel renders the cause verbatim, so no frontend change rides on the code.
- **The accepted residual of the preventive form**: the cap is check-then-insert, so two
  concurrent registers at the cap could both pass the count. This is the plan's own
  prescription ("INSERT-time check, not count-and-undo"); an airtight form needs a DB-side
  constraint that D-014's single-table rule does not accommodate. Bounded by the cap's own
  scale (one user, one extra row, worst case).

## Deviations (all auto-fixed, verified)

1. **`files_modified` drift**: the plan named `net.rs` for the guard work, but the guard lives
   in `bridges/guard.rs` (the DEBT-042 note's own file:line was right; the plan's list was
   wrong). `net.rs` is untouched.
2. **Route files beyond `files_modified`**: the cap check and the eviction wiring live in
   `routes/mt5.rs` (the shared `register_for_user` + the DELETE route) and `routes/pairing.rs`
   (the revoke path's eviction + import). The pairing SURFACE is untouched (the wire contract,
   refusal texts, and the announce route are byte-identical); the revoke route gained one read
   (`announce_view` for the URL) and the eviction call — resource cleanup, not a contract change.
3. **`tests/common/hosted.rs`: `hosted_cfg` made pub** — the ECHO test drives the REAL
   `AppState::start` (the re-arm runs only there), and the config constructor was private.
4. **Pre-existing clippy 1.95 lint fixed**: `routes/pairing.rs:59` needless borrow
   (`mint_pairing_code(&member)` → `(member)`) — untouched code that the new toolchain's
   `-D warnings` gate now refuses; one-character fix.
5. **Empty `mod tests` + unused import removed from pairing.rs** — a leftover of the morning's
   pairing revert that would have failed the same gate.

## Test-side lessons caught by qualify (recorded for UNIFY)

- The ECHO test's first shape was **vacuous twice over**: a `Bearer …` echo is redacted by the
  logbus STATIC patterns alone (mutation m1 initially passed — the mutation caught the vacuous
  test, which is the mutation doing its job), and a `tok-<32-hex uuid>` unique token tripped the
  32-hex static floor. Final shape: a 12-hex run marker prefixes the line and the token (below
  every static floor), and the ring reloads persisted rows from `hub/logs` (the default
  HUB_LOG_DIR), so the assertion picks exactly this run's row by its unique marker.
- justrust reported one stale-binary pass during the mutation sequence (a run against a
  pre-link binary); the direct binary run exposed it. Re-ran every mutation claim with a fresh
  bare-exit run after.

## Debt store delta

- DEBT-042 done, DEBT-040 done (the discharge is the TOML diff; both checks flip on the
  discharge-record evidence and pass).
- No new rows: no deferral arose — every deviation above landed and verified inside the plan.
- Still open on this phase's books: DEBT-051 (scheduled 2026-12-12), DEBT-053 (2026-12-13),
  DEBT-052 (the owner's checkpoint, `event:owner-approves-10-03`).

## Skill audit

| Expected | Invoked | Notes |
|----------|---------|-------|
| context-budget, ponytail, antislop, i-have-adhd | yes | AGENTS.md session rules; loaded at resume |
| /architect | yes (plan) | the plan's Interfaces block carried the sketch (pstack stage = plan) |
| /paul-security | not loaded (optional) | per-task row, optional under `security_audit`; the trust-surface requirements came verbatim from the phase-07 review dispositions and are test-enforced (AC-1..3) |
| pstack | disabled for APPLY | `pstack_stage: plan`; APPLY ran in-session per the config |

## Next-phase readiness

Phase 10's four plans are now applied (10-01..10-04, all with SUMMARYs). What UNIFY must
reconcile: the pairing revert (10-01's summary describes a reverted surface — the owner decision
is recorded in STATE.md), this plan's deviations 1-5, and the 0.3.15/0.3.16 owner-iteration
releases that shipped between 10-03 and this apply. The phase commit carries all of 10-01..10-04
trees + this session's files (auto_commit false — the owner asks first). DEBT-052 (the owner's
checkpoint) and DEBT-047 (the phase-09 host run, hold until 2026-12-04) remain owner-side.

## Artifact inventory (UNIFY, before the flip)

Untracked files this plan (and its session) produced, all landing with the phase commit —
DEBT-054 rows the set; DEBT-055 carries the test-pollution cleanup:

- `.paul/phases/10-auto-tunnel-pairing/10-04-SUMMARY.md`, `10-04-mnb-red.txt`, `10-04-mnb.txt`
  (the SUMMARY and the must-not-break evidence pair).
- `.paul/ds-receipts/current/*` — MODIFIED (tracked): the regenerated stamped receipts.
- `crates/hub-core/hub/` — untracked NEW: the hosted suites' LogBus wrote `hub/logs` under the
  CRATE (the config default `HUB_LOG_DIR=hub/logs` resolves against the process cwd). L-008's
  family: tests must not write the repo tree. DEBT-055 cleans the dir and points the test
  config's log dir at a temp path.
- `crates/mt5-manager/nul` and repo-root `nul` — Windows device-name accidents from a redirect;
  delete at the phase commit (named in DEBT-054's title).
- Pre-existing uncommitted session work the same commit carries: `crates/mt5-bridge/src/
  {tunnel,announce}.rs`, the mt5-manager 0.3.15/0.3.16 surface, the archived handoff, the
  DELETED `pair_callback_peek.toml`.

## Reflect and RSI

- reflect: [skill: reflect (pstack)] ran 2026-11-29 in the resumed session — 3 lenses
  (judgment / tooling / divergent) + synthesizer over 10-01..10-04-SUMMARY.md, deduped
  against the LEARNINGS store. 16 Accepted findings: 13 LEARNINGS writes filed directly
  (8 bumps with evidence appends — L-003→9, L-055→4, L-038→2, L-008→2, L-013→6, L-024→4,
  L-029→5 + its stale DEBT-040 clause fixed, L-031→2; 5 new candidates L-063 dotenvy
  backslash, L-064 WebView2 renderer a11y, L-065 manager-own-workspace test path, L-066
  fake-bridge-on-a-guard-allowed-host, L-067 the registry release dance) and 3 items
  PENDING OWNER YES (below). Debt: DEBT-056 (fb-a/fb-b fixtures on the production registry
  root), DEBT-057 (the reload no-re-mask defect — CONFIRMED by the security review), DEBT-058
  (Rustrak scrub: bug_report free text + CommandError text + the sentry ErrorLayer bypass),
  DEBT-059 (LEARNINGS ceiling sweep, 67 active vs 30), DEBT-060 (the phase-10
  security-review dispositions) filed. DEBT-052's checkpoint steps re-baselined to the
  typed-code flow the owner shipped (0.3.8-0.3.16); DEBT-053 widened to name hub-server.
  Rejected 2 (L-027 bump would double-count; L-059 bump is not an occasion), backlog 1
  (shared capture-path redaction helper — folded into DEBT-058's check_note).
  The deferred whole-diff /security-review ran in this session BEFORE the phase commit:
  no Critical/High; 2 Medium — the /ws upgrade has no Origin check (DEBT-060) and the
  reload re-scan gap (DEBT-057, now a confirmed defect); 2 Low (adjacent guard classes →
  DEBT-060; the sentry ErrorLayer bypass → DEBT-058); 6 Info accepted with reason
  (evict-by-(host,port) rebuild, bug_report structural shape, token-tail panel-local,
  Q1/Q4 clean, the pre-existing manager DSN line vs AGENTS.md policy — recorded here).
- instruction edits proposed (PENDING OWNER YES): SPECIAL-FLOWS R-14 (a plan that defers
  /security-review to UNIFY must have that UNIFY — or the reflect, before the transition
  commit — record the run or a waiver) and R-15 (a mid-phase revert that deletes a
  human-verify checkpoint's surface re-baselines the checkpoint at the revert's UNIFY),
  the paul-handoff skill clause (every built/deployed claim in a handoff carries the
  bare-exit command that proves it), and the L-055/L-031 rule-text extensions.
- rsi: no candidate — every finding is a hit or a store row; none names a before-and-after
  experiment hypothesis.
- ledger: added hub/settings.html (appearance ledger; ~/.huashu-design/, machine-local).
