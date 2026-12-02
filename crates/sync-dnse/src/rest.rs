//! The `/price/ohlc` reply: parallel arrays `t`, `o`, `h`, `l`, `c`, `v` (15-03 Task 2, AC-3).

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub ts: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: f64,
}

/// Zips the arrays into bars, oldest first, deduplicated by ts. A reply whose arrays differ in
/// length is rejected whole, never partly used.
pub fn parse_ohlc(body: &Value) -> Result<Vec<Bar>, String> {
    let arr = |k: &str| {
        body.get(k)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("reply has no '{k}' array"))
    };
    let (t, o, h, l, c, v) = (arr("t")?, arr("o")?, arr("h")?, arr("l")?, arr("c")?, arr("v")?);
    let n = t.len();
    if [o, h, l, c, v].iter().any(|a| a.len() != n) {
        return Err("reply arrays differ in length".into());
    }
    let num = |a: &Vec<Value>, i: usize| {
        a[i].as_f64()
            .ok_or_else(|| format!("non-numeric value at {i}"))
    };
    let mut bars = Vec::with_capacity(n);
    for (i, ts_value) in t.iter().enumerate() {
        let ts = ts_value
            .as_i64()
            .ok_or_else(|| format!("non-integer ts at {i}"))?;
        bars.push(Bar {
            ts,
            o: num(o, i)?,
            h: num(h, i)?,
            l: num(l, i)?,
            c: num(c, i)?,
            v: num(v, i)?,
        });
    }
    bars.sort_by_key(|b| b.ts);
    bars.dedup_by_key(|b| b.ts);
    Ok(bars)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn zips_arrays_oldest_first_and_dedupes() {
        let body = json!({
            "t": [200, 100, 100],
            "o": [2.0, 1.0, 1.0], "h": [2.0, 1.0, 1.0], "l": [2.0, 1.0, 1.0],
            "c": [2.0, 1.0, 1.0], "v": [5.0, 3.0, 3.0]
        });
        let bars = parse_ohlc(&body).unwrap();
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].ts, 100);
        assert_eq!(bars[1].ts, 200);
    }

    #[test]
    fn length_mismatch_rejects_the_whole_reply() {
        let body = json!({
            "t": [1, 2], "o": [1.0], "h": [1.0, 1.0], "l": [1.0, 1.0],
            "c": [1.0, 1.0], "v": [1.0, 1.0]
        });
        assert!(parse_ohlc(&body).is_err());
    }
}
