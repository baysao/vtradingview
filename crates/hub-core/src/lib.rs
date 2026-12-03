#![allow(clippy::disallowed_methods)] // denied inside `orderflow` only (float order)

//! The VTradingView hub server as a library. There is one entry point, [`app`]; every host (the
//! `hub-server` binary, the contract suite, later the hosted site) serves this router.
//!
//! ```text
//! let cfg   = Config::from_env()?;              // the only reader of env vars
//! let state = AppState::build(cfg)?;            // no network I/O; safe in tests
//! let _bg   = state.spawn_background();         // symbol refresh loops
//! hub_core::serve(listener, state).await?;      // app(state) with ConnectInfo
//! ```

pub mod auth;
pub mod bars_cache;
pub mod bridges;
pub mod catalog;
pub mod clock;
pub mod config;
pub mod db;
pub mod feedlog;
pub mod feeds;
pub mod logbus;
pub mod market;
pub mod mt_symbols;
pub mod net;
pub mod orderflow;
pub mod routes;
pub mod sources;
pub mod static_files;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use bars_cache::BarsCache;
use catalog::Catalog;
use clock::Clock;
use config::{AuthMode, Config, ConfigError};
use db::Db;
use feeds::{FeedHub, Limits};
use hub_types::market::Source;
use logbus::{Line, LogBus};
use sources::{Endpoints, Sources};
use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// The router, with every mounted route under the mode's gate (hosted) or none (local). Public so
/// the contract suites mount the same router the binary serves.
pub fn app(state: AppState) -> Router {
    let hosted = state.auth.is_some();
    // The table routes first (`/auth/me` and the mode's own: local log routes, hosted auth
    // routes). The Phase 1 `/api/*` routes follow; `/api/logs*` is already in the local table.
    let mut router = routes::table::mount_routes(&state);
    router = router
        .route("/api/status", get(routes::market::status))
        .route("/api/symbols", get(routes::market::symbols))
        .route("/api/instruments", get(routes::market::instruments))
        .route("/api/bars", get(routes::market::bars))
        .route("/api/health", get(routes::health::health))
        .route("/ws", get(routes::ws::upgrade))
        .route(
            "/api/orderflow/delta",
            get(
                |State(s): State<AppState>, Query(q): Query<HashMap<String, String>>| {
                    routes::orderflow::serve(orderflow::Kind::Delta, s, q)
                },
            ),
        )
        .route(
            "/api/orderflow/profile",
            get(
                |State(s): State<AppState>, Query(q): Query<HashMap<String, String>>| {
                    routes::orderflow::serve(orderflow::Kind::Profile, s, q)
                },
            ),
        )
        .route(
            "/api/orderflow/footprint",
            get(
                |State(s): State<AppState>, Query(q): Query<HashMap<String, String>>| {
                    routes::orderflow::serve(orderflow::Kind::Footprint, s, q)
                },
            ),
        );
    // Hosted mode: the gate on the whole router, and the test Idp under its prefix. Local mode
    // mounts no gate and no `/auth/*` route except the shared `/auth/me`.
    if hosted {
        router = router.layer(axum::middleware::from_fn_with_state(
            state.clone(),
            routes::gate::gate,
        ));
        #[cfg(feature = "test-idp")]
        if let Some(auth) = state.auth.as_ref() {
            if let Some(idp) = auth.memory_idp() {
                router = router.nest_service(
                    "/__test-idp",
                    crate::auth::test_idp::router(idp, auth.client_id().to_string()),
                );
            }
        }
    }
    let headers = net::HeaderPolicy::new(state.csp.default().clone());
    router
        .fallback(fallback)
        .layer(axum::middleware::from_fn_with_state(
            state.rates.clone(),
            net::rate_limit,
        ))
        .layer(axum::middleware::from_fn_with_state(
            headers,
            net::security_headers,
        ))
        .with_state(state)
}

