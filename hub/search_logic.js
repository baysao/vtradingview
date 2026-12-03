// Search bar logic (15-10): ranked matching, filter chips, facet counts. Pure functions over the
// /api/instruments rows, so the same code runs in the page and in scripts/verify_search_logic.mjs.
// Each row: { key, name, group, exchanges?: string[], brokers: { [broker]: variants[] } }.
(function (root) {
  "use strict";

  // Score: 0 exact key, 1 key prefix, 2 a name word starts with the query, 3 any other match.
  function score(row, q) {
    const key = row.key.toUpperCase();
    if (key === q) return 0;
    if (key.startsWith(q)) return 1;
    const words = row.name.toUpperCase().split(/[\s()/-]+/).filter(Boolean);
    if (words.some((w) => w.startsWith(q))) return 2;
    return 3;
  }

  // Every query word must appear in the key or the name (substring). Ranking uses the whole query.
  function rank(rows, query) {
    const q = (query || "").trim().toUpperCase();
    const words = q.split(/\s+/).filter(Boolean);
    const matched = words.length
      ? rows.filter((r) => words.every((w) => r.key.toUpperCase().includes(w) || r.name.toUpperCase().includes(w)))
      : rows.slice();
    return matched
      .map((r) => ({ r, s: words.length ? score(r, q) : 3 }))
      .sort((a, b) => a.s - b.s || (a.r.key < b.r.key ? -1 : a.r.key > b.r.key ? 1 : 0))
      .map((x) => x.r);
  }

  // AND across the three filter types; OR inside one type. An empty type filters nothing.
  function applyFilters(rows, f) {
    const groups = new Set(f.groups || []);
    const exchanges = new Set(f.exchanges || []);
    const brokers = new Set(f.brokers || []);
    return rows.filter((r) => {
      if (groups.size && !groups.has(r.group)) return false;
      if (exchanges.size && !(r.exchanges || []).some((e) => exchanges.has(e))) return false;
      if (brokers.size && !Object.keys(r.brokers).some((b) => brokers.has(b))) return false;
      return true;
    });
  }

  // Instrument counts per group, exchange and broker for the rows given (an instrument counts once
  // under each of its exchanges and each of its brokers).
  function facetCounts(rows) {
    const out = { groups: {}, exchanges: {}, brokers: {} };
    for (const r of rows) {
      out.groups[r.group] = (out.groups[r.group] || 0) + 1;
      for (const e of r.exchanges || []) out.exchanges[e] = (out.exchanges[e] || 0) + 1;
      for (const b of Object.keys(r.brokers)) out.brokers[b] = (out.brokers[b] || 0) + 1;
    }
    return out;
  }

  const api = { rank, applyFilters, facetCounts, score };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  root.SearchLogic = api;
})(typeof window !== "undefined" ? window : globalThis);
