//! 15-10 AC-1: `/api/instruments` carries each synced symbol's exchange and kind from its Redis meta
//! hash, facet counts that equal an independent recount, and every member of a synced set appears
//! under its broker. Requires REDIS_TEST_URL; without it the case returns early.
use hub_core::config::Config;
use hub_core::sources::Endpoints;
use hub_core::AppState;
use redis::AsyncCommands;
use std::collections::BTreeMap;

fn redis_url() -> Option<String> {
    let base = std::env::var("REDIS_TEST_URL").ok().filter(|s| !s.is_empty())?;
    let db = (std::process::id() as u32 % 15) + 1;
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

async fn spawn(state: AppState) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { hub_core::serve(listener, state).await.unwrap() });
    port
}

#[tokio::test]
async fn instruments_carry_exchange_kind_and_exact_facets() {
    let Some(url) = redis_url() else {
        return;
    };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    let mut conn = layer.conn.clone();

    // Two synced DNSE symbols: one with a meta hash (HSX, stock), one without any meta.
    let with_meta = "ZZFACETA";
    let no_meta = "ZZFACETB";
    let _: Result<i64, _> = conn.sadd("symbols:dnse", with_meta).await;
    let _: Result<i64, _> = conn.sadd("symbols:dnse", no_meta).await;
    let _: Result<(), _> = redis::cmd("HSET")
        .arg(format!("symbols:meta:dnse:{with_meta}"))
        .arg("exchange")
        .arg("HSX")
        .arg("kind")
        .arg("stock")
        .query_async(&mut conn)
        .await;
    let _: Result<i64, _> = conn.del(format!("symbols:meta:dnse:{no_meta}")).await;
    // 15-17: the relation is stored; drop any copy another run left so this request builds it.
    let _: Result<i64, _> = conn.del("symbols:relation").await;

    let mut cfg = Config::from_lookup(|_| None).unwrap();
    cfg.http_port = 8775;
    cfg.redis_url = Some(url.clone());
    let state = AppState::build_with_biquote(cfg, endpoints(), None, Some(layer));
    let port = spawn(state).await;
    let body: serde_json::Value = reqwest::get(format!("http://127.0.0.1:{port}/api/instruments"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let list = body["instruments"].as_array().expect("instruments array");

    // AC-1.1: exact arrays for the meta symbol; the no-meta symbol carries no exchange field at all.
    let a = list.iter().find(|i| i["key"] == with_meta).expect("meta symbol listed");
    assert_eq!(a["exchanges"], serde_json::json!(["HSX"]), "{a}");
    assert_eq!(a["kinds"], serde_json::json!(["stock"]), "{a}");
    let b = list.iter().find(|i| i["key"] == no_meta).expect("no-meta symbol listed");
    assert!(b.get("exchanges").is_none(), "no-meta symbol must not invent an exchange: {b}");

    // AC-1.2: facet counts equal an independent recount from the same list (exact equality).
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    let mut exchanges: BTreeMap<String, usize> = BTreeMap::new();
    let mut brokers: BTreeMap<String, usize> = BTreeMap::new();
    for i in list {
        *groups.entry(i["group"].as_str().unwrap().to_string()).or_insert(0) += 1;
        for e in i.get("exchanges").and_then(|v| v.as_array()).into_iter().flatten() {
            *exchanges.entry(e.as_str().unwrap().to_string()).or_insert(0) += 1;
        }
        for k in i["brokers"].as_object().unwrap().keys() {
            *brokers.entry(k.clone()).or_insert(0) += 1;
        }
    }
    let facets = &body["facets"];
    assert_eq!(facets["groups"], serde_json::to_value(&groups).unwrap());
    assert_eq!(facets["exchanges"], serde_json::to_value(&exchanges).unwrap());
    assert_eq!(facets["brokers"], serde_json::to_value(&brokers).unwrap());

    // AC-1.3 (must-not-break): every member of the synced DNSE set appears under the dnse broker, once.
    let members: i64 = redis::cmd("SCARD").arg("symbols:dnse").query_async(&mut conn).await.unwrap();
    let under_dnse = list
        .iter()
        .filter(|i| i["brokers"].get("dnse").is_some())
        .count() as i64;
    assert_eq!(under_dnse, members, "every dnse member must be listed under the dnse broker");

    // Cleanup: leave the shared test database as found.
    let _: Result<i64, _> = conn.srem("symbols:dnse", with_meta).await;
    let _: Result<i64, _> = conn.srem("symbols:dnse", no_meta).await;
    let _: Result<i64, _> = conn.del(format!("symbols:meta:dnse:{with_meta}")).await;
}