/// The cache counters (12-02): plain atomics behind an Arc, one /api/status read
/// merges them. AppState must stay Clone, so the counters live in the Arc.
#[derive(Default)]
pub struct CacheMetricsInner {
    pub hits: std::sync::atomic::AtomicU64,
    pub misses: std::sync::atomic::AtomicU64,
    pub stale_served: std::sync::atomic::AtomicU64,
    /// MXV's own counters (15-01): the shared ones above mix every source.
    pub mxv_hits: std::sync::atomic::AtomicU64,
    pub mxv_misses: std::sync::atomic::AtomicU64,
    pub mxv_stale_served: std::sync::atomic::AtomicU64,
}

pub type CacheMetrics = std::sync::Arc<CacheMetricsInner>;

/// The cache wiring assemble takes (12-02): the layer, its counters, and the
/// symbol-map pool. One struct keeps assemble under clippy's argument limit.
pub struct CacheWiring {
    pub redis_bars: Option<market::redis_bars::RedisBars>,
    pub cache_metrics: CacheMetrics,
    pub mt_pool: sqlx::PgPool,
    pub biquote: Option<feeds::biquote::BiquoteClient>,
}

/// Everything a route needs. Every field is a cheap clone. 01-02 adds `clock` and `feeds`, 01-03
/// adds `logs`, 03-02 adds `auth` (present only in hosted mode).
#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub catalog: Catalog,
    pub bars: BarsCache,
    pub clock: Clock,
    pub feeds: FeedHub,
    pub logs: LogBus,
    pub orderflow: orderflow::OrderFlow,
    pub auth: Option<auth::Auth>,
    /// The bridge services (07-03): the outbound client and the local-mode bridge (D-033).
    pub bridges: bridges::Bridges,
    /// The bridge poller registry (07-03, D-032c): one `/wait` poller per want.
    pub bridge_pollers: feeds::bridge::BridgePollers,
    /// The biquote poller registry (13-01): one 5 s poller per (symbol, tf) want.
    pub biquote_pollers: feeds::biquote::BiquotePollers,
    /// The MXV commodity source (11-02): present only when REDIS_URL is set; reads what
    /// sync-fireant writes (docs/commodity-sync.md). The hub never calls FireAnt.
    pub mxv: Option<feeds::mxv::MxvSource>,
    /// The smart tick cache's Redis layer (12-02): present only when REDIS_URL is
    /// set; /api/bars and ws history read it first, upstream on miss.
    pub redis_bars: Option<market::redis_bars::RedisBars>,
    /// The Redis read-through bar cache (15-17); present when `redis_bars` is.
    pub bar_cache: Option<market::bar_cache::BarCache>,
    /// The origin a bar-cache miss calls (15-17). Tests swap in a counting fake.
    pub origin: Arc<dyn market::origin::OriginFetch>,
    /// The biquote source (13-01): the REST client + pinned catalog. Mounted when
    /// REDIS_URL is set (its rings are the read path) unless BIQUOTE_ENABLED=0.
    pub biquote: Option<feeds::biquote::BiquoteClient>,
    /// The MT5 symbol map's pool (12-02): shared with auth, refreshed daily.
    pub mt_pool: sqlx::PgPool,
    /// The cache counters (12-02): hits = fresh ring served, misses = upstream
    /// called, stale = stale ring served on an upstream failure.
    pub cache_metrics: CacheMetrics,
    /// The per-page CSP built once at boot, and the default every other response carries.
    pub csp: Arc<static_files::CspSet>,
    /// Time to first live candle, in memory for the process lifetime (C16).
    pub ttfc: routes::metrics::Ttfc,
    rates: net::RateLimits,
    sources: Arc<Sources>,
}

