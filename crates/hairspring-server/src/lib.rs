//! Hairspring server: REST API, SSE, MCP endpoint, bearer-token auth and the embedded web UI.
mod api;
mod auth;
#[cfg(test)]
mod body_order_tests;
mod bugs_api;
mod client_addr;
mod confirm_api;
mod conn;
mod error;
mod experiment_api;
mod limits;
mod ndjson;
mod organisation;
mod output_api;
mod ratelimit;
mod read_api;
mod report_api;
mod running;
#[cfg(test)]
mod session_tests;
mod sessions;
mod sign_in_api;
mod sse;
mod token_label;
mod ui;
mod webhook;
mod worker_api;

pub use auth::Auth;
pub use client_addr::TrustedProxies;
pub use confirm_api::MAX_MAX_CONFIRMATIONS;
pub use organisation::{parse_organisation, MAX_ORGANISATION_CHARS};
pub use running::RunningServer;
pub use sessions::{DEFAULT_SIGN_IN, DEFAULT_SIGN_IN_IDLE, MAX_SIGN_IN};
pub use webhook::{PublicUrl, Webhook, WebhookOn, WebhookSecret, WebhookUrl, MIN_SECRET_CHARS};

use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use confirm_api::Confirmations;
use experiment_api::Experiments;
use hairspring_engine::config::{LOCAL_WALL_SECS_CAP, MAX_WALL_SECS_CAP};
use hairspring_engine::engine::Engine;
use hairspring_mcp::{McpServer, ReplaySlots, DEFAULT_MAX_REPLAYS};
use hairspring_service::Service;
use limits::CallerStreams;
use ratelimit::RateLimiter;
use sessions::Sessions;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Request bodies larger than this are rejected with 413.
pub(crate) const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
/// Default cap on concurrent event streams.
const DEFAULT_MAX_SSE_STREAMS: usize = 64;
/// Default cap on concurrent event streams for one caller (one token, or one client address without tokens).
const DEFAULT_MAX_SSE_STREAMS_PER_CALLER: usize = 16;
/// Default time a client has to send a request head, on a new connection and between requests on a kept-alive one.
const DEFAULT_HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Default time a client has to send a whole request body once its head has arrived.
const DEFAULT_BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Default cap on open connections. Leaves room under a 1024 file-descriptor limit for the store and workers.
pub const DEFAULT_MAX_CONNECTIONS: usize = 512;
/// Largest connection cap accepted.
const MAX_MAX_CONNECTIONS: usize = 1_000_000;
/// Largest replay cap accepted. Each replay holds a blocking thread while the target runs.
pub const MAX_MAX_REPLAYS: usize = 64;
/// Content-Security-Policy for API and MCP responses that do not set their own: nothing may load, nothing may frame.
const API_CSP: &str = "default-src 'none'; frame-ancestors 'none'";
/// Default registrations per token per window: far above a fleet restarting, far below the worker cap.
const DEFAULT_REGISTER_LIMIT: u32 = 100;
const DEFAULT_REGISTER_WINDOW: Duration = Duration::from_secs(3600);
/// Cap on threads used for blocking storage and engine work.
const MAX_BLOCKING_THREADS: usize = 128;
const WORKER_IDLE: Duration = Duration::from_millis(200);
const WORKER_TOUCH: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct ServerConfig {
    pub addr: SocketAddr,
    pub auth: Auth,
    /// Worker threads inside this process that execute queued runs.
    pub embedded_workers: usize,
    /// Requests per minute per caller; 0 disables limiting.
    pub rate_limit_per_min: u32,
    /// Concurrent server-sent-event streams allowed in total.
    pub max_sse_streams: usize,
    /// Workers one token may register per [`ServerConfig::register_window`]; 0 disables the limit. A token that
    /// can register without bound could fill the server's worker cap. Refused registrations get a 429 with
    /// `Retry-After` set to the window.
    pub register_limit: u32,
    /// The span `register_limit` is counted over. Counts are held in memory, so they start again when the server
    /// restarts.
    pub register_window: Duration,
    /// Concurrent event streams one caller may hold: one token, or one client address (IPv4 address, IPv6 /64) when
    /// there are no tokens. Keyed the same way as the rate limit.
    pub max_sse_streams_per_caller: usize,
    /// Time a client has to send a request head, on a new connection and between requests on a kept-alive one.
    /// The connection is closed when it runs out. It does not apply while a response is being sent.
    pub header_read_timeout: Duration,
    /// Time a client has to send a whole request body once its head has arrived; 408 and the connection is closed
    /// when it runs out.
    pub body_read_timeout: Duration,
    /// Open connections allowed at once; a connection beyond it is answered 503 and closed.
    pub max_connections: usize,
    /// Replays (REST `/api/replay` and MCP `replay_bundle` together) allowed to run at once. A replay runs target
    /// code on the server, so one beyond this is refused with 429 and `Retry-After` rather than queued.
    pub max_replays: usize,
    /// Confirmations a caller with the run role may have this server run at once, from `POST
    /// /api/failures/{id}/confirm`; 0 (the default) turns the endpoint off, and at most [`MAX_MAX_CONFIRMATIONS`].
    /// A confirmation runs target code on this server for up to two minutes, so one beyond the cap is refused with
    /// 429 and `Retry-After` rather than queued, and a failure has at most one at a time.
    pub max_confirmations: usize,
    /// Longest wall clock, in seconds, that a run started through this server may be given: 600 unless set, and at most
    /// [`LOCAL_WALL_SECS_CAP`]. A request for more is held to it. A run holds one worker for as long as it takes.
    pub max_run_secs: u64,
    /// A signed message to one address when a run ends; `None`, the default, sends nothing.
    pub webhook: Option<Webhook>,
    /// Experimental, off by default: callers with the admin role may run one command, or read one file out, in a copy of a stored
    /// trial's machine (`POST /api/runs/{id}/experiments`). It needs tokens, and [`ServerConfig::embedded_workers`] above 0: nothing
    /// of it is ever given to a remote worker.
    pub allow_exec: bool,
    /// Shut down on Ctrl-C, and on Unix on SIGTERM (for the CLI).
    pub handle_ctrl_c: bool,
    /// The organisation's name, shown in the web UI's top bar when set. Plain text of at most
    /// [`MAX_ORGANISATION_CHARS`] characters; a blank name is none. `GET /api/health` serves it, and only to a caller
    /// the server would answer (a valid token, or any caller when there are no tokens).
    pub organisation: Option<String>,
    /// Proxies whose `X-Forwarded-For` header names the client address that the rate limit, and without tokens the
    /// per-caller event-stream cap, are keyed by. Empty by default: forwarding headers are then ignored and the
    /// connection's peer address is used. Never consulted by the open-mode `Host` and `Origin` checks.
    pub trusted_proxies: TrustedProxies,
    /// How long after signing in to the web UI a browser has to sign in again; zero keeps no sign-ins, and the UI then
    /// keeps the token in the tab. At most [`MAX_SIGN_IN`]. Without tokens there is nothing to sign in to.
    pub sign_in: Duration,
    /// Time without use that ends a sign-in earlier; above zero, at most [`MAX_SIGN_IN`].
    pub sign_in_idle: Duration,
}

