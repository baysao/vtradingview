# Decisions

<!-- One entry per decision, newest last. Never edit a decided entry: supersede it
with a new entry that names the old id. -->
## D-001: Local mode for charts only; MT5 only through bridges
- **Date:** 2026-11-23  **Plan:** 01-01  **Status:** decided
- **Decision:** `hub-server` keeps a supported local mode: `AUTH_ENABLED=false`, no database, bound to `127.0.0.1` only (refuses any other bind with auth off). Local mode serves charts and the free feeds. Local MT5 (`LOCAL_MT5`) and SSH Remote MT5 (`arm`) are not ported; MT5 returns in Phase 07 through per-user bridges, where the SSRF guard allows loopback bridge URLs only when auth is off. `/api/symbols` drops `mt5` and `arm`; `ws_port` stays one phase with value 8770 until `hub/lab.js` derives the URL. `/api/restart` and the arm SSH code are not ported; the Restart button keeps reconnecting the free feeds. `start.bat` and `start.sh` are rewritten to run the Rust binary. The last Python release is tagged `python-final`.
- **Why:** Phases 01 and 02 must run without a database and Google keys anyway, so local mode costs almost nothing; it keeps the AGPL self-hosted promise; porting Local MT5 and arm would be replaced by Phase 07 bridges. Rejected: (a) drop self-hosting (breaks existing users, no gain), (b) port both MT5 paths in Phase 01 (throwaway work).
- **Evidence:** owner chose "Accept (c)" at the 01-01 gate, 2026-11-23; resolves escalation E1 in `.paul/design/reviews/vtradingview/goldfish_review_report.md`.

## D-002: Keep today's websocket protocol; share upstreams per symbol
- **Date:** 2026-11-23  **Plan:** 01-01  **Status:** decided
- **Decision:** `/ws` keeps the Python protocol exactly: one subscription per socket; the client sends one untyped `{source, symbol, tf}` and a new message replaces the stream; the server sends `history` (`bars`), `bar` (`bar`, `sent`, optional `trade_ms`, `lag_ms`), `status` (`msg`) and `error` (`msg`), plus one additive optional field `kind: "capacity"` on `error` for the global-cap refusal. Limits: 24 sockets per client IP; no per-connection subscription cap. FeedHub opens one upstream per `(source, symbol)` with a bar builder per timeframe beneath it; `FEED_MAX_SYMBOLS` counts `(source, symbol)` pairs. `hub/lab.js` changes only `wsUrl()`.
- **Why:** the contract suite can compare `/ws` against Python only if the protocol is unchanged, which is the gate for deleting Python; upstreams are per-symbol trade or tick streams (`hub/server.py:346` Binance `@aggTrade`, Deriv `ticks`), so keying on timeframe opened duplicate upstreams. Rejected: one multiplexed socket per tab (rewrites `lab.js`, breaks parity for `/ws`).
- **Evidence:** owner answered "your assumption" to the recommendation at the 01-01 gate, 2026-11-23; resolves R1, R2 (implementation_readiness_report.md), N1, N2 (intermediate_zoom_out_report.md).

## D-003: Keep `mt5` and `arm` as "off" in /api/symbols (amends D-001)
- **Date:** 2026-11-23  **Plan:** 01-01  **Status:** decided (owner approved with the Phase 01 plans, 2026-11-23)
- **Decision:** `/api/symbols` keeps the keys `mt5` and `arm` with the constant value `"off"` (exactly what Python sends with both disabled) and keeps `ws_port` (8770). `hub/lab.js` keeps reading them; only `wsUrl()` changes. This replaces the D-001 sentence "`/api/symbols` drops `mt5` and `arm`" and the spec item 12 removal of `LabMT5Status` / `LabARMStatus`.
- **Why:** `hub/lab.js:95-97` warns in the console unless each value is `"ok"` or `"off"`, and the browser edit is limited to `wsUrl()` (D-002). All three /architect candidates and the cross-judge reached this independently.
- **Evidence:** `hub/lab.js:95-97`; `hub/server.py:129`, `747`; `.paul/phases/01-rust-parity/01-ARCHITECTURE.md` "Synthesis decision".

## D-004: Publish the closed bar once on roll-over
- **Date:** 2026-11-23  **Plan:** 01-02  **Status:** decided (owner approved with the Phase 01 plans, 2026-11-23)
- **Decision:** when a tick opens a new bucket, the closed bar's final state is sent as one `bar` frame before the new bar, bypassing the 50 ms throttle. No new message type or field.
- **Why:** Python's per-viewer throttle has no trailing flush, so a bar's last updates before close can be lost (`hub/server.py:365`); this fixes closing OHLC on every chart. It adds at most one frame per bar close, which the contract suite (types and field sets, not counts) does not see. Rejected: a trailing-flush timer (a timer on the hot path).
- **Evidence:** arena graft from candidate A, cross-judge confirmation; `.paul/phases/01-rust-parity/01-ARCHITECTURE.md`.

## D-005: Pin crate versions compatible with axum 0.8, not the absolute latest
- **Date:** 2026-11-23  **Plan:** 01-01  **Status:** decided (APPLY deviation, recorded at UNIFY)
- **Decision:** the workspace pins tower-http 0.6, reqwest 0.12 (rustls), tokio-tungstenite 0.26, lru 0.12 and toml 0.8 alongside axum 0.8 and tokio 1; `Cargo.lock` is the exact pin. A newer major of any of these is taken only in a plan that builds, lints and passes the contract suite with it.
- **Why:** the plan text said "latest release on the day", but the latest majors (tower-http 0.7, reqwest 0.13, tokio-tungstenite 0.30, lru 0.19, toml 1.x) were not confirmed compatible with axum 0.8; a mixed tree compiles two copies of shared crates or fails. Rejected: chasing the newest majors in the first plan.
- **Evidence:** `.paul/phases/01-rust-parity/01-01-SUMMARY.md` deviation 1; clean `cargo build`, `clippy -D warnings`, `cargo test` and 18/18 contract cases on this set.

## D-006: Logging convention: tracing target `server` or `feed`, provider in a `src` field
- **Date:** 2026-11-23  **Plan:** 01-02  **Status:** decided (APPLY deviation, recorded at UNIFY)
- **Decision:** server events log with `tracing` target `server`; feed events with target `feed` and a field `src` set to the provider (`deriv`, `bybit`, `binance`); an optional field `every` gives the throttle in seconds. 01-03's `RingLayer` maps target `feed` plus `src` to the log-panel source `feed.<src>`, and target `server` to `server`.
- **Why:** `tracing` targets must be static strings, so a target per provider (`feed.binance`) cannot be built from a runtime value; one field keeps a single writer convention that 01-01 and 01-02 code already follow. Rejected: three hard-coded targets per call site (duplicated match arms).
- **Evidence:** `crates/hub-core/src/feeds/{hub,upstream}.rs`; `.paul/phases/01-rust-parity/01-02-SUMMARY.md` deviation 4.

