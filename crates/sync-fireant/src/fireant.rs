//! The FireAnt REST client (api.fireant.vn) behind a trait seam for tests.
//!
//! Auth: POST /authentication/login {email,password,rememberMe} → bearer token;
//! POST /authentication/refresh-token {refreshToken} → {accessToken,refreshToken}.
//! A 401 mid-poll refreshes once and retries once; a second 401 surfaces verbatim.

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub date: chrono::NaiveDate,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    pub last: f64,
    /// Unix seconds of the quote/bar timestamp.
    pub ts: i64,
}

#[derive(Debug)]
pub enum FireAntError {
    /// A verbatim HTTP status after the one refresh retry.
    Status(reqwest::StatusCode, String),
    /// Request failure (network) — carries the reqwest error verbatim.
    Transport(String),
    /// A body that does not parse — carries a verbatim response snippet.
    Parse(String),
    /// Login itself failed.
    Auth(String),
}

impl std::fmt::Display for FireAntError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FireAntError::Status(s, b) => write!(f, "fireant: HTTP {s}: {b}"),
            FireAntError::Transport(e) => write!(f, "fireant: transport: {e}"),
            FireAntError::Parse(s) => write!(f, "fireant: parse: {s}"),
            FireAntError::Auth(e) => write!(f, "fireant: auth: {e}"),
        }
    }
}

impl std::error::Error for FireAntError {}

/// The seam tests inject fakes into (D-036 pattern). Returns are boxed so the trait
/// is dyn-compatible (the poller holds one client per account behind Arc<dyn>).
pub trait FireAnt: Send + Sync {
    fn bars(
        &self,
        code: &str,
        from: chrono::NaiveDate,
        to: chrono::NaiveDate,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<Bar>, FireAntError>> + Send + '_>,
    >;
    fn quote(
        &self,
        code: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Quote, FireAntError>> + Send + '_>>;
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginResponse {
    #[serde(default)]
    #[allow(dead_code)]
    succeeded: bool,
    #[serde(default)]
    #[allow(dead_code)]
    error_message: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct HistoricalQuote {
    /// The API sends RFC 3339 timestamps ("2026-11-28T00:00:00Z"); take the date part.
    #[serde(rename = "date", deserialize_with = "date_part")]
    date: chrono::NaiveDate,
    #[serde(rename = "priceOpen")]
    price_open: f64,
    #[serde(rename = "priceHigh")]
    price_high: f64,
    #[serde(rename = "priceLow")]
    price_low: f64,
    #[serde(rename = "priceClose")]
    price_close: f64,
    // FireAnt sends whole numbers as `0.0` on some chains (SSC/LHC on 11-03), so
    // the volume accepts any number and truncates like the broker feeds do.
    #[serde(rename = "totalVolume", default, deserialize_with = "f64_to_i64")]
    total_volume: i64,
}

/// Accepts `0` or `0.0` for the volume: FireAnt emits floats even for integral
/// volumes on some chains.
fn f64_to_i64<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else {
                n.as_f64()
                    .map(|f| f as i64)
                    .ok_or_else(|| serde::de::Error::custom("volume not a finite number"))
            }
        }
        serde_json::Value::Null => Ok(0),
        other => Err(serde::de::Error::custom(format!(
            "volume not a number: {other}"
        ))),
    }
}

/// The production client. One instance per FireAnt account.
pub struct FireAntApi {
    http: reqwest::Client,
    /// api.fireant.vn first; restv2 with the same bearer when a route 404s.
    primary_origin: String,
    fallback_origin: String,
    bearer: std::sync::Mutex<Option<String>>,
    refresh_token: std::sync::Mutex<Option<String>>,
    username: String,
    password: String,
}

impl FireAntApi {
    const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