impl ServerConfig {
    pub fn new(addr: SocketAddr, auth: Auth) -> ServerConfig {
        ServerConfig {
            addr,
            auth,
            embedded_workers: 1,
            rate_limit_per_min: 1200,
            max_sse_streams: DEFAULT_MAX_SSE_STREAMS,
            register_limit: DEFAULT_REGISTER_LIMIT,
            register_window: DEFAULT_REGISTER_WINDOW,
            max_sse_streams_per_caller: DEFAULT_MAX_SSE_STREAMS_PER_CALLER,
            header_read_timeout: DEFAULT_HEADER_READ_TIMEOUT,
            body_read_timeout: DEFAULT_BODY_READ_TIMEOUT,
            max_connections: DEFAULT_MAX_CONNECTIONS,
            max_replays: DEFAULT_MAX_REPLAYS,
            max_confirmations: 0,
            max_run_secs: MAX_WALL_SECS_CAP,
            webhook: None,
            allow_exec: false,
            handle_ctrl_c: false,
            organisation: None,
            trusted_proxies: TrustedProxies::default(),
            sign_in: DEFAULT_SIGN_IN,
            sign_in_idle: DEFAULT_SIGN_IN_IDLE,
        }
    }

    /// The name to serve: [`ServerConfig::organisation`] checked and trimmed, or `None`.
    fn organisation_name(&self) -> io::Result<Option<Arc<str>>> {
        let Some(raw) = &self.organisation else {
            return Ok(None);
        };
        parse_organisation(raw)
            .map(|name| name.map(Arc::from))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
    }