/// Why [`AppState::start`] could not bring the state up. `Display` names the missing environment
/// variable, the invalid one, or the failing migration; secret values never appear.
#[derive(Debug)]
pub enum StartError {
    /// The environment was already wrong (`Config::from_lookup` failed).
    Config(ConfigError),
    /// The database could not be opened or migrated.
    Db(db::DbError),
    /// REDIS_URL is set but Redis did not answer (11-02): an operator-visible mount
    /// failure, never a half-mounted source.
    Mxv(String),
    /// Same contract for the bars layer (12-02).
    RedisBars(String),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Config(e) => write!(f, "{e}"),
            StartError::Db(e) => write!(f, "{e}"),
            StartError::Mxv(e) => {
                write!(f, "mxv: REDIS_URL is set but Redis did not answer: {e}")
            }
            StartError::RedisBars(e) => {
                write!(
                    f,
                    "redis bars: REDIS_URL is set but Redis did not answer: {e}"
                )
            }
        }
    }
}

impl std::error::Error for StartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StartError::Config(e) => Some(e),
            StartError::Db(e) => Some(e),
            StartError::Mxv(_) | StartError::RedisBars(_) => None,
        }
    }
}

impl From<ConfigError> for StartError {
    fn from(e: ConfigError) -> StartError {
        StartError::Config(e)
    }
}

impl From<db::DbError> for StartError {
    fn from(e: db::DbError) -> StartError {
        StartError::Db(e)
    }
}

/// Serves `/__test-idp/*`: with the feature on, a production build still points at Google, so the
/// browser check (R-6, 03-03) needs a way to get the in-process Idp into the binary. `VTV_TEST_IDP=1`
/// does that and nothing else. Three guards, because this mints a token for any `sub`: the feature
/// (never in a release build), `debug_assertions` (a release binary refuses even if the feature
/// leaked in), and the variable. A build holding all three is a development build that asked for it.
#[cfg(feature = "test-idp")]
fn test_idp_deps() -> Option<auth::AuthDeps> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let on = std::env::var("VTV_TEST_IDP")
        .map(|v| v.trim() == "1")
        .unwrap_or(false);
    if !on {
        return None;
    }
    let idp = auth::test_idp::TestIdp::new();
    // The wall clock: the browser check drives real flows, not TTL boundaries.
    let clock = auth::test_idp::ManualClock::new(chrono::Utc::now().timestamp());
    Some(auth::AuthDeps::in_memory(&idp, &clock))
}

#[cfg(not(feature = "test-idp"))]
fn test_idp_deps() -> Option<auth::AuthDeps> {
    None
}

/// DEBT-042's Medium 1, the boot re-arm: named bridges' tokens are sealed at rest and joined the
/// ring's redaction set only when a request presented them, so a restart forgot every bridge's
/// token until its next use — a hostile bridge echoing the Authorization value into its error
/// text would land it verbatim in the ring. The hosted startup calls this before the first
/// request can be served; each row's seal opens once and its token (plus the URL's query)
/// registers. A row whose seal will not open is one warn line and nothing else: a corrupted row
/// must not keep the server from starting.
pub(crate) async fn rearm_bridge_token_secrets(st: &AppState) {
    let Some(auth) = st.auth.as_ref() else {
        return; // local mode has no named bridges
    };
    let Ok(rows) = bridges::store::list_all_sealed(auth.bridge_pool()).await else {
        tracing::warn!(target: "server", "bridge re-arm could not read the bridge rows");
        return;
    };
    let key = routes::mt5::bridge_key(st);
    let mut armed = 0usize;
    for (id, token_enc, url) in rows {
        match bridges::crypto::open(&key, &token_enc) {
            Ok(token) => {
                st.logs.add_secret(&token);
                armed += 1;
            }
            Err(_) => {
                tracing::warn!(target: "server", "bridge {id}: its seal would not open; its token stays unredacted until a request presents it")
            }
        }
        if let Some(q) = reqwest::Url::parse(&url)
            .ok()
            .and_then(|u| u.query().map(|s| s.to_string()))
        {
            st.logs.add_secret(&q);
        }
    }
    tracing::info!(target: "server", "VTV-BRIDGE-REARM: {armed} named bridge token(s) joined the log redaction set at boot");
}

