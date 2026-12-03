// 15-10 AC-2: exact assertions over the search bar's pure logic (hub/search_logic.js).
// Run: node scripts/verify_search_logic.mjs   (exit 0 = every case passed)
import { createRequire } from "node:module";
import assert from "node:assert/strict";

const require = createRequire(import.meta.url);
const L = require("../hub/search_logic.js");

const row = (key, name, group, exchanges, brokers) => ({ key, name, group, exchanges, brokers });

// AC-2.1: exact key first, then key prefix, then name word prefix, then other matches; ties by key.
const rank = [
  row("XABC", "Xray Yankee", "stock", [], { dnse: [] }),
  row("ABCD", "Alpha Delta", "stock", [], { dnse: [] }),
  row("ABC", "Alpha Bravo Charlie", "stock", [], { dnse: [] }),
  row("ZZZ", "ABC Holdings", "stock", [], { dnse: [] }),
];
assert.deepEqual(
  L.rank(rank, "ABC").map((r) => r.key),
  ["ABC", "ABCD", "ZZZ", "XABC"],
  "exact, then key prefix, then name word prefix, then substring",
);

// Multi-word query: every word must match key or name.
assert.deepEqual(
  L.rank(rank, "ABC HOLD").map((r) => r.key),
  ["ZZZ"],
  "every query word must match",
);

// AC-2.2: AND across types, OR within one type.
const f = [
  row("HPG", "Hoa Phat", "stock", ["HSX"], { fireant: [], dnse: [] }),
  row("VNM", "Vinamilk", "stock", ["HSX"], { dnse: [] }),
  row("ACB", "Asia Commercial", "stock", ["HNX"], { fireant: [] }),
  row("BTCUSDT", "Bitcoin", "crypto", [], { binance: [] }),
];
assert.deepEqual(
  L.applyFilters(f, { groups: ["stock"], exchanges: ["HSX"] }).map((r) => r.key),
  ["HPG", "VNM"],
  "group AND exchange",
);
assert.deepEqual(
  L.applyFilters(f, { brokers: ["fireant", "binance"] }).map((r) => r.key),
  ["HPG", "ACB", "BTCUSDT"],
  "brokers OR within the type",
);
assert.deepEqual(
  L.applyFilters(f, { groups: ["stock"], brokers: ["fireant"], exchanges: ["HNX"] }).map((r) => r.key),
  ["ACB"],
  "three types combined",
);
assert.equal(L.applyFilters(f, {}).length, f.length, "no filter keeps every row");

// Facet counts recomputed from the rows (exact).
assert.deepEqual(L.facetCounts(f), {
  groups: { stock: 3, crypto: 1 },
  exchanges: { HSX: 2, HNX: 1 },
  brokers: { fireant: 2, dnse: 2, binance: 1 },
});

// AC-2.3: the count line's N is the full ranked, filtered length, not the 150-row slice.
const big = [];
for (let i = 0; i < 400; i++) big.push(row(`SYM${String(i).padStart(3, "0")}`, `Name ${i}`, "stock", ["HSX"], { dnse: [] }));
const matched = L.applyFilters(L.rank(big, "SYM"), { exchanges: ["HSX"] });
assert.equal(matched.length, 400, "N is the full length");
assert.equal(matched.slice(0, 150).length, 150, "display slice is 150");
assert.equal(matched[0].key, "SYM000", "rank keeps key order among equal scores");

console.log("verify_search_logic: 6 groups of exact assertions passed");