    fn validate(&self) -> io::Result<()> {
        self.organisation_name()?;
        let invalid = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, m.to_string());
        if !(1..=MAX_MAX_CONNECTIONS).contains(&self.max_connections) {
            return Err(invalid("the connection cap must be between 1 and 1000000"));
        }
        if !(1..=MAX_MAX_REPLAYS).contains(&self.max_replays) {
            return Err(invalid("the replay cap must be between 1 and 64"));
        }
        if self.max_confirmations > MAX_MAX_CONFIRMATIONS {
            return Err(invalid(
                "the confirmation cap must be between 0 (off) and 4",
            ));
        }
        if !(1..=LOCAL_WALL_SECS_CAP).contains(&self.max_run_secs) {
            return Err(invalid(&format!(
                "the time limit of a run must be between 1 and {LOCAL_WALL_SECS_CAP} seconds"
            )));
        }
        if self.allow_exec && self.auth.is_open() {
            return Err(invalid(experiment_api::NEEDS_TOKENS));
        }
        if self.sign_in > MAX_SIGN_IN || self.sign_in_idle > MAX_SIGN_IN {
            return Err(invalid("a sign-in may last at most 168 hours"));
        }
        if self.sign_in_idle.is_zero() {
            return Err(invalid(
                "the time without use that ends a sign-in must be longer than zero",
            ));
        }
        if self.header_read_timeout.is_zero() || self.body_read_timeout.is_zero() {
            return Err(invalid("read timeouts must be longer than zero"));
        }
        if !self.addr.ip().is_loopback() && self.auth.is_open() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to listen on a non-loopback address without API tokens; configure at least one token",
            ));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct AppState {
    pub svc: Service,
    pub engine: Engine,
    pub mcp: Arc<McpServer>,
    pub auth: Arc<Auth>,
    pub stopping: Arc<AtomicBool>,
    limiter: Arc<RateLimiter>,
    /// Counts worker registrations per token.
    pub register_limiter: Arc<RateLimiter>,
    /// What a refused registration is told to wait: the whole window, the longest it can take to clear.
    pub register_retry_after_secs: u64,
    pub sse_slots: Arc<tokio::sync::Semaphore>,
    /// Event streams open per caller.
    pub caller_streams: Arc<CallerStreams>,
    /// Replays running now; shared with the MCP endpoint.
    pub replays: ReplaySlots,
    /// Confirmations started from the API: the cap, and which failures have one running.
    pub confirms: Confirmations,
    /// Commands in copies of trials' machines: whether they are allowed, the one that runs and the answers kept.
    pub experiments: Experiments,
    /// Sends the message when a run ends, when the operator set one.
    webhook: Option<Arc<webhook::Sender>>,
    /// Searches of kept output running now.
    pub output_searches: Arc<output_api::SearchSlots>,
    /// Time allowed for reading a request body.
    pub body_read_timeout: Duration,
    /// The checked organisation name, if one is configured.
    pub organisation: Option<Arc<str>>,
    /// Proxies whose forwarded client address is believed; see [`ServerConfig::trusted_proxies`].
    trusted_proxies: Arc<TrustedProxies>,
    /// The browsers signed in to the web UI.
    sessions: Arc<Sessions>,
}

/// The address a request is counted under: the connection's peer, or the client a trusted proxy forwarded for.
pub(crate) fn client_ip(
    state: &AppState,
    peer: SocketAddr,
    headers: &axum::http::HeaderMap,
) -> IpAddr {
    state.trusted_proxies.client_ip(peer.ip(), headers)
}

/// Who a request is from, for limits on what one caller has open. Keyed like the rate limit: the token, or the client
/// address when there are no tokens.
pub(crate) fn caller_key(
    state: &AppState,
    peer: SocketAddr,
    headers: &axum::http::HeaderMap,
    caller: &auth::Caller,
) -> String {
    if state.auth.is_open() {
        ratelimit::anonymous_key(client_ip(state, peer, headers))
    } else {
        caller.key.clone()
    }
}