/// The rule chain (12-03): each rule runs on the previous result; a non-match
/// passes through. `*` in PATTERN captures the middle (ends stripped); `*` in
/// RESULT substitutes the capture.
pub fn apply_symbol_map(rules: &[(String, String)], ticker: &str) -> String {
    let mut current = ticker.to_string();
    for (pattern, result) in rules {
        let applied = if let Some((pre, post)) = pattern.split_once('*') {
            match current
                .strip_prefix(pre)
                .and_then(|s| s.strip_suffix(post))
                .map(str::to_string)
            {
                Some(mid) => result.replace('*', &mid),
                None => current.clone(),
            }
        } else if pattern == &current {
            result.clone()
        } else {
            current.clone()
        };
        current = applied;
    }
    current
}

impl AppState {
    /// The bars-cache key's instrument for a ticker (12-03): the owner's config
    /// pairs first (HUB_SYMBOL_MAP), then the structural rules (deriv prefixes,
    /// the BYBIT_ strip).
    /// The cache key name for a bars request (15-17): `cache_instrument` for deriv, bybit and
    /// binance; the configured symbol map for the other wires (one key per instrument, D-045).
    pub fn cache_name(&self, req: &market::origin::OriginRequest) -> String {
        match &req.regular {
            Some(q) => self.cache_instrument(q.source, q.symbol.as_str()),
            None => apply_symbol_map(&self.cfg.symbol_map, &req.ticker),
        }
    }

    pub fn cache_instrument(&self, source: Source, ticker: &str) -> String {
        let current = apply_symbol_map(&self.cfg.symbol_map, ticker);
        match source {
            Source::Deriv => crate::market::instruments::deriv_symbol_base(&current),
            _ => current,
        }
    }

    /// The real upstream endpoints. No network I/O happens here.
    ///
    /// Hosted mode is not served by this constructor: it needs the database, so it goes through
    /// [`AppState::start`] (which opens and migrates). `build` refuses it with the instruction.
    pub fn build(cfg: Config) -> Result<AppState, ConfigError> {
        if !cfg.auth.is_local() {
            return Err(ConfigError::Invalid {
                key: "AUTH_ENABLED",
                value: "use AppState::start".into(),
            });
        }
        let dir = cfg.log_dir.clone();
        // `build` is the sync local constructor (tests): no async context for a Redis
        // connect, and test configs carry no REDIS_URL — the mxv suites drive
        // `connect_mxv` directly against a fake server.
        Ok(AppState::assemble(
            cfg,
            Endpoints::default(),
            Some(&dir),
            None,
            None,
            CacheWiring {
                redis_bars: None,
                cache_metrics: Arc::new(CacheMetricsInner::default()),
                mt_pool: sqlx::PgPool::connect_lazy_with(sqlx::postgres::PgConnectOptions::new()),
                biquote: None,
            },
        ))
    }

    /// Local mode with the providers pointed at `endpoints` (tests use fakes).
    /// The log stays in memory here (no `hub.log`), so tests never write files.
    pub fn build_with(cfg: Config, endpoints: Endpoints) -> AppState {
        // Tests never mount mxv (no async context, no Redis fixture needed); the mxv
        // suites call `connect_mxv` directly against a fake server.
        AppState::assemble(
            cfg,
            endpoints,
            None,
            None,
            None,
            CacheWiring {
                redis_bars: None,
                cache_metrics: Arc::new(CacheMetricsInner::default()),
                mt_pool: sqlx::PgPool::connect_lazy_with(sqlx::postgres::PgConnectOptions::new()),
                biquote: None,
            },
        )
    }

