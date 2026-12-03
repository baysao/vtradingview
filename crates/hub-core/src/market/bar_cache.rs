//! The Redis bar store (15-18, D-053, D-054): one sorted set per timeframe and normalized symbol,
//! `bars:shared:{tf}:{symbol}`, one member per bar (`time,open,high,low,close,volume`), score =
//! bar open time. Every writer goes through one Lua merge script, so a bar is replaced by time and
//! never duplicated.
//!
//! - `bars:fresh:{tf}:{symbol}`: marker with EX = one timeframe. Present: the head is fresh and a
//!   chart load makes no origin call. Gone: the next load fetches only the bars since the newest
//!   stored bar (the forming bar is fetched again and replaced).
//! - `bars:span:{tf}:{symbol}`: HASH field `lo`, the oldest time of the contiguous run that ends at
//!   the head. A zoom-out page is served from the set only inside that run.
//! - The set and the span expire after 7 days without a read or write.
//!
//! Writers: the chart route (head refresh and zoom-out pages) and the live streams
//! (`RedisBars::record_shared`). Readers: the chart route, `RedisBars::read_shared`, MXV.

use crate::market::origin::{bars_since, MISS_LIMIT};
use hub_types::market::{Bar, Tf};
use redis::aio::ConnectionManager;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

pub const PREFIX: &str = "bars:shared";
/// Newest bars kept per key (15-18 A1).
pub const CAP: i64 = 20_000;
/// Idle life of a set and its span: 7 days.
pub const IDLE_SECS: i64 = 604_800;

/// The sorted set for one timeframe and normalized symbol.
pub fn key(tf: Tf, symbol: &str) -> String {
    format!("{PREFIX}:{}:{symbol}", tf.as_str())
}

/// The fresh marker.
pub fn fresh_key(tf: Tf, symbol: &str) -> String {
    format!("bars:fresh:{}:{symbol}", tf.as_str())
}

/// The span hash (`lo`).
pub fn span_key(tf: Tf, symbol: &str) -> String {
    format!("bars:span:{}:{symbol}", tf.as_str())
}

/// The marker's life in seconds: one timeframe.
pub fn ttl_secs(tf: Tf) -> u64 {
    tf.secs() as u64
}

/// One member: plain decimal text, shortest form that reads back to the same f64.
pub fn encode(b: &Bar) -> String {
    format!("{},{},{},{},{},{}", b.time, b.open, b.high, b.low, b.close, b.volume)
}

pub fn decode(s: &str) -> Option<Bar> {
    let mut it = s.split(',');
    let time = it.next()?.parse().ok()?;
    let mut f = || it.next().and_then(|x| x.parse::<f64>().ok());
    let (open, high, low, close, volume) = (f()?, f()?, f()?, f()?, f()?);
    Some(Bar { time, open, high, low, close, volume })
}

fn decode_all(raw: Vec<String>) -> Vec<Bar> {
    raw.iter().filter_map(|s| decode(s)).collect()
}

/// Sorted by time, one bar per time (the later one wins).
fn normalize(mut bars: Vec<Bar>) -> Vec<Bar> {
    bars.sort_by_key(|b| b.time);
    let mut out: Vec<Bar> = Vec::with_capacity(bars.len());
    for b in bars {
        match out.last_mut() {
            Some(last) if last.time == b.time => *last = b,
            _ => out.push(b),
        }
    }
    out
}

fn tail_of(bars: &[Bar], n: usize) -> Vec<Bar> {
    bars[bars.len().saturating_sub(n)..].to_vec()
}

/// How a merge treats the stored run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The origin's newest window: a window newer than everything stored replaces the set.
    Full,
    /// Bars from the newest stored time on: always contiguous.
    Since,
    /// A zoom-out page: merged only when its newest bar reaches the stored run (or the bar just
    /// before it).
    Page,
    /// Closed bars from a live stream: a jump past the head moves `lo` up.
    Stream,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Mode::Full => "full",
            Mode::Since => "since",
            Mode::Page => "page",
            Mode::Stream => "stream",
        }
    }
}

