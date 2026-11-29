// The panel's whole script. No framework, no build step: the window loads ui/index.html directly
// (tauri.conf.json's frontendDist), so this file is the shipped artifact.
//
// The one boundary rule here: every privileged action is an `invoke` the ACL gates. This script
// never builds a command string, never writes a secret to storage, and drops the revoke code as
// soon as the operator has had one chance to copy it.
//
// `window.__TAURI_INTERNALS__` is present even with withGlobalTauri: false (crates/desktop/src/
// init.js:5 records the same fact): the flag controls only the friendly namespace, and the
// capability is what actually gates a call.
//
// Served outside the app (a plain http server, which is how the design gates measure this page,
// DEBT-016's rule) there is no internals object. The panel then says so in one line and disables
// its controls instead of throwing a console error into the render measurement.
const hasApp = typeof window.__TAURI_INTERNALS__ === "object" && window.__TAURI_INTERNALS__ !== null;

const invoke = (cmd, args) => {
  if (!hasApp) {
    return Promise.reject({
      cause: "This page is open outside the app, so no command can run.",
      next_action: "Start BridgeManager; the panel is served by the app itself.",
    });
  }
  return window.__TAURI_INTERNALS__.invoke(cmd, args);
};

// Frontend faults never reach Rustrak's panic integration, so uncaught errors and rejections
// report through report_event. A rejected invoke is NOT re-reported: the Rust side already
// captured it at the CommandError boundary, and a CommandError always carries both fields.
function reportFrontend(kind, message, stack) {
  invoke("report_event", {
    kind,
    message: String(message ?? ""),
    stack: stack ? String(stack) : null,
  }).catch(() => {});
}
window.addEventListener("error", (ev) => {
  if (!ev.message && !ev.error) return; // a resource failed to load, not a script fault
  reportFrontend("error", ev.message, ev.error && ev.error.stack);
});
window.addEventListener("unhandledrejection", (ev) => {
  const r = ev.reason;
  if (r && r.cause !== undefined && r.next_action !== undefined) return;
  reportFrontend("promise", r && r.cause ? r.cause : String(r), r && r.stack);
});

// Theme: the hub's two presets, chosen by `?theme=light` (the panel defaults to graphite, the hub's
// own default). A query parameter rather than localStorage so the design gates can measure both
// themes against the same served file — a gate that cannot reach the light theme cannot clear it.
{
  const wanted = new URLSearchParams(location.search).get("theme");
  if (wanted === "light" || wanted === "dark") {
    document.documentElement.dataset.theme = wanted;
  }
}

// How often the panel may re-check on its own. A local panel, not a monitor: slower than 15 s.
const REFRESH_MS = 15000;

const $ = (id) => document.getElementById(id);

function setState(el, text, cls) {
  el.textContent = text;
  el.classList.remove("ok", "bad", "unknown");
  if (cls) el.classList.add(cls);
}

/** Renders a failure as cause plus next action, both verbatim (CUJ 7). */
function showError(el, err) {
  el.replaceChildren();
  const cause = document.createElement("span");
  cause.className = "bad";
  cause.textContent = err && err.cause ? err.cause : String(err);
  el.appendChild(cause);
  if (err && err.next_action) {
    const next = document.createElement("span");
    next.className = "next";
    next.textContent = err.next_action;
    el.appendChild(next);
  }
}

function showLine(el, text) {
  el.replaceChildren();
  const span = document.createElement("span");
  span.textContent = text;
  el.appendChild(span);
}

/** Runs one privileged call with the busy state every button needs (R-26: no dead controls). */
async function withBusy(button, fn) {
  const label = button.textContent;
  button.disabled = true;
  button.textContent = "Working…";
  try {
    return await fn();
  } finally {
    button.disabled = false;
    button.textContent = label;
  }
}

// ---------------------------------------------------------------- status

let lastStatusAt = 0;

let lastEdgeOk = null;

let lastTunnelError = null;

// The tunnel URL the copy button hands to the clipboard; null until the bridge reports one.
let tunnelUrlForCopy = null;

// The last painted status response, verbatim: the bug report sends exactly what the operator was
// looking at, not what the backend would re-measure now.
let lastStatusForReport = null;