    /// Local mode with an explicit mxv source (the 11-02 suites: a connected
    /// MxvSource over a loopback Redis, or None for the unmounted negative cases).
    pub fn build_with_mxv(
        cfg: Config,
        endpoints: Endpoints,
        mxv: Option<feeds::mxv::MxvSource>,
    ) -> AppState {
        AppState::assemble(
            cfg,
            endpoints,
            None,
            None,
            mxv,
            CacheWiring {
                redis_bars: None,
                cache_metrics: Arc::new(CacheMetricsInner::default()),
                mt_pool: sqlx::PgPool::connect_lazy_with(sqlx::postgres::PgConnectOptions::new()),
                biquote: None,
            },
        )
    }

    /// Local mode with the 13-01 test wiring: an explicit biquote mount, a
    /// RedisBars layer, and the cache counters — the biquote suites' harness
    /// (the client's endpoint is overridden through `BIQUOTE_TEST_ENDPOINT`).
    pub fn build_with_biquote(
        cfg: Config,
        endpoints: Endpoints,
        biquote: Option<feeds::biquote::BiquoteClient>,
        redis_bars: Option<market::redis_bars::RedisBars>,
    ) -> AppState {
        AppState::assemble(
            cfg,
            endpoints,
            None,
            None,
            None,
            CacheWiring {
                redis_bars,
                cache_metrics: Arc::new(CacheMetricsInner::default()),
                mt_pool: sqlx::PgPool::connect_lazy_with(sqlx::postgres::PgConnectOptions::new()),
                biquote,
            },
        )
    }

    /// Local mode with a fully constructed [`Auth`] (test suites: the in-memory Idp and the manual
    /// clock). Panics on a local config: only tests that deliberately build hosted state call it.
    #[cfg(feature = "test-idp")]
    pub fn build_with_auth(cfg: Config, endpoints: Endpoints, auth: auth::Auth) -> AppState {
        assert!(
            !cfg.auth.is_local(),
            "build_with_auth is for hosted configs"
        );
        AppState::assemble(
            cfg,
            endpoints,
            None,
            Some(auth),
            None,
            CacheWiring {
                redis_bars: None,
                cache_metrics: Arc::new(CacheMetricsInner::default()),
                mt_pool: sqlx::PgPool::connect_lazy_with(sqlx::postgres::PgConnectOptions::new()),
                biquote: None,
            },
        )
    }

    /// The biquote mount (13-01): the client is connectionless, so the only
    /// conditions are REDIS_URL being set (the rings are the read path) and
    /// BIQUOTE_ENABLED not opting out.
    fn connect_biquote(cfg: &Config) -> Option<feeds::biquote::BiquoteClient> {
        if cfg.redis_url.is_some() && cfg.biquote_enabled {
            // The test seam (the served suites point the client at a fixture
            // server; production runs the pinned endpoint).
            let endpoint = std::env::var("BIQUOTE_TEST_ENDPOINT")
                .unwrap_or_else(|_| feeds::biquote::BIQUOTE_URL.to_string());
            Some(feeds::biquote::BiquoteClient::new(&endpoint))
        } else {
            None
        }
    }