## D-007: Per-IP rate limit is a small in-crate token bucket, not tower_governor
- **Date:** 2026-11-23  **Plan:** 01-03  **Status:** decided (APPLY deviation, recorded at UNIFY)
- **Decision:** `net::RateLimiter` is a per-client-IP token bucket (20/s, burst 40, map pruned past 10,000 keys) applied to `/api/*` by `net::rate_limit`, keyed by `client_ip()` (CF-Connecting-IP only from a loopback peer), answering 429 `{"error":"too many requests"}` with `Retry-After`.
- **Why:** about 40 lines with a pure, unit-tested `take(ip, now)`, keyed by our own `ClientIp` rule instead of a governor key extractor, and one dependency fewer. Rejected: `tower_governor` (extra crate and a second IP-extraction rule to keep in sync).
- **Evidence:** `crates/hub-core/src/net.rs` `token_bucket` test; burst of 45 gave 40 x 200, 5 x 429, `Retry-After: 1` (01-03-SUMMARY AC-4).

## D-008: Order-flow cache is a new Rust-only column format, not parquet
- **Date:** 2026-11-23  **Plan:** 02 gate (R5)  **Status:** decided (written default at plan time; owner may override)
- **Decision:** Rust caches Binance daily trade files and complete REST hours under `HUB_CACHE_DIR` (default `hub/.cache/orderflow/`) as a fixed header plus little-endian columns (`t_ms`, `price`, `qty`, `side`, and `id` for hours), written to `.part` then renamed. The daily zip is read with the `zip` crate and parsed as CSV. Python and Rust caches are not shared.
- **Why:** both caches are disposable and re-downloadable, none exists on the dev machine, and real parquet means the `parquet`/`arrow` dependency tree for no user-visible gain. Rejected: (a) real parquet shared with Python, (b) keeping Python's paths with a different format (two writers, one path).
- **Evidence:** `.paul/design/specs/vtradingview.md` Phase 2 facts and item 16; `hub/orderflow.py:18-48`, `hub/orderflow_trades.py:22,113-151`.

## D-009: Order flow with `feed=mt5|arm`, and Python quirks ported verbatim
- **Date:** 2026-11-23  **Plan:** 02 architecture  **Status:** decided (written default at plan time; owner may override)
- **Decision:** `feed=mt5|arm` parses to `Feed::Off`; a request that never calls the chart history (a real-source delta) answers 200 as in Python; anything that calls history answers 502 `RuntimeError: <feed> history is not available in this server (D-001)`. Python quirks are ported as they are before the parity gate (a hole inside the cached lower-bar span is never refetched; the footprint key `bt*1e8 + row`). Two deliberate differences that cannot change a 200 body: the rows cache key includes the feed and is LRU-bounded, and `va=nan` answers 502 `ValueError` (Python writes invalid JSON `NaN`).
- **Why:** MT5 and arm do not exist in the Rust server (D-001); Python's own text for them depends on the machine. Bit-exact parity is only provable if the quirks are kept until the golden suite is green.
- **Evidence:** `.paul/phases/02-orderflow/02-ARCHITECTURE.md` decisions 6 and 7; `hub/server.py:925-926`, `hub/orderflow_api.py:120-140`.

## D-010: CSRF by Origin and SameSite, no synchronizer token (C1 resolved by N5)
- **Date:** 2026-11-23  **Plan:** 03 gate  **Status:** decided (written default at plan time; owner may override)
- **Decision:** every non-GET to `/api/me*`, `/auth/*` and `/admin/*` requires `Origin` equal to `PUBLIC_ORIGIN` (a missing `Origin` is refused) and JSON where there is a body; the session cookie is `__Host-vtv_session`, `SameSite=Lax`; One Tap uses the JavaScript callback (JSON POST), not Google's form post. No CSRF token is issued, stored or sent.
- **Why:** the token returned only at sign-in broke every write after a reload or in a second tab (C1); N5 showed `Origin` plus `SameSite=Lax` on `__Host-` cookies already defends modern browsers, and removes the token's state. Rejected: a token re-issued by `/auth/me` (more state, same protection), a double-submit cookie (needs JS-readable cookie).
- **Evidence:** `.paul/design/reviews/vtradingview/intermediate_zoom_out_report.md` N5; `critic_report.md` C1; spec "Phase 3 facts and decisions".

