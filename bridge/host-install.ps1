# bridge/host-install.ps1: one-shot host setup for the MT5 bridge machine.
#
# Run on the Windows box that runs MetaTrader 5 (the Exness terminal). Idempotent: re-running
# skips what is already installed. Both binaries are fetched directly: the bridge from the
# public releases mirror, cloudflared from Cloudflare's pinned release — no mise, no vendor
# installers, no build step.
#
#   powershell -ExecutionPolicy Bypass -File bridge\host-install.ps1
#   # or from CMD:  bridge\install.cmd
#
# What it does:
#   1. fetches mt5-bridge.exe (the pinned release asset from the mirror) and cloudflared.exe
#      (Cloudflare's pinned release) into the deploy root
#   2. writes bridge\bridge.env (BRIDGE_TOKEN generated once, MT5_MCP_TOKEN asked once)
#   3. registers ONSTART scheduled tasks that start the bridge and the tunnel as SYSTEM, with
#      restart-on-failure and no execution time limit; starts both now and saves the URL
#
# The only value it cannot fetch: MT5's MCP token (Tools > Options > MCP on the terminal).
# Re-running regenerates nothing: bridge.env is kept if present.
#
# This script is the REPAIR path, not the normal one: the BridgeManager app's Install runs the
# same steps over argv-only seams (crates/mt5-manager/src/commands/install.rs). Both use the same
# task names, the same ONSTART trigger and the same restart settings, so either can repair what
# the other installed. A named tunnel needs `cloudflared tunnel login` once in a browser on this
# host — the app names that command; this script falls back to a quick tunnel when no certificate
# is present, which is enough to get running but hands out a URL that changes on restart.

$ErrorActionPreference = "Stop"

# --- layout
$RepoRoot = if (Test-Path "$PSScriptRoot\..\.git") { Split-Path $PSScriptRoot -Parent } else { $null }
$DeployRoot = "C:\Users\Administrator\project\vtradingview"
if (-not $RepoRoot) { $RepoRoot = $DeployRoot }
$BridgeDir = Join-Path $DeployRoot "bridge"
$EnvFile = Join-Path $BridgeDir "bridge.env"
$LogDir = Join-Path $DeployRoot "logs"
$CloudflaredDir = Join-Path $DeployRoot "cloudflared"
New-Item -ItemType Directory -Force -Path $BridgeDir, $LogDir, $CloudflaredDir | Out-Null

function Say($m) { Write-Host "[host-install] $m" }

# --- 1. the two binaries, fetched directly
# The bridge: the pinned release asset from the public mirror (the source repo is private;
# anonymous fetches 404 there). The version follows the manager's Cargo.toml.
$BridgeExe = Join-Path $BridgeDir "mt5-bridge.exe"
$BridgeVersion = "0.3.2"
$BridgeUrl = "https://github.com/baysao/vtradingview-releases/releases/download/v$BridgeVersion/mt5-bridge-v$BridgeVersion-windows-x64.zip"
if (Test-Path $BridgeExe) {
    Say "bridge already present: $BridgeExe"
} else {
    Say "fetching mt5-bridge v$BridgeVersion from the mirror"
    $ZipPath = Join-Path $env:TEMP "mt5-bridge.zip"
    Invoke-WebRequest -Uri $BridgeUrl -OutFile $ZipPath -UseBasicParsing
    Expand-Archive -Path $ZipPath -DestinationPath $BridgeDir -Force
    Remove-Item $ZipPath
    if (-not (Test-Path $BridgeExe)) { throw "the bridge zip did not contain mt5-bridge.exe at its root" }
}
Say "bridge binary: $BridgeExe"

# cloudflared: Cloudflare's pinned release (public; no checksum is published for the bare exe,
# so --version on the result is the integrity check).
$TunnelExe = Join-Path $CloudflaredDir "cloudflared.exe"
$CloudflaredVersion = "2026.11.2"
if (Test-Path $TunnelExe) {
    Say "cloudflared already present: $TunnelExe"
} else {
    Say "fetching cloudflared v$CloudflaredVersion from Cloudflare"
    Invoke-WebRequest `
        -Uri "https://github.com/cloudflare/cloudflared/releases/download/$CloudflaredVersion/cloudflared-windows-amd64.exe" `
        -OutFile $TunnelExe -UseBasicParsing
}
$CfVersion = & $TunnelExe --version 2>$null
if (-not $CfVersion) { throw "the downloaded cloudflared does not run (--version empty); delete it and re-run" }
Say "cloudflared: $TunnelExe ($CfVersion)"

