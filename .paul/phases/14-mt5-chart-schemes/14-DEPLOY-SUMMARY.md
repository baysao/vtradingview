---
phase: 14-mt5-chart-schemes
plan: deploy
completed: 2026-12-02T16:00:00+07:00
duration: ~55min
description: "v0.3.13 (the 14-02 two-level theme + brand surface) deployed live on vtradingview.com; SOURCE.txt names 223294a; all pages and brand assets verify 200"
type: Summary
about: vtradingview
---

# 14-DEPLOY SUMMARY: v0.3.13 live (the 14-02 surface)

## What was deployed

Tag `v0.3.13` = commit `223294a` (main HEAD; `hub/` and `crates/` byte-identical
to the phase commit `7f5a4b9`). The served site now runs the two-level theme
model (three system buttons + chart-only MT5 override with `none`, fresh
default Light + none) and the brand marks (favicon, bar icon, engine lockups).
v0.3.12 (the superseded 14-01 grouped-dropdown surface) is retired.

## Deploy path (measured, not the ops/README.md happy path)

- Build: `cargo zigbuild --release --target x86_64-unknown-linux-musl -p
  hub-server` on the dev box (zig via `pip install ziglang` 0.17.1; target
  dir `target/x86_64-unknown-linux-musl/`, 23m41s). Tarball
  `vtv-v0.3.13-linux-x64.tar.gz` (hub-server only), sha256
  `782ed102…`, scp'd to `/app/registry/` (hash verified on host).
- Host install: `mise install --force http:vtv@0.3.13` under MISE_ENV=host.
  **Gotcha:** mise 2026.11.13 did not apply the `rename_exe = "vtv"` contract
  on this install (dir held `hub-server`, `mise which vtv` errored). Fixed by
  renaming the file to `vtv` + chmod +x inside the install dir. Watch for a
  mise upgrade or a rename_exe regression next deploy.
- Binary swap: systemd unit `/etc/systemd/system/vtv.service` ExecStart
  repointed `http-vtv/0.3.11/vtv` -> `http-vtv/0.3.13/vtv`, daemon-reload,
  restart (the unit had been pinned at 0.3.11 even while 0.3.12's static
  update ran; 0.3.11 and 0.3.12 binaries were sha-identical).
- Static tree: `/app/vtradingview/repo` (HUB_STATIC_DIR) had origin pointing
  at the OLD public repo (`baysao/open-source-tradingview`), so `git fetch`
  brought nothing new. Repointed origin to `https://github.com/baysao/vtradingview`,
  fetched, `git checkout -f --detach v0.3.13` (tree clean after), then wrote
  the real `hub/SOURCE.txt` for the rev (DEBT-032 rule; the repo placeholder
  is not the offer). All served hub pages verified LF (CSP gotcha).
- Rollback: re-pin ExecStart to `http-vtv/0.3.11/vtv` + checkout the old rev.

## Verification (public, from the dev box)

`/api/health` green (feeds ticking), `/SOURCE.txt` names commit `223294a`
tag `v0.3.13`, `theme.js` carries 8 `chartPreset` references, `/hub.html`
200 with `chartPreset` + `brand/` markers, `/brand/favicon-32x32.png` 200,
`/brand/site.webmanifest` 200 (`application/manifest+json`), `/brand/logo-light.png`
200, settings/vela/lightweight/klinechart/privacy/notices all 200 locally,
unit log clean (no error/panic/warn lines).

## AC result

| AC | Status | Evidence |
|----|--------|----------|
| DEPLOY-1 v0.3.13 live, SOURCE names the rev | PASS | public SOURCE.txt |
| DEPLOY-2 14-02 surface served | PASS | chartPreset markers + brand 200s |
| DEPLOY-3 no regression on other pages | PASS | all pages 200, log clean |

## Debt

No new rows. Store after the run: done=49, open=14, waiting=2, dropped=1,
overdue=0.

---
*Completed: 2026-12-02*