/// The start of a token's digest: what names the token in limits and log lines.
fn hex_prefix(digest: &[u8]) -> String {
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Whether a limited request may go ahead. Anything without a valid token or a live session of the web UI (no token, a
/// wrong one, half a session) counts against one bucket per client address (the address for IPv4, the /64 for IPv6, taken from the
/// connection, or from `X-Forwarded-For` only when the connection comes from a trusted proxy; see [`client_ip`]), so
/// guessing cannot dodge the limit. A valid token counts against its own bucket, and is also refused, without
/// spending either budget, while its client address's anonymous bucket is over the limit: otherwise the right guess
/// would be told apart from the wrong ones by its 200, and the limit would not slow guessing at all. The windows are fixed and a refused request still counts
/// against the anonymous bucket's window, so valid tokens from that address are refused for as long as such
/// traffic keeps the bucket over the limit, and for up to one window (a minute) after it stops. That is the
/// trade-off of limiting guessing per address; behind a shared address (NAT, a proxy, an IPv6 /64) it affects
/// every caller there. A session counts as its token. Any other code that counts a request against `limiter` should call this rather than
/// `check`, so a valid token never spends its address's anonymous budget and locks other tokens on that address
/// out.
fn admit(state: &AppState, client: IpAddr, caller: Option<&auth::Caller>) -> bool {
    let anonymous = ratelimit::anonymous_key(client);
    match caller.filter(|_| !state.auth.is_open()) {
        Some(caller) => !state.limiter.is_over(&anonymous) && state.limiter.check(&caller.key),
        None => state.limiter.check(&anonymous),
    }
}

async fn limit_requests(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    let limited = (path.starts_with("/api/") && path != "/api/health") || path == "/mcp";
    if limited {
        let (method, headers) = (req.method(), req.headers());
        let caller = auth::identify(&s, method, path, headers);
        if !sign_in_api::is_signing_out(&s, method, path, headers)
            && !admit(&s, client_ip(&s, peer, headers), caller.as_ref())
        {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "60")],
                "{\"error\":\"rate limit exceeded\"}",
            )
                .into_response();
        }
    }
    next.run(req).await
}

/// `host` or `host:port` -> true if it names a loopback address.
fn is_loopback_host(authority: &str) -> bool {
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        authority.rsplit_once(':').map_or(authority, |(h, _)| h)
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Without tokens the server trusts anything that can reach it, so it must not be drivable from a
/// web page: reject unknown Host headers (DNS rebinding) and cross-site Origins (CSRF). Forwarding headers
/// (`X-Forwarded-Host`, `X-Forwarded-For`, `Forwarded`) are never consulted here, trusted proxy or not.
async fn guard_open_mode(State(s): State<AppState>, req: Request, next: Next) -> Response {
    if s.auth.is_open() {
        let headers = req.headers();
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let origin_ok = match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
            None => true,
            Some(o) => o
                .strip_prefix("http://")
                .or_else(|| o.strip_prefix("https://"))
                .is_some_and(|a| a.eq_ignore_ascii_case(host)),
        };
        if !is_loopback_host(host) || !origin_ok {
            return (StatusCode::FORBIDDEN, "{\"error\":\"forbidden: this server has no API tokens and only accepts same-origin local requests\"}").into_response();
        }
    }
    next.run(req).await
}

async fn harden(req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/") || req.uri().path() == "/mcp";
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        // A response that sets its own policy (program output is `sandbox`) keeps it.
        h.entry(header::CONTENT_SECURITY_POLICY)
            .or_insert(HeaderValue::from_static(API_CSP));
    }
    res
}