// The tunnel card mirrors the bridge's own state file (AC-5): url, respawns and last_error
// verbatim. A failed announce is a visible state and one toast per NEW cause — never a silent
// log line and never a toast per poll.
function paintTunnel(s) {
  tunnelUrlForCopy = s.tunnel_url || null;
  const url = $("st-tunnel-url");
  const detail = $("st-tunnel-detail");
  if (s.tunnel_url) {
    url.textContent = s.tunnel_url;
    url.classList.remove("unknown", "bad");
    if (s.tunnel_last_error) {
      setState(detail, `last announce refused: ${s.tunnel_last_error}`, "bad");
    } else {
      setState(detail, `announced; ${s.tunnel_respawns ?? 0} restart(s)`, "ok");
    }
  } else {
    setState(url, "not started yet", "unknown");
    setState(detail, s.tunnel_detail || "tunnel not started yet", "unknown");
  }
  // R-26 (no dead controls): the copy gesture is only alive once a URL exists to copy.
  $("tunnel-copy").disabled = !tunnelUrlForCopy;
  if (hasApp && s.tunnel_last_error && lastTunnelError !== s.tunnel_last_error) {
    invoke("notify", {
      title: "Bridge announce refused",
      body: s.tunnel_last_error,
    }).catch(() => {});
  }
  lastTunnelError = s.tunnel_last_error ?? null;
}

function applyStatus(s) {
  lastStatusForReport = JSON.stringify(s);
  setState(
    $("st-local"),
    s.local_detail,
    s.local_ok ? "ok" : "bad",
  );
  // The task line carries its own name and state ("VTVBridge: running"); unknown is not "stopped".
  setState($("st-bridge-task"), s.bridge_task, s.bridge_task.includes("running") ? "ok"
    : s.bridge_task.includes("unknown") ? "unknown" : "bad");
  paintTunnel(s);
  setState($("st-edge"), s.edge_detail, s.edge_ok ? "ok" : "unknown");
  // The 15 s poller must not spam toasts: notify only on the edge transition itself, never on a
  // steady state. The first reading establishes the baseline and stays quiet.
  if (hasApp && lastEdgeOk !== null && lastEdgeOk !== s.edge_ok) {
    invoke("notify", {
      title: s.edge_ok ? "Bridge is back online" : "Bridge went offline",
      body: s.edge_detail,
    }).catch(() => {});
  }
  lastEdgeOk = s.edge_ok;
  lastStatusAt = Date.now();
  const secs = Math.max(0, Math.round(s.elapsed_ms / 100) / 10);
  $("status-when").textContent = `checked ${new Date().toLocaleTimeString()} in ${secs}s`;
}

async function refreshStatus(button) {
  const run = async () => {
    try {
      const s = await invoke("status", { bridgePort: null });
      applyStatus(s);
      showLine($("status-result"), "");
    } catch (e) {
      showError($("status-result"), e);
    }
  };
  if (button) return withBusy(button, run);
  return run();
}

// ---------------------------------------------------------------- app updates (09-04)

let updateReady = null; // the UpdateView once a check found one; null = up to date / unknown

async function checkUpdate(button, quiet) {
  const run = async () => {
    const host = $("update-result");
    try {
      const upd = await invoke("check_update", {});
      if (!upd) {
        updateReady = null;
        $("update-install").hidden = true;
        paintUpdateState("up to date", "ok");
        if (!quiet) showLine(host, "");
      } else {
        updateReady = upd;
        $("update-install").hidden = false;
        paintUpdateState(`${upd.version} available`, "unknown");
        showLine(host, upd.notes || `Version ${upd.version} is ready to install.`);
        // One toast per discovery: the launch check runs once and the button is a gesture, so no
        // poller can repeat this.
        invoke("notify", {
          title: "BridgeManager update",
          body: `Version ${upd.version} is available.`,
        }).catch(() => {});
      }
    } catch (e) {
      // The quiet path (launch) stays silent: no secrets yet, no network, or a draft release are
      // all normal states for a fresh install, and a toast per launch trains the operator to
      // dismiss them. An operator press reports verbatim.
      if (!quiet) showError(host, e);
    }
  };
  if (button) return withBusy(button, run);
  return run();
}

async function installUpdate(button) {
  await withBusy(button, async () => {
    const host = $("update-result");
    try {
      paintUpdateState("downloading and installing…", "unknown");
      await invoke("install_update", {});
      // Success normally never reaches this line: the relaunch replaces the process.
      paintUpdateState("restarting…", "unknown");
    } catch (e) {
      paintUpdateState(
        updateReady ? `${updateReady.version} available` : "not checked yet",
        updateReady ? "unknown" : undefined,
      );
      showError(host, e);
    }
  });
}

