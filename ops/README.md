# Ops: the production VPS runbook

The production host is one rented Linux VPS in a region that reaches the Binance and Bybit
public endpoints (not US; spec Q1). It opens **no inbound port except SSH**. Everything public
arrives through the Cloudflare Tunnel. This file is the runbook; every command assumes you are
on the host with sudo, or says otherwise.

## What runs where

Services run under pitchfork (mise's daemon manager), the same way on dev and the host, with no
systemd unit of ours (owner decision 2026-12-03, D-055). On the host, `/app/pitchfork.toml`
(copy of record: `ops/app/pitchfork.toml`) holds two peer daemons under one supervisor:

| Daemon | Runs | Listens on | Config |
|---|---|---|---|
| `caddy` | `/app`: `mise run serve` (caddy run --config Caddyfile) | 80/443 | `/app/Caddyfile` |
| `vtradingview` | this repo: `mise-tasks/serve` = redis and the hub as one group | 127.0.0.1:6379, 127.0.0.1:8770 | `/etc/vtv/env`, `ops/redis.conf` |
| cloudflared | its own installer (unchanged) | outbound only | `/etc/cloudflared/config.yml` |
| Postgres 17 | distro service (out of scope for D-055) | 127.0.0.1:5432 | distro config |

`mise-tasks/svc` starts each member with host settings when `/etc/vtv/env` exists (hub: `mise which vtv`;
redis: the mise redis, data in `REDIS_DIR` = /var/lib/vtv-redis) and dev settings otherwise. Any member
exiting restarts the group; redis saves its RDB on every clean stop.

The symbol catalog is the hub's own background collector (16-01), not a third child: on boot
and every `SYMBOLS_INTERVAL` (default 3600 s) the hub fetches each source's list and writes the
`symbols:*` keys with staging+RENAME, refusing an empty fetch so a failed refresh never clears a
set. Env: `SYMBOLS_INTERVAL`; fireant needs `SYNC_FIREANT_ACCOUNTS`. Key layout, per-source fetch
sources and the caps rule: `docs/hub-symbols.md`.

Control (same task names on dev): `mise run up | down | status | logs | restart` in the repo acts on
`vtradingview`; in `/app`, `mise run up` (ops/app/mise-tasks.toml) re-applies caddy's bind-ports
capability and starts both. Boot: one line in the ubuntu crontab,
`@reboot cd /app && PATH=/home/ubuntu/.local/bin:/usr/bin:/bin mise run up`. Logs:
`pitchfork logs vtradingview` (SQLite store, 7 days).

## VPS prep (one time)

```sh
# packages
sudo apt update && sudo apt install -y postgresql-client-17 curl
# cloudflared and rclone from their own install docs; verify:
cloudflared --version && rclone --version

# rustup is only for the build fallback (mise-tasks/deploy without --from-mise); the prebuilt
# release route installs the binary with mise and needs no toolchain
# curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
curl https://mise.run | sh   # the binary installer: mise install, mise which vtv

# service user: no login shell, no sudo
sudo useradd -r -m -d /opt/vtv -s /usr/sbin/nologin vtv

# layout
sudo mkdir -p /opt/vtv/repo /opt/vtv/hub/logs /opt/vtv/hub/.cache/orderflow
sudo git clone <REPO_URL> /opt/vtv/repo        # the public repo; see AGPL below
sudo chown -R vtv:vtv /opt/vtv

# firewall: SSH only (ufw example; adjust to the provider's tooling)
sudo ufw default deny incoming && sudo ufw allow OpenSSH && sudo ufw enable
```

## Postgres 17

Install the server from the PGDG repo (the distro repo may lag). Then:

```sh
sudo -u postgres createuser vtv --pwprompt   # or peer auth; adjust DATABASE_URL
sudo -u postgres createdb -O vtv vtv
```

Keep Postgres on loopback (`listen_addresses = 'localhost'`): the hub connects locally; the
tunnel never reaches it directly.

## The env file (the only place secrets live)

```sh
sudo install -m 640 -o root -g vtv /dev/null /etc/vtv/env
sudoedit /etc/vtv/env
```

Contents (no quotes needed, systemd parses them; never commit this file):

```text
HUB_HTTP_PORT=8770
AUTH_ENABLED=true
PUBLIC_ORIGIN=https://vtradingview.com
DATABASE_URL=postgres://vtv:<password>@127.0.0.1:5432/vtv
GOOGLE_CLIENT_ID=<from Google Cloud console>
GOOGLE_CLIENT_SECRET=<from Google Cloud console>
VTV_SECRET_KEY=<32+ random bytes, base64url; see .env.example for a generator>
ADMIN_EMAILS=<comma-separated admin addresses>
R2_BACKUP_REMOTE=r2
R2_BACKUP_BUCKET=vtradingview-db
```

Contract: every variable above is required except `ADMIN_EMAILS` (optional) and the two
`R2_BACKUP_*` names (required by the backup unit only). Mode 0640 root:vtv. `hub-server`
refuses to start naming any missing one. No secret value may appear in the repo, in any ops
file, or in any log (the server's `Config` Debug output redacts them already).

Rotation:

- `VTV_SECRET_KEY`: rotating it invalidates every session (users sign in again). Rotate on
  suspicion of leak only: new key, restart, users re-sign-in.
- `GOOGLE_CLIENT_SECRET`: rotate in the Google Cloud console, then update the env file and
  restart; sign-in is broken until they match.
- R2 token: rotate in the Cloudflare dashboard, update rclone's config (below), test one
  `mise run backup:check` then one manual run.

## Cloudflare Tunnel

One-time, on the host (or from anywhere with the cert):

```sh
cloudflared tunnel login                     # browser once
cloudflared tunnel create vtradingview       # writes the credentials file
sudo cp /opt/vtv/repo/ops/cloudflared.yml /etc/cloudflared/config.yml
sudo cloudflared service install <token from the create output>
```

Then in the Cloudflare dashboard point `vtradingview.com` (and `www`, if used) at the tunnel.
Verify from the outside: `curl -fs https://vtradingview.com/api/health`. The host still has no
inbound port; HSTS is set by Cloudflare, not by the origin.

## Services

Bootstrap once, then start (see "What runs where" for the daemons):

```sh
cd /app/vtradingview/repo
MISE_ENV=host mise install              # every pinned tool (vtv, redis, pitchfork, ...)
cd /app && mise run up                  # caddy + vtradingview under pitchfork
MISE_ENV=host mise run status           # from the repo: the daemon list
```

Deploy a released version (no systemctl; writes hub/SOURCE.txt, pins the version in the git-ignored
`mise.host.local.toml`, restarts `vtradingview`, smokes local and public `/api/health`, prints the rollback):

```sh
cd /app/vtradingview/repo && MISE_ENV=host mise run deploy 0.3.38 8c20679
```

## Backups

`mise-tasks/backup` runs nightly at 04:00 UTC (cron or the retired timer as schedule): `pg_dump --format=custom`,
uploaded by rclone to R2, objects older than 14 days pruned, a zero-byte dump fails the unit
instead of becoming the only restore point.

rclone setup (as vtv, token scoped to the backup bucket only):

```sh
sudo -iu vtv rclone config    # create remote `r2` (Cloudflare R2, Access Key + Secret)
```

Restore drill (monthly, and after every change to the restore path):

```sh
sudo -iu vtv bash /opt/vtv/repo/ops/restore_drill.sh
```

The drill downloads the newest dump, restores into a scratch database on the same Postgres
server (never the production database), asserts the schema_migrations versions against the
repo's migration files, prints per-table row counts, boots the release hub-server against the
scratch, and tears down only its own PIDs. First real drill on the host is DEBT-019.

## Verification checklist (run after setup and after every deploy)

```sh
MISE_ENV=host mise run service vtv status; systemctl is-active cloudflared
ss -tlnp | grep -v -E '127.0.0.1|::1'   # nothing listening on a public interface but sshd
curl -fs https://vtradingview.com/api/health
curl -fs https://vtradingview.com/SOURCE.txt
MISE_ENV=host mise run backup:check
```

## AGPL note

The service is AGPL-3.0-only. The hosted site must offer its exact source: `hub/SOURCE.txt`
(written by `mise-tasks/deploy` at every deploy) names the commit, and the repository URL in it
must be public before launch. Keep the repo public; a private repo breaks the licence offer.

## Launch blockers not solved on this host (owner rows)

- DEBT-018: the Cloudflare account, the `vtradingview` tunnel, DNS, and the VPS itself.
- DEBT-019: the first real restore drill on this host after the first nightly backup exists.
- DEBT-020: privacy page contact address and final text (Q9).
- DEBT-021: the public repository URL filled into `hub/notices.html` (DEBT-018's prerequisite
  domain work makes the URL real).
- Q2 (data redistribution terms), Q3 (trademark): read before announcing.

## Hub page changes need a vtv.service restart

The hub's pages (`hub/*.html`) are served with a Content-Security-Policy that lists a `sha256` hash for each inline `<script>` block. The CSP hashes are computed when the process starts, not per request. So after any change to a page's inline script, restart the service before or right after the files are in place:

    sudo systemctl restart vtv.service

Without the restart the browser blocks the changed inline script, and the hub never initialises. Check the live page afterwards: the hub must reach `st` (the hub's state object) and show no CSP errors from our own scripts.
