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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;
    use tokio::net::TcpListener;

    /// A local WebSocket server that answers each request with its `req_id` and counts the sockets
    /// it accepts. Plain `ws://`, so no TLS in the test.
    async fn spawn_server() -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let accepted = Arc::new(AtomicUsize::new(0));
        let count = accepted.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else { return };
                    while let Some(Ok(msg)) = ws.next().await {
                        let Message::Text(t) = msg else { continue };
                        let req: Value = serde_json::from_str(&t).unwrap();
                        let reply = json!({"req_id": req["req_id"], "echo": req["ticks_history"]});
                        if ws.send(Message::Text(reply.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        (format!("ws://{addr}"), accepted)
    }

    /// 15-08 AC-4: the sync serves its cycle one request at a time, so N requests reuse one socket.
    #[tokio::test]
    async fn sequential_requests_reuse_one_socket() {
        let (url, accepted) = spawn_server().await;
        let pool = RpcPool::new(url, 2);
        for i in 0..5 {
            let sym = format!("S{i}");
            let r = pool.request(json!({"ticks_history": sym})).await.unwrap();
            assert_eq!(r["echo"], sym, "the reply matches the request");
        }
        assert_eq!(accepted.load(Ordering::SeqCst), 1, "five requests, one socket");
        assert_eq!(pool.idle_count(), 1);
    }
}