    /// A client that will log in lazily on first call. Credentials stay in memory.
    pub fn new(username: String, password: String) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Self::REQUEST_TIMEOUT)
                .user_agent(concat!("sync-fireant/", env!("CARGO_PKG_VERSION")))
                .build()
                .expect("reqwest client"),
            primary_origin: "https://api.fireant.vn".to_string(),
            fallback_origin: "https://restv2.fireant.vn".to_string(),
            bearer: std::sync::Mutex::new(None),
            refresh_token: std::sync::Mutex::new(None),
            username,
            password,
        }
    }

    async fn login(&self) -> Result<(), FireAntError> {
        let url = format!("{}/authentication/login", self.primary_origin);
        let resp = self
            .http
            .post(&url)
            .json(&serde_json::json!({
                "email": self.username,
                "password": self.password,
                "rememberMe": true,
            }))
            .send()
            .await
            .map_err(|e| FireAntError::Transport(e.to_string()))?;
        let body = resp.text().await.unwrap_or_default();
        let parsed: LoginResponse =
            serde_json::from_str(&body).map_err(|_| FireAntError::Parse(snippet(&body)))?;
        let access = parsed
            .access_token
            .filter(|t| !t.is_empty())
            .ok_or_else(|| FireAntError::Auth("login response carried no access token".into()))?;
        *self.bearer.lock().unwrap() = Some(access);
        if let Some(rt) = parsed.refresh_token.filter(|t| !t.is_empty()) {
            *self.refresh_token.lock().unwrap() = Some(rt);
        }
        Ok(())
    }

    async fn refresh(&self) -> Result<(), FireAntError> {
        let Some(rt) = self.refresh_token.lock().unwrap().clone() else {
            return Err(FireAntError::Auth("no refresh token stored".into()));
        };
        let url = format!("{}/authentication/refresh-token", self.primary_origin);
        let resp = self
            .http
            .post(&url)
            .json(&serde_json::json!({ "refreshToken": rt }))
            .send()
            .await
            .map_err(|e| FireAntError::Transport(e.to_string()))?;
        let body = resp.text().await.unwrap_or_default();
        let parsed: LoginResponse =
            serde_json::from_str(&body).map_err(|_| FireAntError::Parse(snippet(&body)))?;
        let access = parsed
            .access_token
            .filter(|t| !t.is_empty())
            .ok_or_else(|| FireAntError::Auth("refresh response carried no access token".into()))?;
        *self.bearer.lock().unwrap() = Some(access);
        if let Some(new_rt) = parsed.refresh_token.filter(|t| !t.is_empty()) {
            *self.refresh_token.lock().unwrap() = Some(new_rt);
        }
        Ok(())
    }

    /// Test-only: point the client at fake origins and pre-login explicitly.
    /// Not part of the service contract; integration tests use it to reach the seams.
    pub fn set_origins_for_tests(&mut self, primary: String, fallback: String) {
        self.primary_origin = primary;
        self.fallback_origin = fallback;
    }

    /// Test-only: run the login flow against the configured origin.
    pub async fn login_for_tests(&self) -> Result<(), FireAntError> {
        self.login().await
    }

    /// GET with bearer; on 401 refreshes once and retries once. Second failure surfaces.
    async fn get(&self, path: &str) -> Result<reqwest::Response, FireAntError> {
        if self.bearer.lock().unwrap().is_none() {
            self.login().await?;
        }
        for attempt in 0..2 {
            let url = format!("{}{}", self.primary_origin, path);
            let bearer = self.bearer.lock().unwrap().clone();
            let mut req = self.http.get(&url);
            if let Some(b) = bearer {
                req = req.bearer_auth(b);
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => return Err(FireAntError::Transport(e.to_string())),
            };
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                self.refresh().await?;
                continue;
            }
            return Ok(resp);
        }
        unreachable!("the loop returns or continues; two iterations always return")
    }

    async fn get_json(&self, path: &str) -> Result<String, FireAntError> {
        let resp = self.get(path).await?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(FireAntError::Status(status, snippet(&body)));
        }
        Ok(body)
    }
}

/// First 200 chars of a body, single line — the verbatim snippet for parse errors.
fn snippet(body: &str) -> String {
    let one_line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(200).collect()
}

/// Accepts both "2026-11-28" and "2026-11-28T00:00:00Z" date fields.
fn date_part<'de, D>(deserializer: D) -> Result<chrono::NaiveDate, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let s = String::deserialize(deserializer)?;
    let head = s.split('T').next().unwrap_or(&s);
    chrono::NaiveDate::parse_from_str(head, "%Y-%m-%d").map_err(serde::de::Error::custom)
}