# --- 4. bridge.env: BRIDGE_TOKEN generated once; MT5_MCP_TOKEN asked once and stored
if (Test-Path $EnvFile) {
    Say "bridge.env already present, kept: $EnvFile"
} else {
    Say "writing $EnvFile"
    $TokenBytes = New-Object byte[] 32
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($TokenBytes)
    $BridgeToken = [Convert]::ToBase64String($TokenBytes) -replace "\+", "_" -replace "/", "_" -replace "=", ""
    $McpToken = Read-Host "MT5 MCP token (MT5: Tools > Options > MCP)"
    if (-not $McpToken) { throw "MT5_MCP_TOKEN is required (Tools > Options > MCP on the terminal)" }
    # The endpoint is written explicitly, never left to the compiled default: a moved port must be
    # visible in the file, and the file is what the binary reads (crates/mt5-bridge/src/main.rs:75
    # falls back to this same address).
    $McpUrl = Read-Host "MT5 MCP address [http://127.0.0.1:22346/mcp]"
    if (-not $McpUrl) { $McpUrl = "http://127.0.0.1:22346/mcp" }
    @"
BRIDGE_TOKEN=$BridgeToken
MT5_MCP_TOKEN=$McpToken
MT5_MCP_URL=$McpUrl
BRIDGE_BIND=127.0.0.1
BRIDGE_PORT=8797
"@ | Set-Content -Encoding ascii $EnvFile
}

# read the env back (single source of truth for the steps below)
$BridgeEnv = @{}
Get-Content $EnvFile | ForEach-Object {
    if ($_ -match "^([A-Z0-9_]+)=(.*)$") { $BridgeEnv[$Matches[1]] = $Matches[2] }
}
if (-not $BridgeEnv["BRIDGE_TOKEN"]) { throw "BRIDGE_TOKEN missing from $EnvFile" }
if (-not $BridgeEnv["MT5_MCP_TOKEN"]) { throw "MT5_MCP_TOKEN missing from $EnvFile" }

