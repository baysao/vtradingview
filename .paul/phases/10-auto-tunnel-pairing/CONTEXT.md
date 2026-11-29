# Phase Context

**Phase:** 10 — Auto tunnel and callback pairing
**Generated:** 2026-11-28 (discuss session; bore explored and dropped, cloudflared kept)
**Status:** Ready for planning

## Goals

- No Cloudflare login anywhere in the pairing flow. The manager auto-runs the no-login quick
  tunnel (`cloudflared tunnel --url http://127.0.0.1:<bridge_port>`); no named tunnel, no
  `tunnel login`, no Cloudflare account step.
- Retry is required behaviour, not an error: every tunnel restart produces a new
  `https://*.trycloudflare.com` domain, the manager sends it to the server, and the server's
  bridge record updates. The hub keeps streaming across domain changes.
- The callback URL replaces the OTP. Settings mints one URL with the token embedded
  (session-scoped, like today's code). The app auto-extracts the code from that URL and pairs;
  the same channel carries pairing status back to the app.
- D-032 surface untouched: the tunnel still forwards the bridge's own HTTP port; only the
  registered URL's shape changes (trycloudflare.com domain instead of a user-registered URL).

## Approach

- Tunnel: manager spawns cloudflared quick tunnel and parses the assigned domain from its
  output, reusing the v0.3.5 reader-thread + snapshot-poll plumbing (the login UX it fed is
  retired; the plumbing survives).
- Pairing flow: Settings mints the callback URL; browser on the VPS means click and the
  callback route redirects to the manager's deeplink; no browser means the user copies the URL
  and pastes it into the app, which fetches and verifies the token. One artifact, two paths.
- Panel UI: the URL input is hidden by default; a button reveals the paste field for the
  no-browser case ("request input").
- Re-announce: an already-paired manager sends each new domain with the held BRIDGE_TOKEN,
  no URL or code re-entry.
- Rejected alternative (2026-11-28): self-hosted bore on vtradingview.com. Dropped because its
  data plane is unencrypted (secret covers the handshake only), it exposes a plaintext TCP port,
  and it has no mapping API, so port discovery needed client-side stdout parsing anyway.
  Cloudflared's quick tunnel gives edge TLS for free.

## Constraints

- D-037's pairing rules carry to the callback token: expiring, single-use, session-scoped;
  the involved routes authenticate by body secret and stay exempt from the gate Origin rule.
- The token lives in a URL: server logs must redact it (phase-07 logbus redaction precedent),
  and it is shown only inside the owner's session.
- Quick tunnel URLs are https at the Cloudflare edge, so no plaintext regression versus bore.
- G6 SSRF guard unchanged: trycloudflare.com is public and passes.
- The manager needs its own deeplink scheme (for example `vtradingview-manager://`;
  `vtradingview://` belongs to the v0.2 desktop shell) plus OS protocol registration at install
  time, and the 09-04 single-instance plugin receives the URL when the app is already running.
- Manager command additions follow the capability gotcha: build.rs AppManifest `.commands`,
  `capabilities/manager.json`, and `tests/capability.rs` (list AND count) change together.
- DEBT-047 (owner host run on 103.93.92.204) still gates phase-09 exit; this phase is
  independent of it and does not wait on it.
- PILE-UP rule: 16 open rows against a budget of 12, so this phase's first plan schedules at
  least one discharge (DEBT-045 and DEBT-046 are the cheapest).
- Owner rule (2026-11-28): every bug/error path this phase adds tracks in Rustrak (project
  vtradingview:mt-manager). New manager commands follow the CommandError pattern (one LogDir
  line + one Rustrak event tagged `failure_kind`); tunnel death, re-announce failures and
  pairing verification failures surface as events, never silent logs.

## Open Questions

- Route shapes: does `/api/me/mt5/pair` (D-037) take the URL-derived code plus domain, and
  which new token-authenticated route carries the retry re-announce?
- Where the https-to-deeplink redirect lives so the same callback URL works both clicked and
  pasted (paste path = the app fetches the URL directly, no redirect needed).
- Quick-tunnel failure policy: restart cadence and backoff, what the panel shows while the
  tunnel is down, how status changes propagate.
- What Settings' pairing screen keeps beyond minting the callback URL; revoke from either
  side must survive unchanged in behaviour.
- ROADMAP.md has no phase-10 row yet: register the phase before or inside /paul:plan.

## Additional Context

- Verification sketch for the accept: fresh pair with no browser (copy, paste, paired, bridge
  record updated); kill cloudflared and watch the auto-restart re-announce the new domain with
  the hub still streaming; revoke from either side removes the bridge.
- The callback URL is symmetric with the OTP flow it replaces: same copy-from-Settings,
  paste-into-panel interaction, one artifact instead of two.

---

*This file is temporary. It informs planning but is not required.*
*Created by /paul:discuss, consumed by /paul:plan.*