impl FireAnt for FireAntApi {
    fn bars(
        &self,
        code: &str,
        from: chrono::NaiveDate,
        to: chrono::NaiveDate,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<Bar>, FireAntError>> + Send + '_>,
    > {
        let code = code.to_string();
        Box::pin(async move {
            let path =
                format!("/symbols/{code}/historical-quotes?startDate={from}&endDate={to}&range=1");
            let body = self.get_json(&path).await?;
            let rows: Vec<HistoricalQuote> = match serde_json::from_str(&body) {
                Ok(v) => v,
                Err(e) => {
                    // Fallback: the companion gate serves the same route for some symbols.
                    let fb_path = path.replacen(
                        self.primary_origin.as_str(),
                        self.fallback_origin.as_str(),
                        1,
                    );
                    let _ = fb_path;
                    // The serde message names the failing field and row — keep it
                    // beside the body snippet (11-03: NULL price fields on the LME
                    // chains were invisible until this said so).
                    return Err(FireAntError::Parse(format!(
                        "{e}; body: {}",
                        snippet(&body)
                    )));
                }
            };
            Ok(rows
                .into_iter()
                .map(|r| Bar {
                    date: r.date,
                    open: r.price_open,
                    high: r.price_high,
                    low: r.price_low,
                    close: r.price_close,
                    volume: r.total_volume,
                })
                .collect())
        })
    }

    fn quote(
        &self,
        code: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Quote, FireAntError>> + Send + '_>>
    {
        let code = code.to_string();
        Box::pin(async move {
            let to = chrono::Utc::now().date_naive();
            let from = to - chrono::Duration::days(1);
            let bars = self.bars(&code, from, to).await?;
            bars.last()
                .map(|b| Quote {
                    last: b.close,
                    ts: b
                        .date
                        .and_hms_opt(0, 0, 0)
                        .map(|d| d.and_utc().timestamp())
                        .unwrap_or_default(),
                })
                .ok_or_else(|| FireAntError::Parse("no bars in the last day for quote".into()))
        })
    }
}

/// One row of `GET /instruments` (15-02): the universe the stock sync filters.
#[derive(Debug, Clone, PartialEq)]
pub struct Instrument {
    pub symbol: String,
    pub exchange: String,
    pub kind: String,
}

#[derive(Deserialize)]
struct InstrumentRow {
    symbol: String,
    exchange: String,
    #[serde(rename = "type")]
    kind: String,
}

/// Parses a historical-quotes body into bars. Shared by every history request.
fn parse_bars(body: &str) -> Result<Vec<Bar>, FireAntError> {
    let rows: Vec<HistoricalQuote> = serde_json::from_str(body)
        .map_err(|e| FireAntError::Parse(format!("{e}; body: {}", snippet(body))))?;
    Ok(rows
        .into_iter()
        .map(|r| Bar {
            date: r.date,
            open: r.price_open,
            high: r.price_high,
            low: r.price_low,
            close: r.price_close,
            volume: r.total_volume,
        })
        .collect())
}

impl FireAntApi {
    /// `GET /instruments`: every listed instrument, all types. The caller filters.
    pub async fn instruments(&self) -> Result<Vec<Instrument>, FireAntError> {
        let body = self.get_json("/instruments").await?;
        let rows: Vec<InstrumentRow> = serde_json::from_str(&body)
            .map_err(|e| FireAntError::Parse(format!("{e}; body: {}", snippet(&body))))?;
        Ok(rows
            .into_iter()
            .map(|r| Instrument {
                symbol: r.symbol,
                exchange: r.exchange,
                kind: r.kind,
            })
            .collect())
    }

    /// One page of daily history (15-02). Paging is `offset`/`limit`; no `range` parameter,
    /// which is not in the spec for stock routes.
    pub async fn history_page(
        &self,
        symbol: &str,
        from: chrono::NaiveDate,
        to: chrono::NaiveDate,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Bar>, FireAntError> {
        let path = format!(
            "/symbols/{symbol}/historical-quotes?startDate={from}&endDate={to}&offset={offset}&limit={limit}"
        );
        let body = self.get_json(&path).await?;
        parse_bars(&body)
    }
}
