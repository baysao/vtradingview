# Rustrak projects (error tracking and access logs)

Instance: https://sendme.giaodich.online (MCP endpoint: /mcp). Rules are in AGENTS.md, section "Error tracking: Rustrak".

Status: hub-server and desktop projects created via the API (ids 2 and 3). DSNs are in `.env`, never in this file.

| Service | Rustrak project | Project id | DSN env var | Where the env var lives | Status |
|---|---|---|---|---|---|
| hub-server (vtv) | vtradingview:hub-server | 2 | RUSTRAK_DSN_HUB_SERVER | .env locally (git-ignored); /etc/vtv/env on the host | wired, verified (bind-error event received) |
| desktop (Tauri) | vtradingview:desktop | 3 | RUSTRAK_DSN_DESKTOP | .env locally (git-ignored) | wired, compiles and passes clippy; not run yet |
| mt5 manager app | vtradingview:mt-manager | 1 | RUSTRAK_DSN_MT_MANAGER | .env locally (git-ignored) | existing, receiving events (96 stored) |
| mt5-bridge | vtradingview:mt5-bridge | 4 | RUSTRAK_DSN_MT5_BRIDGE | .env locally (git-ignored); /etc/vtv/env on the host (the hub serves it via `POST /api/me/mt5/paired/{id}/config`) | wired 09-06, verified (self-check issue VTRADINGVIEW-MT5-BRIDGE-1, 2026-11-29) |

Naming: every project is `vtradingview:NAME`, where NAME is the service's short name. The existing project is named `vtradingview:mt-manager`; it is left as is. Other services get their own project when they are wired.

The API token is `RUSTRAK_TOKEN` in `.env` (git-ignored). Never print it or commit it.

## Check a project is receiving

1. Send a test event from the service (for example a deliberate panic in a debug build).
2. Confirm the event appears in the project's Issues.
3. Confirm access logs appear under Logs (when the service's logger is wired).
4. Record the date and the issue id here.

## Debug and track workflow

- Open the issue in Rustrak, or pull it through MCP (`list` issues, then read it).
- Reproduce locally, fix, run the gates in AGENTS.md.
- Commit with `Rustrak-Issue: <id>` in the message.
- Resolve the issue only after the fix is verified (resolve_issue or update_issue_status).
- Never delete issues through the assistant.

## Log

| Date | Event |
|---|---|
| 2026-11-29 | Note created. MCP endpoint confirmed on (401 without token). Created vtradingview:hub-server (id 2) and vtradingview:desktop (id 3) via API. DSNs stored in .env. |
| 2026-11-29 | Wired hub-server and desktop to the sentry 0.49 SDK (error events only, rustls ring provider). hub-server: a bind-error test event reached project 2 (1 issue). Desktop: compiles, clippy clean, not run. |
| 2026-11-29 | 09-06: created vtradingview:mt5-bridge (id 4) via MCP; wired the bridge (sentry 0.49, manager's feature set, error-only, before_send secret scrubber). Live self-check event arrived as issue VTRADINGVIEW-MT5-BRIDGE-1 (resolved — it is the proof, not a defect). DSN also appended to /etc/vtv/env on the host so the config route can serve it once a vtv release ships the route. |