    /// The one entry point that may serve hosted mode: local mode never touches the network,
    /// hosted mode opens and migrates the account database first, then builds the [`auth::Auth`]
    /// service with the production Idp and the wall clock.
    pub async fn start(cfg: Config) -> Result<AppState, StartError> {
        // MXV is removed from the hub: no feed is mounted, so it has no rows, no broker and no routes.
        let mxv: Option<feeds::mxv::MxvSource> = None;
        let biquote = Self::connect_biquote(&cfg);
        // The bars layer (12-02): same REDIS_URL, same never-half-mount contract —
        // a set-but-unreachable Redis fails the boot like an unreachable mxv.
        let redis_bars = match &cfg.redis_url {
            None => None,
            Some(url) => Some(
                market::redis_bars::RedisBars::connect(url)
                    .await
                    .map_err(|e| StartError::RedisBars(e.to_string()))?,
            ),
        };
        if cfg.auth.is_local() {
            let dir = cfg.log_dir.clone();
            return Ok(AppState::assemble(
                cfg,
                Endpoints::default(),
                Some(&dir),
                None,
                mxv,
                CacheWiring {
                    redis_bars,
                    cache_metrics: Arc::new(CacheMetricsInner::default()),
                    // The scheduler is hosted-only (it needs the DB); the local branch
                    // gets a lazy pool it never dials.
                    mt_pool: sqlx::PgPool::connect_lazy_with(
                        sqlx::postgres::PgConnectOptions::new(),
                    ),
                    biquote,
                },
            ));
        }
        let AuthMode::Google(settings) = &cfg.auth else {
            unreachable!("not local means hosted")
        };
        let origin = cfg.public_origin.clone();
        let redirect_uri = format!("{}/auth/google/callback", origin.trim_end_matches('/'));
        let db = Db::open(&settings.database_url).await?;
        // The mt_symbols scheduler (12-02) shares the auth pool: same DB, one pool.
        let mt_pool = db.pool().clone();
        let deps =
            test_idp_deps().unwrap_or_else(|| auth::AuthDeps::production(settings, redirect_uri));
        let auth = auth::Auth::new(settings.clone(), &origin, db, deps);
        let dir = cfg.log_dir.clone();
        tracing::info!(
            target: "server",
            "auth: hosted mode on (Google sign-in, database connected)"
        );
        let st = AppState::assemble(
            cfg,
            Endpoints::default(),
            Some(&dir),
            Some(auth),
            mxv,
            CacheWiring {
                redis_bars,
                cache_metrics: Arc::new(CacheMetricsInner::default()),
                mt_pool,
                biquote,
            },
        );
        // DEBT-042's Medium 1: the named bridges' sealed tokens join the ring's redaction set
        // before the first request can log anything — a restart no longer forgets a bridge's
        // token until the first request happens to present it.
        rearm_bridge_token_secrets(&st).await;
        Ok(st)
    }

