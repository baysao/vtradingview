// Shared by every chart page: same feed, same lag meter, so the comparison is fair.
// Inside the VTradingView wrapper (?embed=1) the shell owns symbol, broker, timeframe, layout, theme and the status bar;
// the page shows only its chart and its own drawing tools.
window.LabEmbedded = new URLSearchParams(location.search).get("embed") === "1" && window.parent !== window;
if (LabEmbedded) {
  document.documentElement.classList.add("embed");
  const st = document.createElement("style");
  st.textContent = [
    "html.embed #top { display: none !important }",                 // Vela / KLineChart title bars
    "html.embed #top + #chart { top: 0 !important; bottom: 0 !important }",
    "html.embed #title, html.embed #sym, html.embed #tfs, html.embed #tfs + .sep, html.embed #auto { display: none !important }", // Lightweight: shell owns these
    "html.embed body { background: var(--bg) !important; color: var(--text) !important; font-family: var(--font) !important }",
    "html.embed #bar { background: var(--panel) !important; border-bottom: 1px solid var(--line) !important; padding: 4px 8px !important }",
    "html.embed #bar button, html.embed #bar select { background: var(--bg) !important; color: var(--text) !important; border: 1px solid var(--line) !important; border-radius: 3px }",
    "html.embed #bar button.on { border-color: var(--accent) !important; color: var(--accent) !important }",
    "html.embed #bar .sep { background: var(--line) !important }",
    "html.embed #bar input[type=checkbox] { accent-color: var(--accent) }",
  ].join(" ");
  document.head.appendChild(st);
}
window.LabFeed = (() => {
  // Leave a 20 px bar at the bottom for the status strip, so it never covers the chart (standalone pages only).
  const chartBox = document.getElementById("chart");
  if (chartBox && !LabEmbedded) chartBox.style.bottom = "20px";
  // The live feed is /ws on the page's own origin (one port; wss: when the page is https:).
  const wsUrl = () => { const u = new URL("/ws", location.href); u.protocol = u.protocol === "https:" ? "wss:" : "ws:"; return u.href; };
  const stats = { updates: 0, delays: [], exch: [], srcLag: [], lastAt: 0, firstBarAt: 0, errors: [], status: "" };
  window.labStats = stats;

  // keepLastGood (15-12): one shared series per symbol and timeframe, across sources. Each full load
  // merges into it: a bar of the source just asked replaces the same time, every other time keeps what
  // any source delivered earlier. A switch shows that series at once and the page keeps it for next time.
  const barsCache = new Map();
  const sharedWinner = new Map(); // key -> the source asked last; its bars win a shared time
  const tfSecs = { M1: 60, M5: 300, M15: 900, M30: 1800, H1: 3600, H4: 14400, D1: 86400 };
  const mergeBars = (older, newer, newerWins = true) => {
    const m = new Map();
    for (const b of older) m.set(b.time, b);
    for (const b of newer) if (newerWins || !m.has(b.time)) m.set(b.time, b);
    return [...m.values()].sort((a, b) => a.time - b.time);
  };
  // Bounded: at most 60 keys, each at most the newest 10,000 bars; the key written least recently goes first.
  const storeSeries = (key, arr) => {
    barsCache.delete(key);
    barsCache.set(key, arr.length > 10000 ? arr.slice(-10000) : arr);
    if (barsCache.size > 60) barsCache.delete(barsCache.keys().next().value);
  };
  // Served from memory only while the newest bar is recent (two bar periods). An old copy would hide a
  // gap as if it were current: Vela's gap fill asks for the missing candles and must get them.
  const fresh = (key, tf) => {
    const arr = barsCache.get(key);
    return !!arr && arr.length > 0 && (Date.now() / 1000 - arr[arr.length - 1].time) < 2 * (tfSecs[tf] || 60);
  };
  // Share one source's bars into the series before the chart reads it. The source asked last wins shared times.
  const shareBars = (symbol, tf, src, bars) => {
    const key = `${symbol}|${tf}`;
    sharedWinner.set(key, src);
    storeSeries(key, mergeBars(barsCache.get(key) || [], bars, true));
  };
  // One source's bars, as the server returns them. Throws on a bad answer; never merged.
  async function sourceBars(symbol, tf, toMs, limit = 1000, source) {
    source = source || window.LabURLSource || window.srcOf(symbol) || "binance";
    // A bridge symbol's bars come through its bridge (07-03): source=mt5 alone stays the
    // D-009 Off feed, the `bridge` id is what routes the query to the owner's bridge.
    const entry = (window.LabSymbols || []).find((x) => x.ticker === symbol);
    const bridge = entry && entry.source === "mt5" && entry.bridge ? `&bridge=${encodeURIComponent(entry.bridge)}` : "";
    const u = `/api/bars?symbol=${encodeURIComponent(symbol)}&tf=${tf}&limit=${limit}&source=${source}${bridge}` + (toMs ? `&to=${Math.floor(toMs)}` : "");
    const r = await fetch(u);
    const j = await r.json();
    if (!Array.isArray(j)) throw new Error(j.error || "history failed");
    return j;
  }
  async function history(symbol, tf, toMs, limit = 1000, source) {
    source = source || window.LabURLSource || window.srcOf(symbol) || "binance";
    const key = `${symbol}|${tf}`;
    const say = (extra) => { if (window.LabEmbedded) setTimeout(() => window.parent.postMessage({ evt: "loaded", symbol, tf, ...extra }, location.origin), 120); };
    const refresh = async () => {
      const j = await sourceBars(symbol, tf, toMs, limit, source);
      // A background answer from a source that is no longer the one asked last must not overwrite its bars.
      if (!toMs && j.length) storeSeries(key, mergeBars(barsCache.get(key) || [], j, (sharedWinner.get(key) || source) === source));
      return j;
    };
    // A combination loaded before is answered from the shared series at once; a fresh copy is
    // fetched behind it and merged in for the next switch.
    if (!toMs && fresh(key, tf)) {
      const hit = barsCache.get(key);
      refresh().catch(() => {});
      say({ bars: hit.length, cached: true });
      return hit.slice(-limit);
    }
    try {
      const j = await refresh();
      const out = toMs ? j : (barsCache.get(key) || j).slice(-limit);
      say({ bars: out.length });  // VTradingView lifts its "Loading" cover only after the new ticker's candles arrived
      return out; // time in epoch seconds
    } catch (e) { say({ error: String(e.message || e) }); throw e; }
  }

  // Live candle updates. onBar(bar) gets {time(sec),open,high,low,close,volume}.
  //
  // A hosted deploy restarts the server, so a closed socket is normal and must not cost the
  // visitor a page reload: reconnect with exponential backoff (1 s, 2 s, 4 s ... capped at 30 s)
  // and reset the backoff after 60 s of healthy bars, so a restart costs one short pause
  // (DEBT-003). The stop() this returns cancels a pending retry, so switching symbol on a dead
  // feed never leaves a second socket fighting the new one.
  function live(symbol, tf, onBar, source) {
    source = source || window.LabURLSource || window.srcOf(symbol) || "binance";
    let ws = null;
    let stopped = false;
    let attempt = 0;      // retries since the last healthy minute
    let retryTimer = null;
    let healthyTimer = null;
    const stopHealthy = () => { if (healthyTimer) { clearTimeout(healthyTimer); healthyTimer = null; } };

    function open() {
      ws = new WebSocket(wsUrl());
      ws.onopen = () => {
        // The optional bridge field (07-03, D-032a): present only for bridge symbols, so a
        // subscribe without it keeps the Binance fallback exactly as today.
        const entry = (window.LabSymbols || []).find((x) => x.ticker === symbol);
        const msg = { source, symbol, tf };
        if (entry && entry.source === "mt5" && entry.bridge) msg.bridge = entry.bridge;
        ws.send(JSON.stringify(msg));
      };
      ws.onmessage = (e) => {
        const m = JSON.parse(e.data);
        if (m.type === "error") { stats.errors.push(m.msg); hud(`Feed error: ${m.msg}`); return; }
        if (m.type === "status") { stats.status = m.msg; return; }
        if (m.lag_ms != null) { stats.srcLag.push(m.lag_ms); if (stats.srcLag.length > 500) stats.srcLag.shift(); }
        if (m.type !== "bar") return;
        stats.status = "";  // data flows again: drop any old reconnect message
        // A minute of bars proves the socket is real and the server is back: the next drop
        // starts its backoff from 1 s again.
        if (!healthyTimer) healthyTimer = setTimeout(() => { attempt = 0; healthyTimer = null; }, 60000);
        const now = Date.now();
        stats.updates++; stats.lastAt = now;
        if (!stats.firstBarAt) stats.firstBarAt = now;
        stats.delays.push(now - m.sent);
        if (m.trade_ms) stats.exch.push(now - m.trade_ms);
        if (stats.delays.length > 500) { stats.delays.shift(); stats.exch.shift(); }
        onBar(m.bar);
      };
      ws.onerror = () => hud("Feed offline: start server.py");
      ws.onclose = () => {
        if (stopped) return;   // the page switched symbol: this close is ours, not the server's
        stopHealthy();
        const wait = Math.min(1000 * 2 ** attempt, 30000);
        attempt += 1;
        // stats.status is what the 1 s status strip renders, so the countdown survives the
        // refresh line that overwrites a one-off hud() call. It is cleared by the first bar.
        stats.status = `feed offline, retrying in ${Math.round(wait / 1000)}s`;
        hud(`Feed offline, retrying in ${Math.round(wait / 1000)}s`);
        retryTimer = setTimeout(() => { retryTimer = null; open(); }, wait);
      };
    }

    open();
    return () => {
      stopped = true;
      stopHealthy();
      if (retryTimer) { clearTimeout(retryTimer); retryTimer = null; }
      if (ws) { try { ws.close(); } catch (_) {} }
    };
  }

  const med = (a) => { if (!a.length) return 0; const s = [...a].sort((x, y) => x - y); return s[Math.floor(s.length / 2)]; };
  let el, lastHud = "";
  function hud(text) {
    // Embedded: post only when the text changed. Each hub status write repaints and re-commits the whole page.
    if (LabEmbedded) { if (text && text !== lastHud) { lastHud = text; window.parent.postMessage({ evt: "hud", text }, location.origin); } return; }
    if (!el) {
      el = document.createElement("div");
      el.id = "lab-hud";
      // One-line status strip in its own 20 px bar under the chart (the chart is shrunk to make room).
      el.style.cssText = "position:fixed;left:0;right:0;bottom:0;height:20px;box-sizing:border-box;z-index:99999;font:11px/19px Consolas,monospace;background:#0b1117;color:#7d8c99;padding:0 10px;border-top:1px solid #26333f;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;pointer-events:none";
      document.body.appendChild(el);
    }
    if (text) el.textContent = text;
  }
  let lastCount = 0;
  setInterval(() => {
    const ups = stats.updates - lastCount; lastCount = stats.updates;
    const age = stats.lastAt ? Date.now() - stats.lastAt : -1;
    hud(`updates/s ${ups}   |   last update ${age < 0 ? "-" : age + " ms ago"}   |   source->server ${stats.srcLag.length ? Math.round(med(stats.srcLag)) + " ms" : "-"}   |   server->screen ${Math.round(med(stats.delays))} ms` + (stats.status ? `   |   ${stats.status}` : ""));
  }, 5000);  // every 5 s: a 1 s status repaint cost about 5% of a core in the chart frame

  return { history, sourceBars, share: shareBars, live, stats };
})();