function paintUpdateState(text, cls) {
  setState($("upd-state"), text, cls);
}

// ---------------------------------------------------------------- pair

function openPair() {
  $("pair-dialog-result").replaceChildren();
  const dlg = $("pair-dialog");
  if (typeof dlg.showModal === "function") dlg.showModal();
  $("f-code").focus();
}

async function submitPair(event) {
  event.preventDefault();
  const button = $("pair-submit");
  const result = $("pair-dialog-result");
  await withBusy(button, async () => {
    try {
      const view = await invoke("pair", {
        hubUrl: $("f-hub").value,
        label: $("f-label").value,
        bridgeUrl: $("f-bridge").value,
        token: $("f-token").value,
        code: $("f-code").value,
      });
      $("pair-dialog").close();
      setState($("pair-state"), `${view.label} — ${view.symbol_count} symbols`, "ok");
      // The revoke code gets exactly one screen. Copy is a gesture; nothing is stored.
      const box = document.createElement("div");
      box.className = "secret";
      const code = document.createElement("code");
      code.textContent = view.revoke_code;
      const copy = document.createElement("button");
      copy.type = "button";
      copy.textContent = "Copy";
      copy.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(view.revoke_code);
          copy.textContent = "Copied";
        } catch {
          copy.textContent = "Select and copy";
        }
      });
      const note = document.createElement("span");
      note.className = "note";
      note.textContent = "Revoke code — shown once. Keep it: it is the only way to unregister from here.";
      box.append(code, copy, note);
      const host = $("pair-result");
      host.replaceChildren(box);
      // Clear the credential fields from the DOM: a form left filled is a secret left lying about.
      $("f-token").value = "";
      $("f-code").value = "";
      refreshStatus(null);
    } catch (e) {
      showError(result, e);
    }
  });
}

// ---------------------------------------------------------------- control

async function control(button) {
  const svc = button.dataset.svc;
  const act = button.dataset.act;
  await withBusy(button, async () => {
    try {
      const line = await invoke("control", { svc, action: act });
      showLine($("control-result"), line);
      // The state the panel shows is now stale: re-read rather than assume.
      await refreshStatus(null);
    } catch (e) {
      showError($("control-result"), e);
    }
  });
}

// ---------------------------------------------------------------- install

// The install polls its own progress: the webview has no event bus (AC-2 forbids core:event:*), so
// the backend cannot push and this loop pulls. One timer, cleared on every exit path.
let progressTimer = null;

function paintProgress(p) {
  const box = $("install-progress");
  if (!p || !p.total) return;
  box.hidden = false;
  const pct = Math.round((Math.min(p.index, p.total) / p.total) * 100);
  $("prog-fill").style.width = `${pct}%`;
  $("install-progress").querySelector(".bar").setAttribute("aria-valuenow", String(p.index));
  const label = p.index > 0 ? `${p.index} of ${p.total}: ${p.label}` : p.label;
  // Only touch the DOM when the text changed: a per-poll rewrite would make aria-live chatter.
  if ($("prog-label").textContent !== label) $("prog-label").textContent = label;
  if ($("prog-detail").textContent !== (p.detail || "")) $("prog-detail").textContent = p.detail || "";
}

function stopProgressPolling() {
  if (progressTimer !== null) {
    clearInterval(progressTimer);
    progressTimer = null;
  }
}

function startProgressPolling() {
  stopProgressPolling();
  const tick = async () => {
    try {
      const p = await invoke("install_progress", {});
      paintProgress(p);
      if (p && p.done) stopProgressPolling();
    } catch {
      // The app is closing or the invoke was refused; stop rather than spin against a dead router.
      stopProgressPolling();
    }
  };
  tick();
  progressTimer = setInterval(tick, 400);
}