    fn assemble(
        cfg: Config,
        endpoints: Endpoints,
        log_dir: Option<&std::path::Path>,
        auth: Option<auth::Auth>,
        mxv: Option<feeds::mxv::MxvSource>,
        #[allow(clippy::too_many_arguments)] cache: CacheWiring,
    ) -> AppState {
        let sources = Arc::new(Sources::new(endpoints));
        let catalog = Catalog::new(cfg.http_port);

        // The biquote instrument rows (13-01): the picker's search and the
        // broker chips read /api/instruments, so a feed absent there is
        // invisible. The catalog is pinned — set once, no refresh loop.
        if cache.biquote.is_some() {
            catalog.set_biquote(feeds::biquote::BiquoteClient::instrument_rows());
        }
        let bars = BarsCache::new(sources.clone());
        let clock = Clock::default();
        let limits = Limits {
            max_upstreams: cfg.feed_max_symbols,
            exempt_loopback: cfg.auth.is_local(),
            // The default chart a visitor lands on: never refused at the cap (C14).
            reserved: sources::reserved_key(),
            ..Limits::default()
        };
        let feeds = FeedHub::new(
            limits,
            bars.clone(),
            clock.clone(),
            sources.endpoints().clone(),
            cache.redis_bars.clone(),
            cfg.symbol_map.clone(),
        );
        let boot = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let logs = LogBus::new(log_dir, boot, clock.clone());
        // The local bridge's token (and any URL query) never reach the ring (07-03 AC-5).
        if let Some(l) = &cfg.local_bridge {
            logs.add_secret(l.token.expose());
            if let Some(q) = reqwest::Url::parse(&l.url)
                .ok()
                .and_then(|u| u.query().map(|s| s.to_string()))
            {
                logs.add_secret(&q);
            }
        }
        // The trade cache only in the production build (`build`), so tests write no files (L-008).
        let orderflow = orderflow::OrderFlow::new(
            bars.clone(),
            sources.endpoints(),
            clock::WallClock::System,
            log_dir.map(|_| cfg.cache_dir.clone()),
        );
        logs.push(Line::new(
            "server",
            "info",
            format!("Chart server started (pid {})", std::process::id()),
        ));
        // The pages' inline blocks are hashed once, at boot: editing a page afterwards leaves it
        // under its boot-time policy, so the drift is a blocked script, never a silent allow.
        let csp = Arc::new(static_files::CspSet::scan(
            &cfg.static_dir,
            cfg.public_origin.starts_with("https://"),
        ));
        let rates = net::RateLimits::new(!cfg.auth.is_local());
        // The TTFC window is the process lifetime, so `since` is the same boot second the log bus
        // records, in milliseconds as the read documents.
        let ttfc = routes::metrics::Ttfc::new(boot.saturating_mul(1000));
        // D-033's guard flag: the keys set with auth on are dead config; say so once, never the
        // values.
        if cfg.local_bridge_ignored {
            tracing::warn!(
                target: "server",
                "VTV_LOCAL_BRIDGE_URL / VTV_LOCAL_BRIDGE_TOKEN are ignored with auth on"
            );
        }
        let bridges = bridges::Bridges {
            client: Arc::new(bridges::client::BridgeClient::new()),
            local: cfg.local_bridge.clone(),
        };
        AppState {
            cfg: Arc::new(cfg),
            catalog,
            bars,
            clock,
            feeds,
            logs,
            orderflow,
            auth,
            bridges,
            bridge_pollers: Default::default(),
            biquote_pollers: Default::default(),
            mxv,
            bar_cache: cache
                .redis_bars
                .as_ref()
                .map(|l| market::bar_cache::BarCache::new(l.conn.clone())),
            origin: Arc::new(market::origin::LiveOrigin::from_env()),
            redis_bars: cache.redis_bars,
            biquote: cache.biquote,
            cache_metrics: cache.cache_metrics,
            mt_pool: cache.mt_pool,
            csp,
            ttfc,
            rates,
            sources,
        }
    }

