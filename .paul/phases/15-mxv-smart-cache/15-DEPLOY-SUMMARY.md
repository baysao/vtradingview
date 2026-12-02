# 15 DEPLOY: hub 0.3.14 live on vtradingview.com (2026-12-02)

- Built: musl release of `hub-server` from commit 5540030 (cargo zigbuild, 8m39s, exit 0).
- Artifact: `vtv-v0.3.14-linux-x64.tar.gz`, sha256 90f1be5dce475523222ad71199f906011753bb733ede3118a374d14a42ddb2e5, uploaded to /app/registry, hash verified on host.
- Install: /home/ubuntu/.local/share/mise/installs/http-vtv/0.3.14/vtv (static musl, no dynamic deps).
- Switch: vtv.service ExecStart repointed 0.3.13 -> 0.3.14, daemon-reload, restart. Unit backup: /tmp/vtv.service.bak-0.3.13 on host.
- Static tree /app/vtradingview/repo checked out at 5540030; hub/SOURCE.txt names it.
- Verified public: /api/health 200, /SOURCE.txt 200 (commit 5540030), 8 pages 200, favicon 200, /api/bars binance BTCUSDT M1 200, journal 0 error/panic lines after restart.
- Demand key confirmed live: `M1:BTCUSDT` written on view (ZADD demand:shared).

Not deployed: the sync services (sync-biquote, sync-binance, sync-bybit, sync-deriv). They stay off until the owner's staging checks (DEBT-070..075) and DEBT-081 close.

Rollback: `sudo sed -i 's#http-vtv/0.3.14/vtv#http-vtv/0.3.13/vtv#' /etc/systemd/system/vtv.service && sudo systemctl daemon-reload && sudo systemctl restart vtv.service`, then check out the 0.3.13 rev in /app/vtradingview/repo (v0.3.13 = 223294a).

Deploy notes: the repo's ops/deploy.sh assumes /opt/vtv, which this host does not use; the real layout is the one in 14-DEPLOY-SUMMARY.md. A host origin fix was needed (SSH URL was set by mistake, restored to the public HTTPS URL).