/// Resolves when the process is asked to stop: Ctrl-C (SIGINT), and on Unix SIGTERM, which is what a service manager
/// such as systemd sends by default. If SIGTERM cannot be listened for, Ctrl-C alone is waited for.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(api::health))
        .route("/api/me", get(api::me))
        .route(
            sign_in_api::SESSION_PATH,
            post(sign_in_api::sign_in).delete(sign_in_api::sign_out),
        )
        .route(
            sign_in_api::ALL_SESSIONS_PATH,
            delete(sign_in_api::sign_out_everywhere),
        )
        .route("/api/targets", get(api::targets))
        .route("/api/runs", get(api::list_runs).post(api::create_run))
        .route("/api/runs/{id}", get(api::get_run))
        .route("/api/runs/{id}/cancel", post(api::cancel_run))
        .route(
            "/api/runs/{id}/points",
            get(api::run_points).post(api::start_branch),
        )
        .route(
            "/api/runs/{id}/experiments",
            get(experiment_api::list)
                .post(experiment_api::start)
                .layer(DefaultBodyLimit::max(experiment_api::MAX_BODY_BYTES)),
        )
        .route("/api/experiments/{id}", get(experiment_api::get))
        .route("/api/experiments/{id}/file", get(experiment_api::file))
        .route("/api/runs/{id}/events", get(sse::events))
        .route("/api/runs/{id}/properties", get(read_api::properties))
        .route("/api/runs/{id}/properties/{idx}", get(read_api::property))
        .route("/api/runs/{id}/trials", get(read_api::trials))
        .route("/api/runs/{id}/trials/{seq}", get(read_api::trial))
        .route(
            "/api/runs/{id}/trials/{seq}/output/{stream}",
            get(read_api::trial_output),
        )
        .route("/api/runs/{id}/output/search", get(output_api::search))
        .route("/api/runs/{id}/output/seeds", get(output_api::seeds))
        .route("/api/runs/{id}/strip", get(read_api::strip))
        .route("/api/runs/{id}/coverage", get(read_api::coverage))
        .route("/api/runs/{id}/bugs", get(bugs_api::bugs))
        .route("/api/runs/{id}/bugs/earlier", get(bugs_api::earlier))
        .route("/api/targets/{name}/history", get(bugs_api::history))
        .route("/api/problems", get(bugs_api::problems))
        .route("/api/problems/{problem}", get(bugs_api::problem))
        .route("/api/runs/{id}/report", get(report_api::report))
        .route("/api/search", get(api::search))
        .route("/api/failures", get(api::list_failures))
        .route("/api/failures/{id}", get(api::get_failure))
        .route("/api/failures/{id}/checks", get(read_api::failure_checks))
        .route(
            "/api/failures/{id}/confirm",
            get(confirm_api::status).post(confirm_api::confirm),
        )
        .route("/api/bundles/{hash}", get(api::get_bundle))
        .route("/api/replay", post(api::replay))
        .route("/api/webhook", get(webhook::status))
        .route("/api/workers", get(api::workers))
        .route("/api/workers/{id}/trust", post(api::set_worker_trust))
        .route("/api/worker/register", post(worker_api::register))
        .route("/api/worker/lease", post(worker_api::lease))
        .route(
            "/api/worker/jobs/{job}/progress",
            post(worker_api::progress),
        )
        .route(
            "/api/worker/jobs/{job}/complete",
            post(worker_api::complete),
        )
        .route("/api/worker/jobs/{job}/fail", post(worker_api::fail))
        .route("/api/worker/jobs/{job}/trials", post(worker_api::trials))
        .route("/api/worker/jobs/{job}/inputs", post(worker_api::inputs))
        .route(
            "/api/worker/jobs/{job}/heartbeat",
            post(worker_api::heartbeat),
        )
        .route("/mcp", post(api::mcp))
        .fallback(ui::handler)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        // Only wraps the body; it is read by the handler's extractor, after the token check.
        .layer(middleware::from_fn_with_state(
            state.clone(),
            limits::time_body,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            guard_open_mode,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            limit_requests,
        ))
        .layer(middleware::from_fn(harden))
        .with_state(state)
}

/// What the server's `n` workers say of themselves: the backends this machine can run. With no workers no machine is asked.
fn worker_caps(n: usize, engine: &Engine) -> String {
    let backends = match n {
        0 => Vec::new(),
        _ => engine.ready_backend_ids(),
    };
    serde_json::json!({ "backends": backends }).to_string()
}

fn spawn_workers(
    n: usize,
    svc: &Service,
    engine: &Engine,
    stop: &Arc<AtomicBool>,
) -> Vec<JoinHandle<()>> {
    let caps = worker_caps(n, engine);
    (0..n)
        .filter_map(|i| {
            let worker = match svc.register_local_worker(&format!("embedded-{i}"), &caps) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("hairspring-server: cannot register embedded worker {i}: {e}");
                    return None;
                }
            };
            let (svc, engine, stop) = (svc.clone(), engine.clone(), stop.clone());
            std::thread::Builder::new()
                .name(format!("hairspring-worker-{i}"))
                .spawn(move || {
                    let mut last_touch = Instant::now();
                    while !stop.load(Ordering::SeqCst) {
                        match svc.execute_next_serving(&engine, &worker.id, &stop) {
                            Ok(true) => continue,
                            Ok(false) => std::thread::sleep(WORKER_IDLE),
                            Err(e) => {
                                eprintln!("hairspring-server: embedded worker error: {e}");
                                std::thread::sleep(Duration::from_secs(1));
                            }
                        }
                        if last_touch.elapsed() > WORKER_TOUCH {
                            let _ = svc.touch_worker(&worker.id);
                            last_touch = Instant::now();
                        }
                    }
                })
                .ok()
        })
        .collect()
}

