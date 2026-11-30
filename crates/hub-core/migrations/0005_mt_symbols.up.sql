-- The MT5 symbol-name map (12-02): broker_slug + symbol → canonical instrument, from
-- metatraderVPS/metatrader-broker-symbols (data/symbols.csv; the scheduler refreshes daily).
-- The bars cache keys on the canonical instrument, so ActivTrades GOLD and Afterprime
-- XAUUSD share one ring. `symbol` and `broker_slug` repeat freely: the lookup is
-- (broker_slug, symbol) → canonical. A full replace per refresh keeps it simple —
-- the table is derived data, always rebuildable from the CSV.
CREATE TABLE mt_symbols (
  broker_slug text NOT NULL,
  symbol text NOT NULL,
  canonical text NOT NULL,
  digits integer,
  contract_size real,
  refreshed_at timestamptz NOT NULL,
  PRIMARY KEY (broker_slug, symbol)
);
CREATE INDEX mt_symbols_canonical ON mt_symbols (canonical);