async function install(button) {
  await withBusy(button, async () => {
    const host = $("install-result");
    $("install-progress").hidden = false;
    paintProgress({ index: 0, total: 9, label: "starting", detail: "preparing", done: false });
    startProgressPolling();
    try {
      const out = await invoke("install", {
        deployRoot: null,
        mcpToken: $("mcp-token").value || null,
        mcpUrl: $("mcp-url").value || null,
      });
      $("mcp-token").value = "";
      const list = document.createElement("ul");
      list.style.margin = "6px 0 0";
      list.style.paddingLeft = "18px";
      for (const step of out.steps) {
        const li = document.createElement("li");
        const outcome = typeof step.outcome === "string" ? step.outcome : Object.keys(step.outcome)[0];
        li.textContent = `${step.name}: ${outcome}`;
        if (step.outcome && step.outcome.Skipped) {
          li.className = "unknown";
          li.textContent = `${step.name}: skipped — ${step.outcome.Skipped}`;
        }
        // A measurement, not a failure: the endpoint answered, and the status is the proof.
        if (step.outcome && step.outcome.Observed) {
          li.className = "ok";
          li.textContent = `${step.name}: ${step.outcome.Observed}`;
        }
        list.appendChild(li);
      }
      host.replaceChildren(list);
      // The install can outlast the operator's attention: the toast is how a finished run finds
      // them again. Fire-and-forget — the panel already carries the full outcome.
      invoke("notify", {
        title: "Bridge install finished",
        body: "Bridge and cloudflared are installed; the bridge runs its own tunnel.",
      }).catch(() => {});
      await refreshStatus(null);
    } catch (e) {
      showError(host, e);
      invoke("notify", {
        title: "Bridge install failed",
        body: e && e.cause ? e.cause : String(e),
      }).catch(() => {});
    } finally {
      // Read the final snapshot before stopping, so a fast run does not leave the bar at 0.
      try {
        paintProgress(await invoke("install_progress", {}));
      } catch { /* the error path already told the operator what happened */ }
      stopProgressPolling();
    }
  });
}

// The MCP address and token are checked AUTOMATICALLY: 1.2 s after the last keystroke in either
// field, and once on load. No button — the dots on the two labels are the whole control. One
// command, two verdicts (the ACL stays one entry wide): the address probe carries no credential, the
// token probe carries it, so a stale token can never masquerade as a wrong port.
const MCP_CHECK_DEBOUNCE_MS = 1200;
let mcpCheckTimer = null;

function paintMcpProbe(id, state, words) {
  const dot = $(id);
  dot.classList.remove("ok", "bad");
  if (state) dot.classList.add(state);
  const label = `${id === "probe-url" ? "address" : "token"}: ${words}`;
  dot.setAttribute("aria-label", label);
  dot.setAttribute("title", label);
}

async function runMcpCheck() {
  const host = $("mcp-result");
  try {
    const out = await invoke("check_mcp", {
      mcpUrl: $("mcp-url").value || null,
      mcpToken: $("mcp-token").value || null,
    });
    paintMcpProbe("probe-url", out.url_ok ? "ok" : "bad", out.url_ok ? "reachable" : "not reachable");
    paintMcpProbe(
      "probe-token",
      out.token_ok === null ? null : out.token_ok ? "ok" : "bad",
      out.token_ok === null ? "not checked" : out.token_ok ? "valid" : "refused",
    );
    setState(host, out.token_detail, out.token_ok === false ? "bad" : out.token_ok ? "ok" : "unknown");
  } catch {
    // Preview mode or a refusing router: dots stay neutral, the fields stay editable.
    paintMcpProbe("probe-url", null, "not checked");
    paintMcpProbe("probe-token", null, "not checked");
  }
}

function scheduleMcpCheck() {
  clearTimeout(mcpCheckTimer);
  mcpCheckTimer = setTimeout(runMcpCheck, MCP_CHECK_DEBOUNCE_MS);
}

// ---------------------------------------------------------------- revoke

function openRevoke() {
  const dlg = $("revoke-dialog");
  if (typeof dlg.showModal === "function") dlg.showModal();
}

async function confirmRevoke() {
  $("revoke-dialog").close();
  const button = $("revoke-run");
  await withBusy(button, async () => {
    try {
      const line = await invoke("revoke", { hubUrl: null });
      setState($("pair-state"), "not paired", "unknown");
      $("pair-result").replaceChildren();
      showLine($("revoke-result"), line);
    } catch (e) {
      showError($("revoke-result"), e);
    }
  });
}

// ---------------------------------------------------------------- bug report

async function sendBugReport(button) {
  await withBusy(button, async () => {
    const host = $("bugreport-result");
    try {
      const ref = await invoke("bug_report", {
        description: $("bugreport-text").value || null,
        statusJson: lastStatusForReport,
      });
      showLine(host, ref);
      $("bugreport-text").value = "";
    } catch (e) {
      showError(host, e);
    }
  });
}

// ---------------------------------------------------------------- wiring