// Markets available without a login (Binance public feed). Forex and broker gold arrive with MT5.
// The list comes from the server: every forex pair and commodity at your MT5 broker (when logged in),
// plus crypto from Binance. Loaded synchronously so every page can build its menus at once.
window.LabSymbols = (() => {
  try {
    const x = new XMLHttpRequest(); x.open("GET", "/api/symbols", false); x.send();
    const j = JSON.parse(x.responseText); window.LabMT5Status = j.mt5; window.LabARMStatus = j.arm; window.LabWsPort = j.ws_port;
    if (j.arm !== "ok" && j.arm !== "off") console.warn("Remote MT5 unavailable:", j.arm);
    if (j.mt5 !== "ok" && j.mt5 !== "off") console.warn("Local MT5 unavailable:", j.mt5);
    const symbols = j.symbols || [];
    // The merged bridge entries (07-03) carry the MT5 terminal's own fields — `name`, not
    // `ticker` — so the pickers that key on .ticker would never show them. Normalize once:
    // ticker = name, and group the path for the optgroup pickers.
    symbols.forEach((s) => {
      if (s.source === "mt5" && !s.ticker) { s.ticker = s.name; s.group = "mt5-bridge"; }
      if (s.source === "biquote" && !s.ticker) { s.ticker = s.name; s.group = (s.type || "stock").toLowerCase(); }
      if (s.source === "dnse" && !s.ticker) { s.ticker = s.name; s.group = "stock"; }
    });
    return symbols;
  } catch (e) {
    return [{ ticker: "BTCUSD", name: "Bitcoin", source: "binance", group: "crypto" }];
  }
})();
// 12-03: the sync XHR above fails in some contexts (headless browsers, cold servers:
// status 0), leaving the one-entry fallback — srcOf then mis-routes every non-binance
// symbol to binance and the chart blanks. Load the list asynchronously and refresh in
// place (same array, so every closure that captured LabSymbols sees the update).
window.LabSymbolsReady = window.LabSymbols.length > 1 ? Promise.resolve() : fetch("/api/symbols").then((r) => r.json()).then((j) => {
    window.LabMT5Status = j.mt5; window.LabARMStatus = j.arm; window.LabWsPort = j.ws_port;
    const symbols = j.symbols || [];
    symbols.forEach((s) => {
      if (s.source === "mt5" && !s.ticker) { s.ticker = s.name; s.group = "mt5-bridge"; }
      if (s.source === "biquote" && !s.ticker) { s.ticker = s.name; s.group = (s.type || "stock").toLowerCase(); }
      if (s.source === "dnse" && !s.ticker) { s.ticker = s.name; s.group = "stock"; }
    });
    window.LabSymbols.length = 0;
    window.LabSymbols.push(...symbols);
  }).catch(() => {});