## D-011: Migrations run on our own runner with plain DDL (pgsqlite limits)
- **Date:** 2026-11-23  **Plan:** 03 gate (R3)  **Status:** decided (measured)
- **Decision:** `db.rs` applies embedded `migrations/*.up.sql` in name order, one transaction each, recorded in `schema_migrations` (plain DDL, no function default); migrations use no database functions or defaults; ids (UUID v7) and timestamps are written by Rust. The pgsqlite binary is `PGSQLITE_BIN`, default `~/.local/bin/pgsqlite` (the owner's install); gaffa is `~/.local/bin/gaffa`.
- **Why:** measured on pgsqlite 0.0.22: no `pg_advisory_lock` (needed by sqlx's migrator), no `decode()`, and on the owner's binary `DEFAULT now()` becomes invalid SQLite, which sqlx's `_sqlx_migrations` table uses. Constraints, cascades, upsert with RETURNING and transactional DDL all work. Rejected: `sqlx::migrate!` with `set_locking(false)` (still the `DEFAULT now()` table), requiring the fork build (owner pointed at the installed binary).
- **Evidence:** probe scripts in the session scratchpad; spec "Phase 3 facts and decisions".

## D-012: Logs stay public in local mode and move behind admin with auth on
- **Date:** 2026-11-23  **Plan:** 03 gate (R13, R18)  **Status:** decided (written default)
- **Decision:** with `AUTH_ENABLED=false` (local, `127.0.0.1`), `/api/logs` and `/api/logs/journal` stay as in Phase 1; with auth on they answer 404 and `/admin/logs`, `/admin/logs/journal` serve admins only (404 to everyone else). The log panel asks `/auth/me` once and polls only the route it may use. `/admin/restart` and `/admin/metrics` are not built in Phase 3.
- **Why:** local mode has no accounts, and its only user is the machine owner (D-001); on the hosted site logs expose server internals (PROJECT key decision). Polling a 404 forever from every visitor (R13) is removed.
- **Evidence:** spec "Phase 3 facts and decisions"; `hub/log_panel.js` polls `/api/logs?brief=1` today.

## D-013: Phase 3 ships the sign-in UI; sync waits for Phase 5
- **Date:** 2026-11-23  **Plan:** 03 gate (R27)  **Status:** decided (written default)
- **Decision:** `hub/auth.js` and the header sign-in control and avatar menu (sign out, delete account, admin log panel) ship in Phase 3 from mockups 01 and 04; `sync.js` is not loaded before Phase 5; sync status and MT5 bridge entries appear in their phases.
- **Why:** the Phase 3 accept line (first sign-in creates one user, the second reuses it) needs a way to sign in, and delete account (CUJ 8) belongs with accounts; loading a file that does not exist until Phase 5 is a 404 (R27).
- **Evidence:** spec items 24, 25; `.paul/design/opendesign/vtradingview/01-signin-avatar-menu.html`, `04-delete-account.html`.

## D-014: Single-table SQL only (pgsqlite through sqlx)
- **Date:** 2026-11-23  **Plan:** 03 architect grounding  **Status:** decided (measured)
- **Decision:** every statement the server issues touches exactly one table and uses no `RETURNING`, join, subquery, cast, function or column default. Multi-table work is a sequence of single-table statements in one transaction. An upsert is `INSERT ... ON CONFLICT DO NOTHING` followed by a `SELECT` by key. A uniqueness conflict is SQLSTATE `23505` (Postgres) or `42000` whose message contains `UNIQUE constraint failed` (pgsqlite). The test suite runs on pgsqlite and Postgres 17.
- **Why:** a sqlx 0.8 probe against the owner's `~/.local/bin/pgsqlite` 0.0.22 decoded single-table reads correctly but returned `RETURNING`, join and subquery columns typed TEXT with binary payloads (undecodable), and casts gave a protocol error; the fork build fixes only plain `RETURNING`. Rejected: requiring the fork (owner uses the installed binary), decoding everything as text (casts break too).
- **Evidence:** `.paul/phases/03-auth/03-GROUNDING.md` (probe table); spec "Phase 3 facts and decisions".

## D-015: Any desktop exchange attempt burns the code
- **Date:** 2026-11-24  **Plan:** 03 architect  **Status:** decided (written default at plan time; owner may override)
- **Decision:** `POST /auth/desktop/exchange` deletes the code row before any check (`rows_affected == 1` wins), so a wrong `desktop_key`, an expired code and a reuse all spend it; the app restarts the flow.
- **Why:** stops guessing `desktop_key` against a known code; the one-time property rests on the measured exact `rows_affected`. Cost accepted: whoever holds a leaked code can cancel a real sign-in (not complete it).
- **Evidence:** `.paul/phases/03-auth/03-ARCHITECTURE.md` (Open questions; statement S13); grounding Addendum.

## D-016: No database readiness on /api/health in Phase 3
- **Date:** 2026-11-24  **Plan:** 03 architect  **Status:** decided (written default)
- **Decision:** `/api/health` keeps its Phase 1 parity body. With auth on, start-up already fails when the database cannot connect or migrate (`Db::open`); a readiness field arrives with the Phase 4 deploy.
- **Why:** keeps the parity contract unchanged and puts readiness where the deploy needs it.
- **Evidence:** `03-ARCHITECTURE.md` Open questions; spec item 20 (superseded).

## D-017: /auth/me carries the public Google client id
- **Date:** 2026-11-24  **Plan:** 03 architect  **Status:** decided (written default)
- **Decision:** with auth on, every `/auth/me` body adds `"client_id": "<GOOGLE_CLIENT_ID>"` (additive to the R4 shape); `hub/auth.js` reads it there. No templating of static HTML.
- **Why:** the client id is public by design (it is in every Google sign-in page), and one request gives the page both the mode and the id.
- **Evidence:** `03-ARCHITECTURE.md` Open questions; spec "Phase 3 facts and decisions" (Routes).

## D-018: Every pool checks a connection before handing it out (pgsqlite desync after an error)
- **Date:** 2026-11-24  **Plan:** 03-01 task 1  **Status:** decided (measured)
- **Decision:** every pool in hub-core and its tests is built from `db::pool_options()`, whose `before_acquire` runs `SELECT 1` and closes any connection that does not answer 1. Inside a transaction, the first error ends the transaction (propagate it; never issue another statement on that transaction).
- **Why:** on pgsqlite (owner's 0.0.22 and the fork) a statement error leaves the connection's replies one message late: the next re-executed INSERT reported success with 0 rows and wrote nothing, and later statements failed with "expected ParseComplete, got ReadyForQuery". Closing the poisoned connection rolls back its transaction and leaves other connections writable (measured). `SELECT 1` always fails on a poisoned connection (measured). Postgres pays one loopback round trip per acquire. The root fix is being made in `~/project/pgsqlite` (owner's request); the guard stays as defence.
- **Evidence:** `tests/db_engines.rs::a_failed_statement_does_not_poison_later_writes`; `.paul/phases/03-auth/03-GROUNDING.md` Addendum 2.

## D-022: The TTFC beacon posts with fetch keepalive only, and pages capture no t0
- **Date:** 2026-11-25  **Plan:** 04-02 tasks 3-4  **Status:** decided (deviation adopted at qualify)
- **Decision:** `hub/ttfc.js` posts with `fetch(..., {keepalive: true})` as the single path (the plan sketched `sendBeacon || fetch`), and the ms value is `Math.round(performance.now())` read inside ttfc.js at the first live bar; the engine pages capture no `t0`.
- **Why:** `sendBeacon` sends `text/plain`, which `net::post_guard` answers 415, so the beacon would never be accepted; one fetch path keeps the guard's rules exactly satisfied. `performance.now()` is navigation-start-relative, so measuring inside ttfc.js is equivalent and leaves the hashed inline script blocks smaller (the CSP hashes fewer edited bytes).
- **Evidence:** `.paul/runs/check-0402-final.log` — every observed beacon was `application/json` and answered 204; the m1 mutation still blocks a rogue inline block.

## D-023: DEBT-015 is discharged by wiring, not by one lucky run
- **Date:** 2026-11-25  **Plan:** 04-02 task 5  **Status:** decided
- **Decision:** `check-0303.mjs` runs inside `check-0402.sh` (opt-in `CHECK_0303=1`) against the VTV_TEST_IDP=1 server the harness already starts; the status comes from `PIPESTATUS[0]` so `tee` cannot mask a failure. The CI-headless half stays open, narrowed into DEBT-017's runner work (04-03).
- **Why:** the old check named a bare `node check-0303.mjs`, which cannot pass from a clean shell (no live server, no kit node_modules) — a check that cannot run is not a check (L-030). This run recorded 66/66 under the CSP this plan shipped.
- **Evidence:** `.paul/DEBT.toml` DEBT-015 (`status = "done"`, check = `text_present` on `CHECK_0303=1`); `.paul/runs/check-0402-final.log`.

## D-019: The header control is sticky to the bar's right edge
- **Date:** 2026-11-24  **Plan:** 03-03 (header control, `#authSlot`)  **Status:** decided
- **Decision:** the sign-in/avatar control sticks to the right edge of the top bar, because the bar itself scrolls sideways at 1280 px.
- **Why:** a control anchored inside the scrolling content drifts off-screen; sticking it to the bar edge keeps sign-in reachable at every width (checked at 320/768/1280 in the 03-03 browser check).
- **Evidence:** `hub/hub.html` `#authSlot`; the 03-03 responsive pass.

## D-020: Delete confirmation uses the native `<dialog>` with `showModal()`
- **Date:** 2026-11-24  **Plan:** 03-03 task (delete dialog)  **Status:** decided
- **Decision:** the delete-account confirmation is a native `<dialog>` opened with `showModal()`; the browser owns the focus trap and the Escape key.
- **Why:** the modern-web-guidance dialog rule: the platform's modal already traps focus, closes on Esc, and dims the background, so hand-rolled trap code would be more code for worse behaviour.
- **Evidence:** `hub/auth.js`; the 03-03 dialog checks (focus starts on Cancel, stays inside, Escape cancels).

## D-021: The test-idp build serves `/__test-idp/*` behind three guards
- **Date:** 2026-11-24  **Plan:** 03-02/03-03 (test identity provider)  **Status:** decided
- **Decision:** `VTV_TEST_IDP=1` makes a `--features test-idp` debug build serve the in-process Idp under `/__test-idp/*`; a release build can never reach it.
- **Why:** the browser check needs a real sign-in flow without touching Google. Three guards: the cargo feature (never in a release build), `cfg!(debug_assertions)` (a release binary refuses even if the feature leaked in), and the env var. CI asserts the feature tree stays out of release (`cargo tree` step).
- **Evidence:** `crates/hub-core/src/lib.rs` `test_idp_deps()`; the ci.yml "release build excludes test-idp" step.

## D-024: The per-value sync cap is 256 KiB, named for the measured ceiling
- **Date:** 2026-11-25  **Plan:** 05-01  **Status:** decided (owner approved the phase 05 plan set, 2026-11-25)
- **Decision:** `VALUE_MAX = 262_144` bytes (256 KiB) per synced value, not the spec's 1 MB. The constant is named for the number that actually binds.
- **Why:** the gate (`routes/gate.rs`) refuses any request that declares a body over 300,000 bytes before a handler runs, so a 1 MB value was unreachable as specified; and JSON escaping can grow a value further. A per-route gate exemption would be the restructuring phase 05 is forbidden from doing. The spec's "1 MB" was a hypothesis; the gate is the measurement.
- **Evidence:** `crates/hub-core/src/routes/gate.rs:120-133` (the 300,000-byte refusal); both 05-01 architect candidates found it independently; `.paul/phases/05-sync/05-ARCHITECTURE.md` decision 1.

## D-025: sync.js is not added to hub/index.html
- **Date:** 2026-11-25  **Plan:** 05-03  **Status:** decided (owner approved the phase 05 plan set, 2026-11-25)
- **Decision:** spec item 41's page list is amended: `hub/index.html` gets no `sync.js`. It is a 10-line redirect stub with no chart, no writers and a `meta refresh` to `hub.html`; a wrapper there would sync nothing and cost a request on the redirect.
- **Why:** the sync layer's job is intercepting writes; a page with no writers gains nothing. The measured key table shows every allow-listed key is written from `hub.html` or one of the three engine pages.
- **Evidence:** `hub/index.html` (10 lines, meta refresh, zero `localStorage` use); `.paul/phases/05-sync/05-03-PLAN.md` Facts; `.paul/phases/05-sync/05-ARCHITECTURE.md` decision 9.

## D-026: no IndexedDB mirror in phase 05
- **Date:** 2026-11-25  **Plan:** 05-03 UNIFY  **Status:** decided (owner approved the reflect panel's application, 2026-11-25)
- **Decision:** phase 05 builds no IndexedDB mirror. The spec's storage surface is `localStorage`
  through the sync wrapper plus the server; no AC in 05-01..05-04 requires a second storage
  engine, and 05-03's SCOPE LIMITS already refuse a durable offline queue pending Q7/Q8.
- **Why:** the phrase "IndexedDB mirror" appears in no plan, no AC and the spec — only in handoff
  prose (`.paul/HANDOFF-2026-11-25-3.md`, itself marked "treat as a draft"). Recording the
  decided-absence once stops the handoff from re-listing it in a later session.
- **Evidence:** `grep -c IndexedDB .paul/phases/05-sync/*.md` → 0; `.paul/phases/05-sync/05-03-PLAN.md` SCOPE LIMITS (Q7/Q8 open); spec `.paul/design/specs/vtradingview.md` synced-state section.

## D-027: a user write during a pending conflict is a new decision
- **Date:** 2026-11-25  **Plan:** 05-03 UNIFY  **Status:** decided (owner approved the reflect panel's application, 2026-11-25)
- **Decision:** AC-4's "no second PUT is issued until a choice is made" bars the machine, not the
  user. A fresh local edit of a conflicted key resets its slot to dirty, re-PUTs after the debounce,
  re-409s, and re-notices with the server's current body — no wedge, no dropped conflict. Only
  automatic PUTs are barred while a conflict is pending.
- **Why:** the code path is correct under this reading and the alternative (block writes to a
  conflicted key) would freeze the chart UI on the exact keys the user is editing.
- **Evidence:** `hub/sync.js` note() (slot reset) and flush() (conflict early-return); sync_harness.js A18 case ("user write during conflict re-notices (no wedge, no drop)").

## D-028: a top-level engine page probes /auth/me once; AC-12's "no request" means no state request
- **Date:** 2026-11-25  **Plan:** 05-03 UNIFY  **Status:** decided (owner approved the reflect panel's application, 2026-11-25)
- **Decision:** engine pages opened top-level (not in the hub's iframe) load no auth.js, so
  sync.js makes one idempotent `GET /auth/me` to learn sign-in state. AC-12's "sync.js makes no
  request" is read as "no `/api/me/state` request and no notice" — the auth probe is auth's job,
  not sync's. The zero-state-request property is asserted for vela.html top-level in
  sync_harness.js ("AC12 top-level engine page makes no state request").
- **Why:** the alternative (shipping auth.js into engine pages or a second sign-in implementation)
  duplicates what 03-03 built; one cached, no-store probe per page load is the measured cost.
- **Evidence:** `hub/sync.js` watchAuth/readMeDirectly; `hub/tests/sync_harness.js` AC12 engine-page case; `hub/hub.html` iframe embed is the normal path (child asks the parent over the channel, zero requests).

## D-029: the deep link reaches the hosted page by a Rust-side `eval` of a `CustomEvent`; the remote origin gets ONE permission, not the spec's two
- **Date:** 2026-11-25  **Plan:** 06-04 APPLY  **Status:** decided
- **Decision:** the remote origin's capability (`crates/desktop/capabilities/hub.json`) grants
  exactly one permission: the custom command `start_sign_in` (`allow-start-sign-in`). The deep-link
  code reaches the page by a Rust-side `eval` of a `CustomEvent`, not by any event permission.
  Alternatives named: (a) `core:event:default` — four permissions plus a cross-webview bus to an
  untrusted page; (b) a fragment navigation (`#code=...`) — reloads the app and kills the page's
  in-memory `desktop_key` while the code still has life.
- **Why:** the hosted page is untrusted content; every granted permission is attack surface. The
  eval path needs none, and the single permission is the one the sign-in button needs.
- **Evidence:** `crates/desktop/capabilities/hub.json:10` (the one permission);
  `crates/desktop/permissions/autogenerated/start_sign_in.toml:4` (`identifier = "allow-start-sign-in"`); the eval lives in the desktop crate's deep-link handler (06-02).

## D-030: crates/desktop is its own Cargo workspace, not a root member
- **Date:** 2026-11-25  **Plan:** 06-04 APPLY  **Status:** decided
- **Decision:** `crates/desktop` keeps its own workspace and lockfile; the root workspace does not
  add it as a member and root `cargo test --workspace` stays tauri-free. Consequence: the crate
  needs its own CI job — `.github/workflows/desktop.yml`, added by this plan.
- **Why:** a second workspace cannot path-depend on a crate using `edition.workspace = true`
  (`crates/hub-types/Cargo.toml:3`); the root test job and the gnu-pinned host toolchain must stay
  untouched; the compile-time origin const buys no drift protection because the deployed origin
  comes from `/etc/vtv/env`.
- **Evidence:** `crates/desktop/Cargo.toml` (own workspace, own `Cargo.lock`); `crates/hub-types/Cargo.toml:3`; `.github/workflows/desktop.yml`.

## D-031: the 256-key cap on /api/me/state stays corrective (count-then-undo), not preventive
- **Date:** 2026-11-25  **Plan:** 06-04 APPLY  **Status:** decided
- **Decision:** `Auth::state_cap_check` keeps its corrective form — this is the decision DEBT-033
  was reserved for; recorded now because the row's original check pointed at D-026, an id already
  used by an unrelated phase-05 decision, so the row could never fail.
- **Why:** bounded by the per-IP Api bucket (20/s, burst 40) and single-user scope, so the window
  is not a quota an attacker can hold; the preventive form needs a scalar subquery inside the
  insert, which the single-table SQL discipline (D-014) permits only awkwardly; 05-ARCHITECTURE
  decision 4 chose corrective deliberately. Revisit with Q7 (the per-user byte quota).
- **Evidence:** `crates/hub-core/src/auth/mod.rs` (state_cap_check inserts, counts, undoes at its
  own version); `.paul/DEBT.toml` DEBT-033 (the repaired check).

## D-032: the bridge surface contract (R24 answered)
- **Date:** 2026-11-26  **Plan:** 07 phase plan approval  **Status:** decided
- **Decision:** the ws subscribe JSON gains an optional `bridge` field; `source=mt5` without
  `bridge` keeps the Binance fallback, so D-009 parity and the anonymous surfaces hold by
  construction. `/api/symbols` stays synchronous: the bridge's `/symbols` answer is cached into
  `mt5_bridges.symbols_json` at every successful Test and merged into the response for the session
  owner only (entries carry `source: "mt5"` and the bridge id). Live updates come from one
  server-side poller per `(bridge_id, symbol, tf)` long-polling the bridge's `/wait`, shared by that
  user's open charts. Registration and call failures surface the exact cause verbatim into the UI
  (CUJ 7). Cross-user access is 404, matching the admin-gate convention. No new rate bucket: the
  per-bridge 2-call semaphore plus the shared poller is the spec's "stricter per user on MT5" bound.
- **Why:** a separate client-side picker endpoint would fork the picker code; ticker-encoding the
  bridge id would leak the id into user-visible chart labels; the anonymous picker must never make a
  live bridge call; D-009's orderflow rule and the phase-01 parity tests pin the unchanged halves.
- **Evidence:** `.paul/phases/07-bridges/07-ARCHITECTURE.md` (route table, decisions 1 and 4);
  `crates/hub-core/src/routes/ws.rs:42` and `:187`; `crates/hub-core/src/catalog.rs:65`.

## D-033: local mode carries one env-configured bridge (`local`); loopback only when auth is off
- **Date:** 2026-11-26  **Plan:** 07 phase plan approval  **Status:** decided
- **Decision:** D-001's "loopback bridge URLs allowed only when auth is off" gets its mechanics:
  local mode (`AUTH_ENABLED=false`, no database) reads `VTV_LOCAL_BRIDGE_URL` and
  `VTV_LOCAL_BRIDGE_TOKEN` and exposes them as the implicit bridge id `local` on `/api/bars` and the
  ws subscribe. With auth on, loopback, private and link-local targets are always refused. The keys
  are ignored (with a warning, values never printed) when auth is on.
- **Why:** local mode has no database and no users, so a registered bridge cannot exist there; the
  env bridge is the only way the exception is live, and it doubles as the integration-test seam
  (the served drivers run an auth-off server against a loopback fake bridge). Rejected: dropping the
  exception (D-001 names it); allowing loopback for admins (no decision supports it).
- **Evidence:** `.paul/phases/07-bridges/07-ARCHITECTURE.md` (decision 2, the guard signature);
  `.paul/DECISIONS.md` D-001; `.paul/design/specs/vtradingview.md:91-94`.

## D-034: plan stage emits `parallel_agents: false` in this repo; sequential waves are the designed behaviour, not a degradation
- **Date:** 2026-11-26  **Plan:** 07-04 UNIFY (phase reflect)  **Status:** decided
- **Decision:** the architect stage stops declaring `parallel_agents: true` here: ZCode has no
  worktree isolation, so every "parallel" task wave applies sequentially in-session — all four
  phase-07 plans degraded the flag and the SUMMARYs had to record a concurrency the record never
  contained. Waves stay authored sequential until the harness gains isolation; then a new decision
  supersedes this one.
- **Why:** a plan field the executor always falsifies corrupts the record (apply order inside a
  degraded wave was ad hoc and unrecorded) and mis-computes effort expectations at plan time;
  sequential-first costs nothing on this box and matches what actually runs.
- **Evidence:** 07-01..07-04 SUMMARY skill audits ("parallel_agents: true degraded to sequential"
  ×4); phase-07 reflect synthesizer, finding 4 (judgment + divergent converged).

## D-035: `py_str(f64)` reproduces Python `str(float)`; every wire string goes through it
- **Date:** 2026-11-26  **Plan:** 08-01 (APPLY deviation 1)  **Status:** decided
- **Decision:** the bridge formats every float it puts on the wire with `py_str`, a Rust
  reimplementation of Python's `str(float)`. Rust's own `{}`/`{:e}` disagree with Python
  (`1829` vs `1829.0`, `1e15` vs `1000000000000000.0`), so the `/wait` long-poll's `key` field would
  diff red byte-for-byte against the oracle and fail the parity contract on the first run.
- **Why:** phase 08's accept is a 33/33 case diff against the running Python bridge, and the
  contract requires identical bodies, not numerically equal ones — a float that prints differently
  is a difference the differ sees. Measured against 18 real Python outputs before the choice was
  made. Rejected: relying on `{}` (the plan's Task 3 note claimed equivalence; it does not hold).
- **Evidence:** `crates/mt5-bridge/src/term.rs` `py_str` plus its 18-case test; 08-01-SUMMARY
  deviation 1.

## D-036: `term.rs` functions take `&M: Terminal`, so no socket enters a domain test
- **Date:** 2026-11-26  **Plan:** 08-01  **Status:** decided
- **Decision:** every function in `term.rs` is generic over `M: Terminal`, a trait `Mcp` implements.
  Production passes the sealed `Mcp`; tests inject in-memory sources. The plan's
  `Terminals{live,hist,misc}` shape is unchanged — only the bound generalizes.
- **Why:** L-016 holds that a domain test opens no socket, and bar math, offsets and symbol mapping
  are domain logic that would otherwise need a live terminal to exercise. A trait bound is the
  smallest change that keeps the seam testable without weakening the production type.
- **Evidence:** `crates/mt5-bridge/src/term.rs` (the trait and `impl Terminal for Mcp`) and the fake
  source in its test module; 08-01-SUMMARY.

## D-038: The host toolchain pin names the msvc triple explicitly; the dev box builds msvc
- **Date:** 2026-11-27  **Plan:** 09-03  **Status:** decided (owner-directed)
- **Decision:** `rust-toolchain.toml` pins `channel = "1.95.0-x86_64-pc-windows-msvc"` — the triple,
  not just the version — and `rustup default` on the dev box is the matching msvc toolchain. Local
  builds of every crate, including `crates/mt5-manager`, now produce msvc binaries.
- **Why:** a channel-only pin resolves against rustup's `default_host_tuple`, which on this box was
  `x86_64-pc-windows-gnu`; the gnu ABI is not merely cosmetic here. `webview2-com-sys-0.39.1/src/lib.rs:14-24`
  links `WebView2LoaderStatic` only under `target_env = "msvc"` and `WebView2Loader.dll` on every
  other target, so the gnu-built manager imported a DLL that a clean VPS does not have and refused to
  start with `0xC0000135` (`STATUS_DLL_NOT_FOUND`). Pinning the triple makes a local build match CI
  (every workflow leg passes an explicit `--target` msvc) and removes the whole class.
- **Evidence:** measured 2026-11-27: gnu exe `objdump -p` listed `DLL Name: WebView2Loader.dll` and
  exited `-1073741515` with the DLL off `PATH`; the msvc rebuild (12.7 MB vs 22.7 MB) lists no such
  import and starts with a stripped `PATH` and no DLL beside it. Gates after the switch: root
  `cargo test --workspace` 204 passed/1 ignored, manager 78 passed, both via justrust. Constraint
  noted: D-030 says the root workspace and the "gnu host pin" stay untouched — that sentence meant
  "do not make the root workspace depend on tauri", and this decision changes only the host triple,
  which D-030 did not depend on. The five release legs still pass explicit `--target`s and are
  unaffected.

## D-039: The host triple lives in rustup's default-host, never in rust-toolchain.toml (supersedes D-038's pin clause)
- **Date:** 2026-11-27  **Plan:** 09-03 (tag v0.3.0 push)  **Status:** decided
- **Decision:** `rust-toolchain.toml` stays **channel-only** (`channel = "1.95.0"`). The Windows-msvc
  host is set on the dev box with `rustup set default-host x86_64-pc-windows-msvc`. D-038's clause
  "channel = 1.95.0-x86_64-pc-windows-msvc" is superseded by this.
- **Why:** the triple in `channel` is a host toolchain NAME, and rustup on any non-Windows machine
  cannot install it — the first v0.3.0 tag push failed all three workflows in under a minute with
  `error: target tuple in channel name '1.95.0-x86_64-pc-windows-msvc'` on ubuntu-latest. The msvc
  goal of D-038 still holds: on the dev box the channel-only pin now resolves to
  1.95.0-x86_64-pc-windows-msvc through the default host, and CI keeps resolving its native host.
- **Evidence:** run 45878126619/45878126671/45878148333 all failed at the first cargo call; after the
  revert, `rustup show active-toolchain` in the repo reports
  `1.95.0-x86_64-pc-windows-msvc (overridden by rust-toolchain.toml)` with `rustc -vV` host
  `x86_64-pc-windows-msvc` on the dev box, while a linux CI runner resolves its own host.

## D-037: Two pairing paths authenticate by a body secret and are exempt from the gate's Origin rule
- **Date:** 2026-11-26  **Plan:** 09-01  **Status:** decided (recorded at UNIFY; the plan's AC-3 and AC-5 contradicted each other and this is the resolution)
- **Decision:** `POST /api/me/mt5/pair` and `POST /api/me/mt5/paired/{id}/revoke` sit inside `/api/me` (the L-022 gate area) but are exempt from D-010's `Origin == PUBLIC_ORIGIN` rule. `routes/gate.rs::is_secret_authenticated` is the only place that decides it, matched **structurally** (a slice pattern on the split path), never by prefix. The session-gated `POST /api/me/mt5/pairing-code` keeps the rule, as does every other `/api/me/*` path. Ten negative cases are unit-tested so the exemption cannot widen without a failing test.
- **Why:** D-010's Origin rule exists to stop a hostile page from riding the user's session cookie. These two paths never read that cookie: their credential is a secret in the request body (a 10-minute single-use pairing code, or a per-bridge revoke secret). A cross-site attacker therefore has nothing to ride, while the rule as written refused the one legitimate caller — the Rust manager app on the MT5 host, which sends no `Origin` header. Rejected: (a) requiring the app to send a forged Origin (a lie the server then has to trust); (b) putting the routes outside `/api/me` (they would leave the gate area and violate L-022); (c) authenticating the app with a session (there is no browser on the MT5 host).
- **Evidence:** 09-01 AC-3 required the pair to run "without any session cookie" while AC-5 required 401 signed-out inside the gate area; measured: the pair answered 403 `forbidden origin` before the exemption. `gate.rs::only_the_two_secret_authenticated_paths_skip_the_origin_rule` pins the boundary.

## D-040: Theme has two independent levels — system (shell) and chart (canvas) — with a chart override of `none`
- **Date:** 2026-12-02  **Plan:** 14-02  **Status:** decided (owner direction at /paul-discuss; supersedes 14-01's grouped-preset direction)
- **Decision:** the three stock themes (Graphite & amber, Pure black, Light (white)) are the SYSTEM choice and restore the original three-button row. The four MT5 schemes are a CHART-canvas-only override, offered in a separate button-triggered listbox with a `none` option; `none` means the chart follows the system theme. A fresh visitor gets system `light` and chart override `none`. Settings carry two independent fields (`preset`, `chartPreset`); picking one level never changes the other. The 14-01 shipped surface (single grouped seven-preset dropdown, default MT5 Color on White, MT5 scheme recolouring the whole shell) is SUPERSEDED, not final.
- **Why:** 14-01 put the two concerns on one axis and repainted hub chrome when a chart scheme was picked; the owner reversed that on 2026-12-02 (CONTEXT.md: "3 default theme use for system level apply, show 3 button as before" / "4 preset apply override only chart level, dropdown with option none default (reset based on 3 default theme)"). System chrome and chart candles come from different surfaces (CSS variables from `HubThemeKeys` vs engine reads of `HubTheme.up/upBody/down/upVol/downVol/lines/grid`), so they should be independently selectable. Rejected: a single seven-preset dropdown (14-01), and any TradingView design-system restyle (standing owner rule).
- **Evidence:** owner answers at /paul-discuss 2026-12-02 — A "right" (system = hub shell, chart = iframe canvas), B1 restore 3 buttons + add MT5 dropdown, B2 Light (white), and "Supersede, plan 14-02" for the shipped 14-01 checkpoint; all recorded in `.paul/phases/14-mt5-chart-schemes/CONTEXT.md`.

## D-041: Phase 15 AC-3 is built: the demand reconciler runs in biquote, binance, bybit and deriv (DNSE stays dropped)
- **Date:** 2026-12-02  **Plan:** 15-05, 15-06, 15-07, 15-08 (UNIFY)  **Status:** decided (owner answer at /paul-unify, "Build the demand reconciler")
- **Decision:** the hub writes `ZADD demand:shared "<tf>:<symbol>" <epoch>` on each view for the four sources (bars() and bars_biquote() paths, and the live subscribe). Each sync runs one ZRANGEBYSCORE per reconcile (default 3 s), fetches only demanded symbols, and trims with ZREMRANGEBYSCORE. Lease default 60 s (`DEMAND_LEASE_SECS`); reconcile `DEMAND_RECONCILE_SECS`. sync-dnse keeps its earlier decision (demand dropped, 15-03).
- **Why:** the owner chose to build it, so the fetch budget follows viewers, as AC-3 requires, instead of the configured symbol list.
- **Consequences and assumptions:** binance `SYNC_BINANCE_SYMBOLS` must use the hub's mapped form (XAUUSD is written as PAXGUSDT); bybit strips the BYBIT_ prefix before writing demand; biquote symbols are assumed uppercase (the hub writes them as sent, the sync uppercases its list); a reconcile read error keeps the last demanded set; every bars() call refreshes the lease, cache hits included.
- **Evidence:** unit tests per sync (demand.rs, 5 each: binance/biquote/bybit/deriv lib 24/24/24/27 passing); a mutation (lease filter removed in sync-binance) fails 2 tests. The live round trip (hub ZADD to sync read) is NOT yet tested against Redis: tracked in DEBT-078.

## D-042: 15-08 AC-7 walk clause moved to the hub; the sync asks for 2 bars and never walks
- **Date:** 2026-12-02  **Plan:** 15-08 (AC-7 amended in place)  **Status:** decided (agent, under the owner's "auto do all debt" instruction; reversible)
- **Decision:** the sync-deriv fetch requests 2 bars per call, so no window walk can run. The four-empty-batch stop stays in the hub (sources/deriv.rs) for long history. The sync's clause is pinned by test `empty_windows_leave_the_ring_unchanged`: an empty response writes nothing and never LTRIMs to empty.
- **Why:** AC-7 asked the sync to walk back over empty windows; its design never requests more than 2 bars, so that clause cannot apply in the sync.
- **Evidence:** `justrust test -p sync-deriv --lib empty_windows_leave_the_ring_unchanged`: 1 passed.

## D-045: One stored bar series per normalized symbol and timeframe; many sync-SOURCE adapters write into it (owner, 2026-12-03)

- **Decision:** Redis keeps one series per normalized symbol and timeframe. Every sync-SOURCE adapter that carries that symbol writes into the same series, and the reader serves that one series. Per-source copies are not stored, to save space. Provenance is a field on each bar, not a separate key.
- **Why:** the owner wants the chart to treat every source the same, a new source to add only an adapter, and no duplicate storage. This supersedes the D1 guess in the 15-15 discussion (keep both keys).
- **Evidence:** owner direction 2026-12-03 ("yes, many sync can write the same normalized symbol, store in redis only one"). Current keys: `bars:{source}:{tf}:{symbol}` and `bars:shared:{tf}:{instrument}` (redis_bars.rs:154, :162).
- **Impact:** needs a symbol normalization map and a conflict rule for overlapping bars (see phase 15 CONTEXT, discussion 2026-12-03). Retires the per-source `bars_*` branches in routes/market.rs once the reader serves the shared series.

## D-050: Keep the 50 orphan per-source bar keys for now (owner, 2026-12-03)

- **Decision:** the 50 `bars:{source}:{tf}:{symbol}` keys in production Redis stay; no DEL. Revisit after the M1-only deploy has run for a while.
- **Why:** nothing reads or writes them since 12-03, so keeping them costs only space; a DEL is irreversible.
- **Evidence:** measured. 664 `bars:*` keys, 50 per-source with no writer, 9 with a shared twin (15-16-measure.txt Task 1). Owner answer at the 15-16 Task 7 checkpoint.
- **Impact:** a later cleanup needs its own owner go. Plan 15-16 was dropped (2026-12-03); this decision stands on its own: the keys were not deleted.

## D-049: Older H1 and D1 depth is fetched from the source on zoom-out and stored under the shared symbol (owner, 2026-12-03)

- **Decision:** live sync keeps M1 only (D-048). When a user zooms past the stored range for H1 or D1, the hub fetches that older range once from the source and writes it into the shared series for that symbol, so the next viewer reads it from the store.
- **Why:** keeps live source calls at the minimum while the chart still reaches older history on demand. Owner chose option (b) over shorter depth or larger M1 retention.
- **Evidence:** owner answer 2026-12-03 ("yes, take b. fetch data will store for share symbol"). Depth option analysis in the D-048 discussion.
- **Impact:** a zoom-out request triggers one upstream history call per symbol and timeframe per range. Needs a per-range budget and the existing demand record. Source adapters need a history call (the `to` path in 15-15 and 15-16).

## D-048: Sync M1 only from each source; derive M5 and higher from M1 locally (owner, 2026-12-03)

- **Decision:** each sync-SOURCE calls its upstream for M1 only, and only after the M1 candle closes (plus the forming bar for live). M5, M15, M30, H1, H4 and D1 are aggregated from the stored M1 bars inside the hub. Source calls per symbol drop from one per timeframe to one.
- **Why:** the owner asked for the minimum calls to each source. Upstream rate limits are the constraint behind the earlier budget work.
- **Evidence:** owner direction 2026-12-03 ("keep minimum call to source, we schedule only sync data M1 in real, after candle M1 close calc candle 5M"). Measured: the cap for M1 is 5,000 bars (redis_bars.rs cap()), about 3.5 trading days of 24h data.
- **Impact:** (1) H1 and D1 depth is limited to the M1 retention window unless M1 retention grows or higher-TF history is fetched separately (open, see STATE). (2) Bar boundaries for D1 depend on the source's trading day (S3, UTC alignment), which the aggregator must apply. (3) Plan 15-16 scope changes: sinks write M1 and the aggregator writes the rest.

## D-047: 15-16 absorbs 15-15 Task 2 (the `to` fix on the regular source paths) (owner, 2026-12-03)

- **Decision:** the XAUUSD `to` fix is built inside the shared-store reader (15-16 Task 4), not as a separate patch to the per-source handlers. 15-15 keeps its other tasks.
- **Why:** the per-source handlers are being retired by D-045 and D-046; patching them first would be throwaway work.
- **Evidence:** measured `to` ignored in bars_biquote and bars_dnse (routes/market.rs); biquote.io honours `to` (measured). Owner approved the absorption (2026-12-03).
- **Impact:** 15-15 Task 2 moved; the red unit test stays and becomes the AC-2 test of 15-16.

## D-046: Shared-series conflict and alignment rules (owner agreed, 2026-12-03)

- **Decision:** (S1) one canonical symbol name per instrument, with a mapping table from each source's symbol names, built from the source's own symbol list. (S2) a per-symbol source priority list decides conflicts; the first closed bar from the highest-priority source is kept, and lower-priority writers only fill gaps. (S3) every adapter aligns bars to UTC before writing, so one day is one candle in the shared series.
- **Why:** one series per symbol (D-045) needs a single name, a predictable winner for overlapping bars, and bars cut at the same boundary.
- **Evidence:** owner agreed with the proposed defaults (2026-12-03). Overlap with DEBT-084 (broker midnight vs UTC).
- **Impact:** the mapping table and priority list are new config; the adapter contract must include UTC alignment and closed-bar rules.

## D-044: 15-14 zoom-out history: backfill on demand (owner choice, 2026-12-03)

- **Decision:** when a zoom-out asks for bars older than the ring holds, fetch that range from upstream, bounded per request, and append to the ring. Owner chose this over a background backfill for the watched list and over notice-only.
- **Evidence:** measured. FPT ring depth per source and timeframe in phases/15-mxv-smart-cache/15-14-history-measure.txt; the choice in 15-14-backfill-decision.txt. Upstream equity history is not yet verified (DEBT-091).
- **Impact:** 15-14 Task 3 is blocked on DEBT-091. Tasks 4 and 5 proceed for the notice path.

## D-043: Demand-driven fetching stays for biquote, binance, bybit and deriv (confirms D-041)
- **Date:** 2026-12-03  **Plan:** 15 (phase-level, after 15-05..08 UNIFY)  **Status:** decided (owner answer "yes" to the question on DEBT-076)
- **Decision:** keep the demand reconciler as built in D-041. Fetch budget follows viewers; the sync does not walk the configured list for these four sources.
- **Why:** the owner chose build over drop; the same decision is recorded here so the phase exit has a D-NN row, not only the debt store's DEBT-076 check.
- **Consequences and assumptions:** the live hub-to-sync round trip is still open (DEBT-078 is marked done by its check, but the full HTTP path has not run end to end). Staging checkpoints DEBT-070 to 075 stay owner-gated.
- **Evidence:** D-041 unit tests and the live Redis round trip recorded in DEBT-078; this decision adds no code.

- **D-036 (2026-12-03, 15-12):** a same-symbol, same-timeframe source switch is forced through a timeframe flip and back (M1 to M5 to M1), because Vela ignores setMarket for an unchanged symbol and timeframe. Owner chose this over a per-source symbol key and over a Vela bundle edit. Same-symbol source switch reloads the chart.

## D-051: Redis read-through cache; the hub fetches every source on a miss; TTL is a real expiry of one timeframe (owner, 2026-12-03)

- **Decision:** (a) `/api/bars` reads Redis first; on a miss the hub itself fetches from the origin for every source (deriv, bybit, binance, biquote, dnse, fireant, mxv), returns the bars and stores them under the normalized symbol. The sync services stay stopped. (b) The stored key expires after one timeframe length (M1 60 s ... D1 86,400 s), with no stale copy: after expiry a source outage returns 502 with the cause. (c) The broker-to-symbol relation for the search bar is stored in one Redis key, built at boot and on a schedule.
- **Why:** owner direction after the 15-16 rollback and the flush ("using redis as cache layer ... if miss cache, make request origin source ... ttl is timeframe (M1 is 60)"); owner picked "Hub fetches all" and "Pure expiry" at the 15-17 plan questions.
- **Evidence:** measured. The hub has no upstream call for dnse, fireant or mxv today (routes/market.rs bars_dnse Miss returns 404; lib.rs:165); the fetch code exists in the sync-dnse and sync-fireant libraries.
- **Impact:** supersedes the sync-push direction of D-048 and D-049 for now (not built). Removes the 12-02 stale-on-error control (risk block in 15-17-PLAN.md, DEBT-097). Plan 15-17.

## D-052: FireAnt and MXV serve D1 only; DNSE has no H4; other timeframes are refused (owner, 2026-12-03)

- **Decision:** on a bar-cache miss, `source=fireant` and `source=mxv` fetch only D1 (FireAnt historical-quotes takes dates); any other timeframe returns 502 with "has daily bars only; tf X is not available". `source=dnse` H4 returns 502 "DNSE has no H4 bars". No fallback to another source and no H4 built from H1.
- **Why:** owner answer at 15-17 APPLY Task 1 ("D1 only, error otherwise"), over a DNSE fallback for FireAnt intraday and over building H4 from H1.
- **Evidence:** measured. sync-fireant has no intraday endpoint (fireant.rs history_page :397, bars :276 both date-ranged); sync-dnse resolution() has no H4 (client.rs). 15-17-measure.txt F10, F11.
- **Impact:** narrows 15-17 AC-5 for fireant and mxv to D1. A FireAnt FPT intraday chart now shows the 502 cause instead of the DNSE-written shared ring it read before the flush.

## D-053: bar cache is a sorted set with a fresh marker (supersedes D-051b expiry)
- Phase: 15 (15-18). Date: 2026-12-03. Owner.
- Decision: bars live in a Redis ZSET per tf and normalized symbol (score = bar time) with a 7-day idle expiry;
  a marker key with EX = one timeframe marks the head fresh. Marker gone: fetch only bars since the newest
  stored bar and overwrite the forming bar. Zoom-out pages read from the set when it holds the range, else are
  fetched from the origin and merged.
- Evidence: measured. Owner answers "Fresh marker (Recommended)" and "Yes, fill gaps (Recommended)" after
  "cache bars need to use redis structure, json not good for incremental update".
- Impact: D-051b's whole-key expiry is replaced; its no-stale rule is kept for now (15-18 A2, DEBT-097).

## D-054: delete the old bars:shared LISTs and reuse the name for the ZSET
- Phase: 15 (15-18). Date: 2026-12-03. Owner ("1. ok").
- Decision: at the 15-18 deploy, delete only keys `bars:shared:*` of TYPE list (132 measured), after a BGSAVE;
  the sorted set then uses `bars:shared:{tf}:{sym}`. Exception to D-050 for these keys only.
- Evidence: measured. Host SCAN: bars:shared:* 132 lists, ttl -1; bars:v2:* 2 strings; per-source 0.
- Impact: one bar prefix. The stopped syncs write LISTs to this name: they must stay stopped or be changed first.

## D-055: dev and host run services the same way: mise plus pitchfork, no systemd
- Phase: 15 (15-19). Date: 2026-12-03. Owner.
- Decision: mise owns tools, env and per-service start tasks; pitchfork supervises redis, the hub, symbols-loop
  and the /app caddy front on dev (Windows) and host (Linux) from one pitchfork.toml; boot is a cron @reboot line.
  Postgres stays as it is.
- Evidence: measured. Owner answers "cron @reboot (Recommended)", scope "vtv hub + Redis" and "Caddy front (/app)",
  and Windows support for pitchfork (since v2.18).
- Impact: the hub's systemd sandbox goes away (DEBT-103); logs move from journald to pitchfork.