$("pair-open").addEventListener("click", openPair);
$("pair-form").addEventListener("submit", submitPair);
$("pair-cancel").addEventListener("click", () => $("pair-dialog").close());
$("status-refresh").addEventListener("click", (e) => refreshStatus(e.currentTarget));
// The tunnel URL's copy affordance: the same gesture the revoke code uses, because a
// trycloudflare.com URL is unreadable by hand (the copy-button guide rule).
$("tunnel-copy").addEventListener("click", async () => {
  const btn = $("tunnel-copy");
  if (!tunnelUrlForCopy) return;
  try {
    await navigator.clipboard.writeText(tunnelUrlForCopy);
    btn.textContent = "Copied";
    setTimeout(() => { btn.textContent = "Copy"; }, 1500);
  } catch {
    btn.textContent = "Copy failed";
    setTimeout(() => { btn.textContent = "Copy"; }, 1500);
  }
});
for (const b of document.querySelectorAll("button[data-svc]")) {
  b.addEventListener("click", () => control(b));
}
$("install-run").addEventListener("click", (e) => install(e.currentTarget));
for (const id of ["mcp-url", "mcp-token"]) {
  $(id).addEventListener("input", scheduleMcpCheck);
}
// The startup restore replaces the load-time check: what the last install left behind is probed
// SERVER-SIDE with the file's own token (the token never re-enters the DOM), and only a host
// with nothing to restore falls back to the empty-field check.
if (hasApp) {
  invoke("installed_config", {})
    .then((cfg) => {
      if (!cfg.installed) {
        runMcpCheck();
        return;
      }
      if (cfg.mcp_url) $("mcp-url").value = cfg.mcp_url;
      paintMcpProbe(
        "probe-url",
        cfg.url_ok ? "ok" : "bad",
        cfg.url_ok ? "reachable" : "not reachable",
      );
      paintMcpProbe(
        "probe-token",
        cfg.token_ok === null ? null : cfg.token_ok ? "ok" : "bad",
        cfg.token_ok === null ? "not checked" : cfg.token_ok ? "valid" : "refused",
      );
      setState(
        $("mcp-result"),
        cfg.token_detail,
        cfg.token_ok === false ? "bad" : cfg.token_ok ? "ok" : "unknown",
      );
      if (cfg.mcp_token_present) {
        $("mcp-token").placeholder = "already installed — leave empty to keep";
      }
      if (cfg.bridge_id) {
        setState(
          $("pair-state"),
          `paired as ${cfg.bridge_id}${cfg.hub_origin ? " — " + cfg.hub_origin : ""}`,
          "ok",
        );
      }
    })
    .catch(() => runMcpCheck());
}
// The running binary's version over the static build-time line: an app updated in place must not
// show the previous release's number.
if (hasApp) {
  invoke("app_version", {})
    .then((v) => { $("upd-current").textContent = v; })
    .catch(() => {});
}
$("update-check").addEventListener("click", (e) => checkUpdate(e.currentTarget, false));
$("update-install").addEventListener("click", (e) => installUpdate(e.currentTarget));
$("bugreport-send").addEventListener("click", (e) => sendBugReport(e.currentTarget));
$("revoke-run").addEventListener("click", openRevoke);
$("revoke-confirm").addEventListener("click", confirmRevoke);
$("revoke-cancel").addEventListener("click", () => $("revoke-dialog").close());

// The panel's own timer: never faster than REFRESH_MS, and it yields while a dialog is open so a
// re-render cannot fight the operator's typing. The same tick re-peeks the pending pairing code,
// so a warm replay lands even when the focus event never fires.
setInterval(() => {
  if (document.querySelector("dialog[open]")) return;
  if (Date.now() - lastStatusAt < REFRESH_MS) return;
  refreshStatus(null);
}, REFRESH_MS);

// One check at load, so the panel is never a wall of "not checked yet". Outside the app there is
// nothing to check: the panel says why, in one line, and leaves the controls live but honest (each
// one names the same cause when pressed).
if (!hasApp) {
  const note = document.createElement("p");
  note.className = "note";
  note.textContent =
    "Preview mode: this page is open outside BridgeManager, so no command can run. Start the app to use it.";
  $("status-when").replaceWith(note);
} else {
  refreshStatus(null);
  // The template checks 5 s after launch and stays quiet on failure; the button reports.
  setTimeout(() => checkUpdate(null, true), 5000);
}