/// Binds the listener and starts serving on a background thread.
pub fn start(config: ServerConfig, svc: Service, engine: Engine) -> io::Result<RunningServer> {
    config.validate()?;
    let engine = engine.with_wall_cap_secs(config.max_run_secs);
    let listener = std::net::TcpListener::bind(config.addr)?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let (svc, webhook) = webhook::begin(config.webhook.clone(), addr, svc)?;
    let stopping = Arc::new(AtomicBool::new(false));
    let replays = ReplaySlots::new(config.max_replays);
    let state = AppState {
        svc: svc.clone(),
        engine: engine.clone(),
        mcp: Arc::new(
            McpServer::new(svc.clone(), engine.clone(), false).with_replay_slots(replays.clone()),
        ),
        auth: Arc::new(config.auth.clone()),
        stopping: stopping.clone(),
        limiter: Arc::new(RateLimiter::new(config.rate_limit_per_min)),
        register_limiter: Arc::new(RateLimiter::with_window(
            config.register_limit,
            config.register_window,
        )),
        register_retry_after_secs: config.register_window.as_secs().max(1),
        sse_slots: Arc::new(tokio::sync::Semaphore::new(config.max_sse_streams)),
        caller_streams: Arc::new(CallerStreams::new(config.max_sse_streams_per_caller)),
        replays,
        confirms: Confirmations::new(config.max_confirmations),
        experiments: Experiments::new(config.allow_exec, config.embedded_workers),
        webhook: webhook.as_ref().map(|w| w.sender.clone()),
        output_searches: Arc::new(output_api::SearchSlots::default()),
        body_read_timeout: config.body_read_timeout,
        organisation: config.organisation_name()?,
        trusted_proxies: Arc::new(config.trusted_proxies.clone()),
        sessions: Arc::new(Sessions::new(config.sign_in, config.sign_in_idle)),
    };
    let limits = conn::ConnLimits {
        header_read_timeout: config.header_read_timeout,
        max_connections: config.max_connections,
        max_refusals: conn::MAX_REFUSALS,
    };
    let workers = spawn_workers(config.embedded_workers, &svc, &engine, &stopping);
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let ctrl_c = config.handle_ctrl_c;
    let stopping_on_signal = stopping.clone();
    let thread = std::thread::Builder::new()
        .name("hairspring-server".to_string())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .max_blocking_threads(MAX_BLOCKING_THREADS)
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    eprintln!("hairspring-server: cannot start the async runtime: {e}");
                    return;
                }
            };
            rt.block_on(async move {
                let listener = match tokio::net::TcpListener::from_std(listener) {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("hairspring-server: cannot use the listener: {e}");
                        return;
                    }
                };
                let app = router(state);
                let shutdown = async move {
                    tokio::select! {
                        _ = rx => {}
                        _ = async {
                            if ctrl_c {
                                stop_signal().await;
                                // Before anything waits for the work in progress: the runtime waits for a confirmation
                                // running on the blocking pool, and it ends between checks once this is set.
                                stopping_on_signal.store(true, Ordering::SeqCst);
                            } else {
                                std::future::pending::<()>().await
                            }
                        } => {}
                    }
                };
                conn::serve(listener, app, limits, shutdown).await;
            });
        })?;
    Ok(RunningServer {
        addr,
        shutdown: Some(tx),
        stopping,
        thread: Some(thread),
        workers,
        webhook,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::config::Config;
    use hairspring_engine::demos::default_registry;
    use hairspring_store::{SqliteStore, Store};

    const TOKEN: &str = "read-token-0123456789abcdef";
    pub(crate) const LIMIT: u32 = 2;
    const WINDOW: Duration = Duration::from_millis(600);

    fn state_with_window(window: Duration) -> AppState {
        state_with(window, Auth::from_spec(&format!("{TOKEN}:read")).unwrap())
    }

    pub(crate) fn state_with(window: Duration, auth: Auth) -> AppState {
        let registry = Arc::new(default_registry());
        let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
        let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
        let svc = Service::new(store);
        AppState {
            svc: svc.clone(),
            engine: engine.clone(),
            mcp: Arc::new(McpServer::new(svc, engine, false)),
            auth: Arc::new(auth),
            stopping: Arc::new(AtomicBool::new(false)),
            limiter: Arc::new(RateLimiter::with_window(LIMIT, window)),
            register_limiter: Arc::new(RateLimiter::new(0)),
            register_retry_after_secs: 1,
            output_searches: Arc::new(output_api::SearchSlots::default()),
            sse_slots: Arc::new(tokio::sync::Semaphore::new(1)),
            caller_streams: Arc::new(CallerStreams::new(1)),
            replays: ReplaySlots::new(1),
            confirms: Confirmations::new(0),
            experiments: Experiments::new(false, 0),
            webhook: None,
            body_read_timeout: Duration::from_secs(5),
            organisation: None,
            trusted_proxies: Arc::new(TrustedProxies::default()),
            sessions: Arc::new(Sessions::new(DEFAULT_SIGN_IN, DEFAULT_SIGN_IN_IDLE)),
        }
    }

    /// [`super::admit`] for a request with this `Authorization` header.
    fn admit(state: &AppState, client: IpAddr, authorization: Option<&str>) -> bool {
        let mut headers = axum::http::HeaderMap::new();
        if let Some(value) = authorization {
            headers.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        }
        super::admit(state, client, state.auth.bearer(&headers).as_ref())
    }

    #[test]
    fn the_servers_workers_say_which_backends_the_machine_can_run() {
        let engine = state_with_window(WINDOW).engine;
        let said = |n| serde_json::from_str::<serde_json::Value>(&worker_caps(n, &engine)).unwrap();
        let ready = engine.ready_backend_ids();
        assert!(!ready.is_empty() && !ready.contains(&"embedded"));
        assert_eq!(said(1), serde_json::json!({ "backends": ready }));
        assert_eq!(said(0), serde_json::json!({ "backends": [] }));
    }

    #[test]
    fn a_valid_token_refused_because_of_its_address_keeps_its_own_allowance() {
        // Arrange: the address's anonymous bucket goes over the limit, and the valid token is refused for it.
        let state = state_with_window(WINDOW);
        let peer: IpAddr = "192.0.2.7".parse().unwrap();
        let bearer = format!("Bearer {TOKEN}");
        for _ in 0..=LIMIT {
            admit(&state, peer, Some("Bearer wrong-guess"));
        }
        // Refuse the token part-way through the address's window, so that if these requests did spend the
        // token's own allowance, that window would still be open after the address's has ended.
        std::thread::sleep(WINDOW / 2);
        for _ in 0..LIMIT + 3 {
            assert!(
                !admit(&state, peer, Some(&bearer)),
                "refused while the address is over the limit"
            );
        }

        // Act: wait until only the address's window has ended, then use the token.
        std::thread::sleep(WINDOW * 2 / 3);
        let allowed = (0..LIMIT + 3)
            .filter(|_| admit(&state, peer, Some(&bearer)))
            .count();

        // Assert: the refused requests did not spend the token's own allowance.
        assert_eq!(allowed, LIMIT as usize);
    }

    #[tokio::test]
    async fn a_replay_over_the_limit_is_refused_with_retry_after_and_not_queued() {
        use axum::body::Body;
        use tower::ServiceExt;

        // Arrange: the only replay slot is taken (a replay already running).
        let state = state_with(WINDOW, Auth::open());
        let held = state.replays.try_acquire().expect("free");
        let app = router(state.clone());
        let replay = || {
            let mut req = axum::http::Request::post("/api/replay")
                .header(header::HOST, "127.0.0.1")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{\"bundle\":\"garbage\"}"))
                .unwrap();
            let peer: SocketAddr = "127.0.0.1:4000".parse().unwrap();
            req.extensions_mut().insert(ConnectInfo(peer));
            req
        };

        // Act
        let busy = app.clone().oneshot(replay()).await.unwrap();

        // Assert
        assert_eq!(busy.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            busy.headers().get(header::RETRY_AFTER).unwrap(),
            &hairspring_mcp::REPLAY_RETRY_AFTER_SECS.to_string()
        );
        // With the slot free the same request reaches the bundle (and is refused for it), and gives the slot back.
        drop(held);
        let after = app.oneshot(replay()).await.unwrap();
        assert_eq!(after.status(), StatusCode::BAD_REQUEST);
        assert!(state.replays.try_acquire().is_some());
    }
}