/// KEYS: set, span, fresh. ARGV: mode, tf secs, cap, idle secs, then score and member pairs in
/// time order. Returns 1 when merged, 0 when a page did not reach the stored run.
const MERGE_LUA: &str = r#"
local mode = ARGV[1]
local tfs = tonumber(ARGV[2])
local cap = tonumber(ARGV[3])
local idle = tonumber(ARGV[4])
local n = (#ARGV - 4) / 2
if n < 1 then return 0 end
local kind = redis.call('TYPE', KEYS[1])['ok']
if kind == 'list' then
  -- The ring the stopped syncs and hub 0.3.36 and older wrote under this name (D-054).
  redis.call('DEL', KEYS[1])
  kind = 'none'
end
if kind ~= 'zset' and kind ~= 'none' then
  return redis.error_reply('WRONGTYPE ' .. KEYS[1] .. ' holds a ' .. kind)
end
local first = tonumber(ARGV[5])
local last = tonumber(ARGV[5 + 2 * (n - 1)])
local top = nil
local head = redis.call('ZRANGE', KEYS[1], -1, -1, 'WITHSCORES')
if #head > 0 then top = tonumber(head[2]) end
local lo = nil
local raw = redis.call('HGET', KEYS[2], 'lo')
if raw then lo = tonumber(raw) end
if top ~= nil and lo == nil then
  lo = tonumber(redis.call('ZRANGE', KEYS[1], 0, 0, 'WITHSCORES')[2])
end
local newlo = lo
if top == nil then
  newlo = first
elseif mode == 'full' then
  if first > top then
    redis.call('DEL', KEYS[1])
    newlo = first
  end
elseif mode == 'page' then
  if last < lo - tfs then return 0 end
  if first < lo then newlo = first end
elseif mode == 'stream' then
  if first > top + tfs then newlo = first end
end
redis.call('ZREMRANGEBYSCORE', KEYS[1], first, last)
local i = 0
while i < n do
  local args = {}
  local j = i
  while j < n and j < i + 500 do
    args[#args + 1] = ARGV[5 + 2 * j]
    args[#args + 1] = ARGV[6 + 2 * j]
    j = j + 1
  end
  redis.call('ZADD', KEYS[1], unpack(args))
  i = j
end
local card = redis.call('ZCARD', KEYS[1])
if card > cap then
  redis.call('ZREMRANGEBYRANK', KEYS[1], 0, card - cap - 1)
  local oldest = tonumber(redis.call('ZRANGE', KEYS[1], 0, 0, 'WITHSCORES')[2])
  if newlo < oldest then newlo = oldest end
end
redis.call('HSET', KEYS[2], 'lo', string.format('%d', newlo))
redis.call('EXPIRE', KEYS[1], idle)
redis.call('EXPIRE', KEYS[2], idle)
if mode == 'full' or mode == 'since' then
  redis.call('SET', KEYS[3], '1', 'EX', tfs)
end
return 1
"#;

/// Merges bars into the set in one atomic script (plain EVAL: Redis caches the compiled script
/// by its hash, and the redis crate's Script type needs an extra dependency). `Ok(false)`: a page that did not reach the
/// stored run, nothing written. A legacy LIST under the name is deleted first (D-054); any other
/// type is an error (WRONGTYPE).
pub async fn merge(
    conn: &ConnectionManager,
    tf: Tf,
    symbol: &str,
    bars: &[Bar],
    mode: Mode,
    cap: i64,
) -> redis::RedisResult<bool> {
    let bars = normalize(bars.to_vec());
    if bars.is_empty() {
        return Ok(false);
    }
    let mut inv = redis::cmd("EVAL");
    inv.arg(MERGE_LUA)
        .arg(3)
        .arg(key(tf, symbol))
        .arg(span_key(tf, symbol))
        .arg(fresh_key(tf, symbol))
        .arg(mode.as_str())
        .arg(tf.secs())
        .arg(cap)
        .arg(IDLE_SECS);
    for b in &bars {
        inv.arg(b.time).arg(encode(b));
    }
    let mut c = conn.clone();
    let done: i64 = inv.query_async(&mut c).await?;
    Ok(done == 1)
}

/// The newest `n` bars, oldest first.
pub async fn tail(conn: &ConnectionManager, tf: Tf, symbol: &str, n: usize) -> redis::RedisResult<Vec<Bar>> {
    let mut c = conn.clone();
    let raw: Vec<String> = redis::cmd("ZRANGE")
        .arg(key(tf, symbol))
        .arg(-(n.max(1) as i64))
        .arg(-1)
        .query_async(&mut c)
        .await?;
    Ok(decode_all(raw))
}

/// The newest `n` bars at or before `to_s`, oldest first.
pub async fn before(
    conn: &ConnectionManager,
    tf: Tf,
    symbol: &str,
    to_s: i64,
    n: usize,
) -> redis::RedisResult<Vec<Bar>> {
    let mut c = conn.clone();
    let raw: Vec<String> = redis::cmd("ZRANGE")
        .arg(key(tf, symbol))
        .arg(to_s)
        .arg("-inf")
        .arg("BYSCORE")
        .arg("REV")
        .arg("LIMIT")
        .arg(0)
        .arg(n.max(1))
        .query_async(&mut c)
        .await?;
    let mut bars = decode_all(raw);
    bars.reverse();
    Ok(bars)
}

/// Whether a request was answered from Redis or needed the origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Hit,
    Miss,
}

type Locks = Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>;

/// The chart route's handle. Cheap to clone; concurrent refreshes of one key make one origin call.
#[derive(Clone)]
pub struct BarCache {
    conn: ConnectionManager,
    locks: Locks,
    cap: i64,
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn warn(e: impl std::fmt::Display) {
    tracing::warn!(target: "server", every = 30, "bar cache: {e}");
}

impl BarCache {
    pub fn new(conn: ConnectionManager) -> Self {
        Self::with_cap(conn, CAP)
    }

    /// The test constructor: a small cap makes the trim observable.
    pub fn with_cap(conn: ConnectionManager, cap: i64) -> Self {
        Self { conn, locks: Arc::new(Mutex::new(HashMap::new())), cap }
    }

    /// Stores bars as an origin head answer (sets the marker). Tests seed hits with it.
    pub async fn put(&self, tf: Tf, symbol: &str, bars: &[Bar]) -> Result<(), String> {
        merge(&self.conn, tf, symbol, bars, Mode::Full, self.cap)
            .await
            .map(|_| ())
            .map_err(|e| format!("bar cache write failed: {e}"))
    }

    async fn touch(&self, tf: Tf, symbol: &str) {
        let mut c = self.conn.clone();
        let r: redis::RedisResult<()> = redis::pipe()
            .cmd("EXPIRE").arg(key(tf, symbol)).arg(IDLE_SECS).ignore()
            .cmd("EXPIRE").arg(span_key(tf, symbol)).arg(IDLE_SECS).ignore()
            .query_async(&mut c)
            .await;
        if let Err(e) = r {
            warn(e);
        }
    }

    /// The newest `limit` bars when the marker is present and the set holds bars.
    async fn fresh_tail(&self, tf: Tf, symbol: &str, limit: usize) -> Option<Vec<Bar>> {
        let mut c = self.conn.clone();
        let fresh: bool = match redis::cmd("EXISTS").arg(fresh_key(tf, symbol)).query_async(&mut c).await {
            Ok(v) => v,
            Err(e) => {
                warn(e);
                return None;
            }
        };
        if !fresh {
            return None;
        }
        match tail(&self.conn, tf, symbol, limit).await {
            Ok(v) if !v.is_empty() => {
                self.touch(tf, symbol).await;
                Some(v)
            }
            Ok(_) => None,
            Err(e) => {
                warn(e);
                None
            }
        }
    }

    /// The page from the set when the stored run covers it: `limit` bars at or before `to_s`, the
    /// oldest of them inside the contiguous run.
    async fn covered(&self, tf: Tf, symbol: &str, to_s: i64, limit: usize) -> Option<Vec<Bar>> {
        let got = match before(&self.conn, tf, symbol, to_s, limit).await {
            Ok(v) => v,
            Err(e) => {
                warn(e);
                return None;
            }
        };
        if got.len() < limit {
            return None;
        }
        let mut c = self.conn.clone();
        let lo: Option<i64> = redis::cmd("HGET")
            .arg(span_key(tf, symbol))
            .arg("lo")
            .query_async(&mut c)
            .await
            .unwrap_or(None);
        match lo {
            Some(lo) if lo <= got[0].time => {
                self.touch(tf, symbol).await;
                Some(got)
            }
            _ => None,
        }
    }

    fn lock(&self, k: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.locks.lock().unwrap_or_else(|p| p.into_inner());
        map.entry(k.to_string()).or_default().clone()
    }

    fn release(&self, k: &str, lock: &Arc<tokio::sync::Mutex<()>>) {
        // The map and this call hold the only references: nobody else waits on this key.
        let mut map = self.locks.lock().unwrap_or_else(|p| p.into_inner());
        if Arc::strong_count(lock) == 2 {
            map.remove(k);
        }
    }

    /// The chart head. Marker present: the set answers. Otherwise, once per key at a time, the
    /// origin is asked for the bars since the newest stored bar (`Some(t)`), or for its full
    /// window (`None`) when nothing is stored or the gap is over 1,000 bars. A failed fetch
    /// returns the origin's error unchanged and writes nothing.
    pub async fn head<F, Fut>(&self, tf: Tf, symbol: &str, limit: usize, fetch: F) -> Result<(Vec<Bar>, Outcome), String>
    where
        F: FnOnce(Option<i64>) -> Fut,
        Fut: Future<Output = Result<Vec<Bar>, String>>,
    {
        if let Some(bars) = self.fresh_tail(tf, symbol, limit).await {
            return Ok((bars, Outcome::Hit));
        }
        let k = key(tf, symbol);
        let lock = self.lock(&k);
        let out = async {
            let _guard = lock.lock().await;
            if let Some(bars) = self.fresh_tail(tf, symbol, limit).await {
                return Ok((bars, Outcome::Hit));
            }
            let newest = match tail(&self.conn, tf, symbol, 1).await {
                Ok(v) => v.last().map(|b| b.time),
                Err(e) => {
                    warn(e);
                    None
                }
            };
            let since = newest.filter(|t| bars_since(now_s(), *t, tf) <= MISS_LIMIT as i64);
            let bars = normalize(fetch(since).await?);
            if bars.is_empty() {
                let held = tail(&self.conn, tf, symbol, limit).await.unwrap_or_default();
                return Ok((held, Outcome::Miss));
            }
            let mode = if since.is_some() { Mode::Since } else { Mode::Full };
            if let Err(e) = merge(&self.conn, tf, symbol, &bars, mode, self.cap).await {
                warn(e);
                return Ok((tail_of(&bars, limit), Outcome::Miss));
            }
            match tail(&self.conn, tf, symbol, limit).await {
                Ok(v) if !v.is_empty() => Ok((v, Outcome::Miss)),
                _ => Ok((tail_of(&bars, limit), Outcome::Miss)),
            }
        }
        .await;
        self.release(&k, &lock);
        out
    }

    /// A zoom-out page: `limit` bars at or before `to_s`. Served from the set inside the stored
    /// run; otherwise (when `can_fetch`) the origin page ending at `to_s` is fetched and merged
    /// when it reaches the run. Without `can_fetch` (biquote has no `to`) the set's bars answer.
    pub async fn page<F, Fut>(
        &self,
        tf: Tf,
        symbol: &str,
        to_s: i64,
        limit: usize,
        can_fetch: bool,
        fetch: F,
    ) -> Result<(Vec<Bar>, Outcome), String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<Bar>, String>>,
    {
        if let Some(bars) = self.covered(tf, symbol, to_s, limit).await {
            return Ok((bars, Outcome::Hit));
        }
        if !can_fetch {
            let held = before(&self.conn, tf, symbol, to_s, limit).await.unwrap_or_default();
            return Ok((held, Outcome::Hit));
        }
        let k = key(tf, symbol);
        let lock = self.lock(&k);
        let out = async {
            let _guard = lock.lock().await;
            if let Some(bars) = self.covered(tf, symbol, to_s, limit).await {
                return Ok((bars, Outcome::Hit));
            }
            let mut bars = normalize(fetch().await?);
            bars.retain(|b| b.time <= to_s);
            if bars.is_empty() {
                return Ok((Vec::new(), Outcome::Miss));
            }
            match merge(&self.conn, tf, symbol, &bars, Mode::Page, self.cap).await {
                Ok(true) => match before(&self.conn, tf, symbol, to_s, limit).await {
                    Ok(v) if !v.is_empty() => Ok((v, Outcome::Miss)),
                    _ => Ok((tail_of(&bars, limit), Outcome::Miss)),
                },
                Ok(false) => Ok((tail_of(&bars, limit), Outcome::Miss)),
                Err(e) => {
                    warn(e);
                    Ok((tail_of(&bars, limit), Outcome::Miss))
                }
            }
        }
        .await;
        self.release(&k, &lock);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_name_tf_then_symbol() {
        assert_eq!(key(Tf::M1, "FPT"), "bars:shared:M1:FPT");
        assert_eq!(fresh_key(Tf::D1, "XAUUSD"), "bars:fresh:D1:XAUUSD");
        assert_eq!(span_key(Tf::H1, "BTCUSD"), "bars:span:H1:BTCUSD");
    }

    #[test]
    fn marker_ttl_is_one_timeframe() {
        let want = [60, 300, 900, 1800, 3600, 14400, 86400];
        for (tf, secs) in Tf::ALL.iter().zip(want) {
            assert_eq!(ttl_secs(*tf), secs, "{}", tf.as_str());
        }
    }

    #[test]
    fn member_round_trips() {
        let b = Bar { time: 1_700_000_060, open: 3760.277, high: 0.1, low: 1e-8, close: 54117.86, volume: 28942.7 };
        assert_eq!(decode(&encode(&b)), Some(b));
        assert_eq!(decode("1,2,3"), None);
    }

    #[test]
    fn normalize_sorts_and_keeps_the_later_bar_per_time() {
        let b = |t: i64, c: f64| Bar { time: t, open: c, high: c, low: c, close: c, volume: 1.0 };
        let got = normalize(vec![b(120, 1.0), b(60, 1.0), b(120, 2.0)]);
        assert_eq!(got.iter().map(|x| (x.time, x.close)).collect::<Vec<_>>(), vec![(60, 1.0), (120, 2.0)]);
    }
}