    /// Starts the background tasks (symbol refresh loops). Dropping the handle stops them.
    pub fn spawn_background(&self) -> BackgroundTasks {
        let mut tasks = self.catalog.spawn_refresh(self.sources.clone());
        tasks.push(self.feeds.spawn_sweeper());
        tasks.push(feedlog::spawn(
            self.logs.clone(),
            self.feeds.clone(),
            self.catalog.clone(),
            self.bars.clone(),
        ));
        // Hosted mode only: expire dead sessions and oauth tickets once an hour (03-02), and
        // the daily backup prune (05-02): `backup:*` rows past 30 days go, by S21.
        // The mt_symbols scheduler (12-02): refresh the broker-symbol map daily.
        // Hosted-only — the pool is the auth DB's. A fetch failure keeps yesterday's
        // rows (the map is derived data).
        let mt_pool = self.mt_pool.clone();
        let mt_http = self.sources.http_client().clone();
        tasks.push(tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(86_400));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // The first tick completes immediately: the map loads at boot.
            loop {
                let db = Db::from_pool(mt_pool.clone());
                match mt_symbols::refresh(&db, &mt_http).await {
                    Ok(n) => {
                        tracing::info!(target: "server", "mt_symbols: {n} rows refreshed")
                    }
                    Err(e) => tracing::warn!(target: "server", every = 30, "mt_symbols refresh failed: {e}"),
                }
                tick.tick().await;
            }
        }));
        if let Some(auth) = self.auth.clone() {
            let auth_sweep = auth.clone();
            tasks.push(tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                tick.tick().await; // the first tick completes immediately
                loop {
                    tick.tick().await;
                    match auth_sweep.sweep_expired().await {
                        Ok(n) if n > 0 => tracing::info!(
                            target: "server",
                            "auth: expired {} session(s) and ticket(s)",
                            n
                        ),
                        Ok(_) => {}
                        Err(e) => tracing::warn!(target: "server", "auth: sweep failed: {e:?}"),
                    }
                }
            }));
            // The 30-day backup prune, daily, immediate first run — the same shape as the
            // hourly sweep above (05-02 Task 3).
            let auth_prune = auth.clone();
            tasks.push(tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(24 * 3600));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                tick.tick().await; // the first tick completes immediately
                loop {
                    tick.tick().await;
                    let cutoff = chrono::Utc::now() - chrono::Duration::days(30);
                    match auth_prune.expire_backups(cutoff).await {
                        Ok(n) if n > 0 => {
                            tracing::info!(target: "server", "state: pruned {n} backup(s) past 30 days")
                        }
                        Ok(_) => {}
                        Err(e) => tracing::warn!(target: "server", "state: backup prune failed: {e:?}"),
                    }
                }
            }));
        }
        // The search bar's symbol relation (15-17): built once at boot, then every
        // SYMBOLS_INTERVAL seconds. A build that finds nothing keeps the stored key.
        if let Some(layer) = self.redis_bars.clone() {
            let catalog = self.catalog.clone();
            let secs = market::relation::interval_secs();
            tasks.push(tokio::spawn(async move {
                // The catalog's own lists load in their first refresh; give it a moment.
                tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(secs));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    if market::relation::rebuild(&layer, &catalog).await {
                        tracing::info!(target: "server", "symbol relation rebuilt");
                    } else {
                        tracing::warn!(target: "server", every = 30, "symbol relation: nothing to build, stored key kept");
                    }
                }
            }));
        }
        let clock = self.clock.clone();
        tasks.push(tokio::spawn(async move {
            match clock.measure("time.windows.com:123").await {
                Ok(ms) => tracing::info!(target: "server", "Clock offset vs time.windows.com: {ms:+} ms (corrected in lag numbers)"),
                Err(e) => tracing::warn!(target: "server", "clock offset failed: {e}"),
            }
        }));
        BackgroundTasks(tasks)
    }
}

/// Background task handles; dropping this aborts them.
pub struct BackgroundTasks(Vec<JoinHandle<()>>);

impl Drop for BackgroundTasks {
    fn drop(&mut self) {
        for h in &self.0 {
            h.abort();
        }
    }
}

/// The only router. Unknown `/api/*` paths and refused static paths answer 404
/// `{"error":"not found"}`.
async fn fallback(State(st): State<AppState>, req: Request<Body>) -> Response {
    let path = req.uri().path();
    if path.starts_with("/api/")
        || path.starts_with("/auth/")
        || path.starts_with("/admin/")
        || path == "/api/me"
    {
        return routes::api_error(StatusCode::NOT_FOUND, "not found");
    }
    static_files::serve(&st.cfg.static_dir, &st.csp, req).await
}

/// Serves [`app`] on `listener` with peer addresses available to handlers.
pub async fn serve(listener: TcpListener, state: AppState) -> std::io::Result<()> {
    axum::serve(
        listener,
        app(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
}

#[cfg(test)]
mod build_tests {
    use super::*;

    #[test]
    fn build_refuses_hosted_mode() {
        let vars = [
            ("AUTH_ENABLED", "true"),
            ("DATABASE_URL", "postgres://127.0.0.1:1/x"),
            ("GOOGLE_CLIENT_ID", "id"),
            ("GOOGLE_CLIENT_SECRET", "s"),
            (
                "VTV_SECRET_KEY",
                "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE",
            ),
            ("PUBLIC_ORIGIN", "https://vtradingview.com"),
        ];
        let cfg = Config::from_lookup(|k| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        })
        .expect("hosted config parses");
        assert!(matches!(
            AppState::build(cfg),
            Err(ConfigError::Invalid {
                key: "AUTH_ENABLED",
                ..
            })
        ));
        // The local-mode half is not built here: `build` opens hub/logs/hub.log (L-008).
    }
}