// No guess: an unknown ticker has no source until the list is in. Callers decide (chart: binance; order flow: refuse).
window.srcOf = (t) => { const s = LabSymbols.find((x) => x.ticker === t); return s ? s.source : null; };
window.LabDefaultSymbol = (LabSymbols.find((s) => s.ticker === "RMT_XAUUSD") || LabSymbols.find((s) => s.ticker === "frxXAUUSD") || LabSymbols.find((s) => /^XAUUSD/.test(s.ticker) && s.source === "mt5") || LabSymbols.find((s) => s.ticker === "BTCUSD")).ticker;

// VTradingView: the shell opens a page as hub-frame with ?symbol=&tf=&embed=1, sends {cmd:"set"} to switch,
// and the page reports user changes back with LabNotify (only when embedded).
window.LabParams = new URLSearchParams(location.search);
// 12-03: an explicit ?source= pins the feed for this page (the URL's intent beats
// srcOf's ticker lookup — that list may still be loading or lack the symbol).
window.LabURLSource = LabParams.get("source") || "";
// 12-03: a URL symbol with an explicit source= is honored without the symbol list
// (the list may still be loading; the hub normalizes and serves what it has).
if (LabParams.get("symbol") && (LabParams.get("source") || LabSymbols.some((s) => s.ticker === LabParams.get("symbol"))))
  window.LabDefaultSymbol = LabParams.get("symbol");
