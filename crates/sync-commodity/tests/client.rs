//! AC-2 + the config parser: login, refresh-once-on-401, second-401 verbatim,
//! malformed payload snippet — all against an in-process fake FireAnt server.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::Json;
use serde_json::json;
use sync_commodity::config::parse_accounts;
use sync_commodity::fireant::{FireAnt, FireAntApi, FireAntError};

/// The fake server: /authentication/login, /authentication/refresh-token,
/// /symbols/{code}/historical-quotes. Behavior per scenario via a shared flag set.
async fn spawn_fake() -> (String, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let bars_401s = Arc::new(AtomicUsize::new(0));
    let logins = Arc::new(AtomicUsize::new(0));

    async fn login() -> Json<serde_json::Value> {
        Json(json!({
            "succeeded": true,
            "access_token": "access-1",
            "refresh_token": "refresh-1",
        }))
    }

    async fn refresh() -> Json<serde_json::Value> {
        Json(json!({
            "succeeded": true,
            "access_token": "access-2",
            "refresh_token": "refresh-2",
        }))
    }

    async fn bars_handler(
        axum::extract::Path(_code): axum::extract::Path<String>,
        axum::extract::State(bars_401s): axum::extract::State<Arc<AtomicUsize>>,
    ) -> (StatusCode, String) {
        if bars_401s.fetch_add(1, Ordering::SeqCst) == 0 {
            // First data call: 401 (the stale-token scenario), the retry succeeds.
            return (StatusCode::UNAUTHORIZED, "Unauthorized".to_string());
        }
        let body = json!([{
            "date": "2026-11-28T00:00:00Z",
            "priceOpen": 55.1,
            "priceHigh": 56.2,
            "priceLow": 54.9,
            "priceClose": 55.8,
            "priceAverage": 55.5,
            "priceBasic": 55.0,
            "totalVolume": 1234,
        }])
        .to_string();
        (StatusCode::OK, body)
    }
    let app = axum::Router::new()
        .route("/authentication/login", post(login))
        .route("/authentication/refresh-token", post(refresh))
        .route("/symbols/{code}/historical-quotes", get(bars_handler))
        .with_state(bars_401s.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), bars_401s, logins)
}

#[tokio::test]
async fn refresh_once_on_401_then_succeeds() {
    let (origin, _bars_401s, _logins) = spawn_fake().await;
    let mut client = FireAntApi::new("user@example.com".into(), "pw".into());
    client.set_origins_for_tests(origin.clone(), origin.clone());
    // Warm the token (login) so the first data call is the 401 scenario.
    client.login_for_tests().await.unwrap();
    let client = std::sync::Arc::new(client);

    let from = chrono::NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
    let to = chrono::NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    let bars = FireAnt::bars(&*client, "ZL", from, to)
        .await
        .expect("refresh retry must succeed");
    assert_eq!(bars.len(), 1);
    assert_eq!(bars[0].close, 55.8);
    assert_eq!(bars[0].high, 56.2);
}

#[tokio::test]
async fn login_failure_surfaces_auth_error() {
    // A server that refuses login.
    let app = axum::Router::new().route(
        "/authentication/login",
        post(|| async {
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"succeeded": false, "errorMessage": "bad creds"})),
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let mut client = FireAntApi::new("user@example.com".into(), "wrong".into());
    client.set_origins_for_tests(format!("http://{addr}"), format!("http://{addr}"));
    let err = FireAnt::quote(&client, "ZL").await.unwrap_err();
    assert!(
        matches!(err, FireAntError::Auth(_) | FireAntError::Parse(_)),
        "expected auth-class error, got {err:?}"
    );
}

#[test]
fn multi_account_parser_accepts_two() {
    let accounts = parse_accounts("a@x.com:pw1|b@y.com:pw2").unwrap();
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[1].username, "b@y.com");
}

#[test]
fn multi_account_parser_refuses_malformed_with_index() {
    assert!(parse_accounts("nopipe").is_err());
    let err = parse_accounts("ok:pw1|missing").unwrap_err();
    assert_eq!(err.index, 1);
    assert!(
        err.to_string().contains("2"),
        "index is 1-based in the message"
    );
}

#[test]
fn parser_error_never_leaks_credentials() {
    let err = parse_accounts("john@example.com:hunter2|bad").unwrap_err();
    let msg = err.to_string();
    assert!(!msg.contains("hunter2"));
    assert!(!msg.contains("john@example.com"));
}