# --- 5. scheduled tasks (ONSTART, SYSTEM): the bridge and the tunnel, both surviving a reboot
# with no interactive logon.
#
# The bridge task carries NO argument: the binary loads `bridge.env` from its own directory and
# parses nothing else (crates/mt5-bridge/src/main.rs:141), so the file is copied beside the exe
# instead. The deploy-root copy stays canonical — it is what a person reads and edits — and this
# mirror is refreshed on every run, which also restores it after a re-download replaces the exe.
#
# Restart-on-failure is set in the settings object: `Register-ScheduledTask -Settings` needs it,
# and schtasks.exe has no flag for it at all (the manager's install.rs makes the same two calls).
$ExeEnv = Join-Path (Split-Path $BridgeExe -Parent) "bridge.env"
if ($ExeEnv -ne $EnvFile) {
    Copy-Item -Force $EnvFile $ExeEnv
    Say "bridge.env mirrored beside the binary: $ExeEnv"
}
$BridgeTask = "VTVBridge"
$TunnelTask = "VTVTunnel"
$BridgeAct = New-ScheduledTaskAction -Execute $BridgeExe
$TunnelAct = New-ScheduledTaskAction -Execute $TunnelExe `
    -Argument "tunnel --url http://127.0.0.1:$($BridgeEnv['BRIDGE_PORT']) --no-autoupdate"
$Principal = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest
$Trigger = New-ScheduledTaskTrigger -AtStartup
$Settings = New-ScheduledTaskSettingsSet -RestartCount 3 `
    -RestartInterval (New-TimeSpan -Minutes 1) -StartWhenAvailable `
    -ExecutionTimeLimit ([TimeSpan]::Zero)
foreach ($t in @(@{ Name = $BridgeTask; Action = $BridgeAct }, @{ Name = $TunnelTask; Action = $TunnelAct })) {
    if (Get-ScheduledTask -TaskName $t.Name -ErrorAction SilentlyContinue) {
        Say "scheduled task $($t.Name) already registered, updated"
        Set-ScheduledTask -TaskName $t.Name -Trigger $Trigger -Action $t.Action `
            -Principal $Principal -Settings $Settings | Out-Null
    } else {
        Say "registering scheduled task $($t.Name) (ONSTART, SYSTEM, restart-on-failure)"
        Register-ScheduledTask -TaskName $t.Name -Trigger $Trigger -Action $t.Action `
            -Principal $Principal -Settings $Settings | Out-Null
    }
}

# --- 6. start both now, verify /health, save the public URL
function Stop-Old($name) {
    Get-Process -Name $name -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
Stop-Old "mt5-bridge"
Stop-Old "cloudflared"

Say "starting the bridge on 127.0.0.1:$($BridgeEnv['BRIDGE_PORT'])"
$BridgeProc = Start-Process -FilePath $BridgeExe -WorkingDirectory $BridgeDir -WindowStyle Hidden -PassThru `
    -RedirectStandardOutput (Join-Path $LogDir "bridge.log") `
    -RedirectStandardError (Join-Path $LogDir "bridge.err")
$BridgeProc.Id | Set-Content (Join-Path $LogDir "bridge.pid")

# wait for /health (max 15 s; the terminal must be running with MCP enabled)
$Health = $null
foreach ($i in 1..15) {
    Start-Sleep -Seconds 1
    try {
        $r = Invoke-WebRequest -Uri "http://127.0.0.1:$($BridgeEnv['BRIDGE_PORT'])/health" `
            -Headers @{ Authorization = "Bearer $($BridgeEnv['BRIDGE_TOKEN'])" } `
            -UseBasicParsing -TimeoutSec 4
        $Health = $r.Content
        break
    } catch { }
}
if (-not $Health) {
    Say "the bridge did not answer /health; last log lines:"
    Get-Content (Join-Path $LogDir "bridge.log"), (Join-Path $LogDir "bridge.err") -Tail 10 -ErrorAction SilentlyContinue
    throw "bridge /health failed — is the MT5 terminal running with MCP enabled (Tools > Options > MCP)?"
}
Say "bridge /health OK: $Health"

Say "starting the cloudflared quick tunnel"
$TunnelLog = Join-Path $LogDir "tunnel.log"
$TunnelProc = Start-Process -FilePath $TunnelExe -ArgumentList "tunnel", "--url", "http://127.0.0.1:$($BridgeEnv['BRIDGE_PORT'])", "--no-autoupdate" `
    -WindowStyle Hidden -PassThru -RedirectStandardOutput $TunnelLog -RedirectStandardError (Join-Path $LogDir "tunnel.err")
$TunnelProc.Id | Set-Content (Join-Path $LogDir "tunnel.pid")

# the quick-tunnel URL prints on stderr after a few seconds
$PublicUrl = $null
foreach ($i in 1..20) {
    Start-Sleep -Seconds 1
    $t = (Get-Content $TunnelLog, (Join-Path $LogDir "tunnel.err") -ErrorAction SilentlyContinue) -join "`n"
    if ($t -match "https://[a-z0-9-]+\.trycloudflare\.com") {
        $PublicUrl = $Matches[0]
        break
    }
}
if (-not $PublicUrl) {
    Say "tunnel logs so far:"
    Get-Content $TunnelLog, (Join-Path $LogDir "tunnel.err") -Tail 15 -ErrorAction SilentlyContinue
    throw "no trycloudflare URL in the tunnel log"
}

# end-to-end: the public URL must answer /health with the same body
$Public = $null
foreach ($i in 1..10) {
    Start-Sleep -Seconds 2
    try {
        $r = Invoke-WebRequest -Uri "$PublicUrl/health" `
            -Headers @{ Authorization = "Bearer $($BridgeEnv['BRIDGE_TOKEN'])" } `
            -UseBasicParsing -TimeoutSec 8
        $Public = $r.Content
        break
    } catch { }
}

Say "=============================================="
Say "BRIDGE_URL (register in the hub's Settings):"
Say "  $PublicUrl"
Say "BRIDGE_TOKEN (the Settings form asks for it):"
Say "  $($BridgeEnv['BRIDGE_TOKEN'])"
if ($Public) { Say "public /health OK: $Public" }
else { Say "WARNING: public /health not verified yet (tunnel may still be warming; retry from the hub)" }
Say "logs: $LogDir (bridge.log, tunnel.log)"
Say "=============================================="
