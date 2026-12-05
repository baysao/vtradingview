//! 15-17 AC-7: the search bar's broker-to-symbol relation is stored once in `symbols:relation`
//! and served with one GET; a missing key is built once; an empty rebuild keeps the stored key.
//! Requires REDIS_TEST_URL; without it the case returns early. One test fn: the steps share keys.
use hub_core::config::Config;
use hub_core::sources::Endpoints;
use hub_core::AppState;
use redis::AsyncCommands;

fn redis_url() -> Option<String> {
    let base = std::env::var("REDIS_TEST_URL").ok().filter(|s| !s.is_empty())?;
    let db = (std::process::id() % 15) + 1;
    Some(format!("{base}/{db}"))
}

fn endpoints() -> Endpoints {
    Endpoints {
        binance_rest: "http://127.0.0.1:9".into(),
        bybit_rest: "http://127.0.0.1:9".into(),
        deriv_ws: "ws://127.0.0.1:9".into(),
        binance_ws: "ws://127.0.0.1:9".into(),
        bybit_ws: "ws://127.0.0.1:9/ws/".into(),
        ..Endpoints::default()
    }
}

async fn smembers_calls(conn: &mut redis::aio::ConnectionManager) -> u64 {
    let info: String = redis::cmd("INFO").arg("commandstats").query_async(conn).await.unwrap();
    info.lines()
        .find(|l| l.starts_with("cmdstat_smembers:"))
        .and_then(|l| l.split("calls=").nth(1))
        .and_then(|r| r.split(',').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

async fn body(port: u16) -> (u16, String) {
    let r = reqwest::get(format!("http://127.0.0.1:{port}/api/instruments")).await.unwrap();
    (r.status().as_u16(), r.text().await.unwrap())
}

#[tokio::test]
async fn relation_is_stored_once_and_served_with_one_get() {
    let Some(url) = redis_url() else { return };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url).await.expect("connect");
    let mut conn = layer.conn.clone();
    for k in ["symbols:dnse", "symbols:fireant", "symbols:bybit", hub_core::market::relation::KEY] {
        let _: Result<i64, _> = conn.del(k).await;
    }
    let _: i64 = conn.sadd("symbols:dnse", &["ZZRA", "ZZRB"]).await.unwrap();
    let _: i64 = conn.sadd("symbols:fireant", &["ZZRA", "ZZRC"]).await.unwrap();

    let mut cfg = Config::from_lookup(|_| None).unwrap();
    cfg.redis_url = Some(url);
    let state = AppState::build_with_biquote(cfg, endpoints(), None, Some(layer.clone()));
    let catalog = state.catalog.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { hub_core::serve(listener, state).await.unwrap() });

    // Missing key: built once, stored, served.
    let (s, first) = body(port).await;
    assert_eq!(s, 200);
    let stored: Option<String> = conn.get(hub_core::market::relation::KEY).await.unwrap();
    assert_eq!(stored.as_deref(), Some(first.as_str()), "the stored body is the served body, byte for byte");
    let v: serde_json::Value = serde_json::from_str(&first).unwrap();
    let keys: Vec<&str> = v["instruments"].as_array().unwrap().iter().filter_map(|i| i["key"].as_str()).collect();
    for k in ["ZZRA", "ZZRB", "ZZRC"] {
        assert!(keys.contains(&k), "{k} missing from the relation");
    }
    let zzra = v["instruments"].as_array().unwrap().iter().find(|i| i["key"] == "ZZRA").unwrap();
    assert!(zzra["brokers"]["dnse"].is_array() && zzra["brokers"]["fireant"].is_array(), "{zzra}");

    // Served from the key: no SMEMBERS on the request path.
    let before = smembers_calls(&mut conn).await;
    let (_, second) = body(port).await;
    let after = smembers_calls(&mut conn).await;
    assert_eq!(second, first);
    assert_eq!(after, before, "a request must not rebuild the relation");

    // A rebuild with every synced set empty keeps the stored key.
    for k in ["symbols:dnse", "symbols:fireant", "symbols:bybit"] {
        let _: i64 = conn.del(k).await.unwrap();
    }
    assert!(!hub_core::market::relation::rebuild(&layer, &catalog).await);
    let kept: Option<String> = conn.get(hub_core::market::relation::KEY).await.unwrap();
    assert_eq!(kept.as_deref(), Some(first.as_str()));

    // A rebuild with symbols writes the new relation.
    let _: i64 = conn.sadd("symbols:dnse", "ZZRD").await.unwrap();
    assert!(hub_core::market::relation::rebuild(&layer, &catalog).await);
    let (_, third) = body(port).await;
    assert!(third.contains("ZZRD") && !third.contains("ZZRB"));
}
