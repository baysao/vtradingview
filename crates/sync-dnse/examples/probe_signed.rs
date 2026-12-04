//! Signed end-to-end probe: fetch FPT M1 bars using sync-dnse's own build_request and
//! the credentials in .env. Verifies the REST credentials exactly as production runs.
//! Run with HTTPS_PROXY/HTTP_PROXY cleared (dead local proxy breaks all reqwest traffic).

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    let raw = std::env::var("SYNC_DNSE_ACCOUNTS").expect("SYNC_DNSE_ACCOUNTS missing");
    let accounts = sync_dnse::config::parse_accounts(&raw).expect("bad SYNC_DNSE_ACCOUNTS");
    let account = accounts.first().expect("no accounts");

    let to = chrono::Utc::now().timestamp();
    // Today's VN close is 15:00 ICT = 08:00 UTC; ask for the last trading hour instead of
    // the last wall-clock hour (which after close is all empty and returns nextTime).
    let close = to - (to % 86400) + 8 * 3600;
    let from = close - 3600;
    let to = close.min(to);
    let http = reqwest::Client::new();

    match sync_dnse::client::fetch_ohlc(&http, account, "FPT", "M1", "STOCK", from, to).await {
        Ok(bars) => {
            println!("SUCCESS: {} bars", bars.len());
            for b in bars.iter().take(2) {
                println!("  ts={} o={} h={} l={} c={} v={}", b.ts, b.o, b.h, b.l, b.c, b.v);
            }
            if let Some(last) = bars.last() {
                println!("  last ts={}", last.ts);
            }
        }
        Err(e) => println!("FETCH ERROR: {e}"),
    }

    // Raw signed call: status + body untouched, to see what DNSE actually returns for
    // the same window (parse_ohlc may be dropping rows the API did send).
    let date = sync_dnse::client::http_date(chrono::Utc::now());
    let nonce = sync_dnse::signing::new_nonce().unwrap();
    if let Some(built) = sync_dnse::client::build_request(
        account, "FPT", "M1", "STOCK", (from, to), &date, &nonce,
    ) {
        let mut req = http.get(&built.url);
        for (name, value) in &built.headers {
            req = req.header(*name, value);
        }
        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                let short: String = body.chars().take(400).collect();
                println!("RAW status {status} body: {short}");
            }
            Err(e) => println!("RAW TRANSPORT ERROR: {e}"),
        }
    }
}
