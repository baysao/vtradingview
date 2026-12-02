//! The Deriv socket pool (15-08 Task 1). Ported from the hub's `sources/deriv.rs` `RpcPool`:
//! sockets are reused, `req_id` matches the reply, a socket that answered is returned to the pool
//! (at most `max` kept), and a failed round trip retries once on a fresh socket.
//! Opening a socket costs about 1.5 s, so reuse matters more than the request itself.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const DERIV_URL: &str = "wss://api.derivws.com/trading/v1/options/ws/public";

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct RpcPool {
    url: String,
    max: usize,
    idle: Mutex<Vec<Ws>>,
    next_id: AtomicU64,
}

impl RpcPool {
    /// `max` is SYNC_DERIV_POOL: the most sockets kept open. Zero is refused by config, not here.
    pub fn new(url: String, max: usize) -> RpcPool {
        RpcPool { url, max, idle: Mutex::new(Vec::new()), next_id: AtomicU64::new(1) }
    }

    pub fn idle_count(&self) -> usize {
        self.idle.lock().map(|v| v.len()).unwrap_or(0)
    }

    /// Sends one request and returns the reply whose `req_id` matches (or has none).
    pub async fn request(&self, mut req: Value) -> Result<Value, String> {
        let rid = self.next_id.fetch_add(1, Ordering::Relaxed);
        req["req_id"] = json!(rid);
        let text = req.to_string();
        let mut pooled = self.idle.lock().map(|mut v| v.pop()).unwrap_or(None);
        let mut last_err = String::from("Deriv request failed");
        for _attempt in 0..2 {
            let mut ws = match pooled.take() {
                Some(ws) => ws,
                None => match tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(&self.url)).await {
                    Ok(Ok((ws, _))) => ws,
                    Ok(Err(e)) => {
                        last_err = e.to_string();
                        continue;
                    }
                    Err(_) => {
                        last_err = "timed out during opening handshake".into();
                        continue;
                    }
                },
            };
            match round_trip(&mut ws, &text, rid).await {
                Ok(reply) => {
                    if let Ok(mut idle) = self.idle.lock() {
                        if idle.len() < self.max {
                            idle.push(ws);
                        }
                    }
                    return Ok(reply);
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }
}

async fn round_trip(ws: &mut Ws, text: &str, rid: u64) -> Result<Value, String> {
    ws.send(Message::Text(text.to_string().into())).await.map_err(|e| e.to_string())?;
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(20), ws.next())
            .await
            .map_err(|_| "timed out".to_string())?
            .ok_or_else(|| "connection closed".to_string())?
            .map_err(|e| e.to_string())?;
        let Message::Text(t) = msg else { continue };
        let r: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
        match r.get("req_id") {
            None | Some(Value::Null) => return Ok(r),
            Some(v) if v.as_u64() == Some(rid) => return Ok(r),
            Some(_) => continue,
        }
    }
}