window.LabDefaultTF = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"].includes(LabParams.get("tf")) ? LabParams.get("tf") : "M1";
window.LabNotify = (symbol, tf) => { if (LabEmbedded) window.parent.postMessage({ evt: "market", symbol, tf }, location.origin); };
// keepLastGood (15-12): a switch never blanks the chart. The target's bars are requested first; the
// feed (LabURLSource) and the chart move only when they arrive non-empty. Otherwise the bars on
// screen stay and a note names the source that has no data.
let switchSeq = 0; // a newer switch makes every older answer stale
window.keepLastGood = async (d) => {
  const my = ++switchSeq;
  const prevSym = window.LabDefaultSymbol, prevTf = window.LabDefaultTF;
  const prevSrc = window.LabURLSource || window.srcOf(prevSym) || "";
  const sym = d.symbol, tf = d.tf || prevTf;
  // A message without a source keeps the current one for the same symbol; for a new symbol it takes the list's source.
  const src = d.source || (sym === prevSym ? prevSrc : (window.srcOf(sym) || prevSrc));
  if (sym === prevSym && tf === prevTf && src === prevSrc) return;
  try {
    const bars = await LabFeed.sourceBars(sym, tf, undefined, 1000, src);  // this source's own answer, not the shared series
    if (my !== switchSeq) return;  // a newer switch has started: this answer is stale
    if (!bars.length) throw new Error("no bars");
    LabFeed.share(sym, tf, src, bars);  // the new bars join the shared series before the chart reads it
    window.LabURLSource = src;
    // Vela ignores a setMarket for the symbol and timeframe it already shows, so a source-only
    // change (same symbol, same timeframe) is forced through a timeframe flip and back (owner choice, 15-12).
    if (sym === prevSym && tf === prevTf) labChart.setMarket(sym, tf === "M1" ? "M5" : "M1");
    labChart.setMarket(sym, tf);
  } catch (err) {
    if (my !== switchSeq) return;
    window.LabURLSource = prevSrc;  // a commit that did not finish leaves the feed on what the chart shows
    if (window.LabEmbedded) {
      // The hub clears its cover only on a loaded event for the pending symbol, and follows the chart's symbol through market.
      window.parent.postMessage({ evt: "loaded", symbol: sym, tf, bars: labChart.barCount() }, location.origin);
      // Always tell the shell what the chart shows again, including the source: a failed source-only switch must not leave the hub on the source that failed.
      window.parent.postMessage({ evt: "market", symbol: prevSym, tf: prevTf, source: prevSrc }, location.origin);
      window.parent.postMessage({ evt: "note", symbol: sym, source: src, text: `${src} has no data for ${sym}; showing ${prevSrc}` }, location.origin);
    }
  }
};
window.addEventListener("message", (e) => {
  if (e.origin !== location.origin || !e.data || !window.labChart) return;
  if (e.data.cmd === "set" && labChart.setMarket) window.keepLastGood(e.data);
  if (e.data.cmd === "layout" && labChart.setLayout) labChart.setLayout(e.data.layout);
  if (e.data.cmd === "pine:add") {
    const reply = (r) => window.parent.postMessage({ evt: "pine", key: e.data.key, ...r }, location.origin);
    if (!labChart.addPine) reply({ ok: false, error: "Pine indicators run on Vela for now (the other engines get them in step 4)." });
    else labChart.addPine(e.data.source, e.data.inputs, e.data.props).then(reply);
  }
  if (e.data.cmd === "pine:remove" && labChart.removePine) labChart.removePine(e.data.id);
  // Indicators dialog: Vela natives catalog / add, and the live list of what is on the chart.
  const answer = (r) => window.parent.postMessage({ evt: "reply", rid: e.data.rid, ...r }, location.origin);
  if (e.data.cmd === "native:list") { if (!labChart.natives) answer({ ok: false, list: [] }); else labChart.natives().then((list) => answer({ ok: true, list }), (err) => answer({ ok: false, list: [], error: String(err) })); }
  if (e.data.cmd === "native:add") answer(labChart.addNative ? labChart.addNative(e.data.type, e.data.inputs) : { ok: false, error: "Vela only" });
  if (e.data.cmd === "chart:list") answer({ ok: true, list: labChart.onChart ? labChart.onChart() : [] });
  if (e.data.cmd === "theme") { if (window.HubThemeApply) HubThemeApply(); if (labChart.applyTheme) labChart.applyTheme(); }
});

// Timeframe helpers shared by the pages.
window.LabTF = {
  list: ["M1", "M5", "M15", "M30", "H1", "H4", "D1"],
  sec: { M1: 60, M5: 300, M15: 900, M30: 1800, H1: 3600, H4: 14400, D1: 86400 },
  // Turn anything like "1", "60", "240", "1D", "1h", "15m" into our code.
  fromAny(v) {
    const s = String(v).trim();
    const m = s.match(/^(\d*)\s*([smhdwSMHDW]?)$/);
    if (!m) return "M1";
    const n = parseInt(m[1] || "1", 10), u = m[2].toLowerCase();
    const minutes = u === "h" ? n * 60 : u === "d" ? n * 1440 : u === "w" ? n * 10080 : u === "s" ? 1 : n;
    const map = { 1: "M1", 5: "M5", 15: "M15", 30: "M30", 60: "H1", 240: "H4", 1440: "D1" };
    return map[minutes] || "M1";
  },
};
