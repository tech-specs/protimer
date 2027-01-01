//! Embedded LAN control server: HTTP + WebSocket (axum) and OSC (rosc).
//!
//! Fully offline by design — this is the only network surface in HardOut,
//! it binds a closed-venue LAN, is OFF by default, and only ever *hosts*.
//! Never sees Tauri: construction takes a remote-request sender and a
//! latest-value snapshot `watch` sender, so every remote command converges
//! on the same engine funnel as the operator UI and keyboard.
//!
//! Snapshots use `tokio::sync::watch` semantics: slow clients observe the
//! newest frame only and never replay a backlog of stale 100 ms ticks.
//!
//! HTTP/WS await an authoritative applied/rejected ack (with snapshot seq)
//! from the engine; transport acceptance alone is never treated as success.

pub mod ack;
pub mod auth;
pub mod osc;
pub mod remote;
mod remote_ui;

pub use ack::{CommandAck, RemoteCmdTx, RemoteRequest, ACK_TIMEOUT};
pub use auth::{
    env_flag, parse_autostart_env, pin_matches, resolve_http_pin, resolve_osc_addr, validate_pin,
    AuthPolicy, AutostartSpec, PIN_MIN_DIGITS,
};
pub use remote::{RemoteCommandV1, RemoteError};

use ack::make_request;
use auth::AuthLimiter;
use axum::extract::connect_info::ConnectInfo;
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use hardout_core::{CommandSource, StateSnapshot};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub struct ServerCfg {
    pub http_addr: SocketAddr,
    /// OSC UDP listener; `None` disables OSC. OSC cannot carry a PIN.
    pub osc_addr: Option<SocketAddr>,
    /// HTTP/WS PIN. Must be at least 6 digits unless `allow_open` is set.
    /// This is not encryption: traffic is plaintext HTTP on the LAN.
    pub pin: Option<String>,
    /// Explicit labelled choice to run HTTP/WS with no PIN. Ignored when a
    /// PIN is present. OSC is never covered by this flag.
    pub allow_open: bool,
    pub auth: AuthPolicy,
    /// How long an unauthenticated WS may sit before being closed.
    pub auth_timeout: std::time::Duration,
}

impl ServerCfg {
    pub fn new(
        http_addr: SocketAddr,
        osc_addr: Option<SocketAddr>,
        pin: Option<String>,
        allow_open: bool,
    ) -> Result<Self, String> {
        let pin = resolve_http_pin(pin, allow_open)?;
        Ok(Self {
            http_addr,
            osc_addr,
            pin,
            allow_open,
            auth: AuthPolicy::default(),
            auth_timeout: std::time::Duration::from_secs(10),
        })
    }
}

#[derive(Clone)]
struct ServerState {
    cmd_tx: mpsc::Sender<RemoteRequest>,
    /// Latest-value snapshot fan-out (`None` until the first emit).
    snap_tx: watch::Sender<Option<StateSnapshot>>,
    pin: Option<String>,
    limiter: Arc<Mutex<AuthLimiter>>,
    auth_timeout: std::time::Duration,
    /// Turns true when the server is stopped.
    stopped: watch::Receiver<bool>,
}

impl ServerState {
    /// Run a WebSocket session, cut short when the server is stopped.
    async fn until_stopped(mut self, session: impl Future<Output = ()>) {
        tokio::select! {
            _ = session => {}
            _ = self.stopped.wait_for(|stopped| *stopped) => {}
        }
    }
}

pub struct ServerHandle {
    pub http_addr: SocketAddr,
    pub osc_addr: Option<SocketAddr>,
    stop_tx: watch::Sender<bool>,
    osc_task: Option<JoinHandle<()>>,
}

impl ServerHandle {
    /// Stop listening and disconnect everyone. Clients that are already
    /// connected must not keep control of the show, nor outlive a PIN change.
    pub fn stop(&self) {
        self.stop_tx.send_replace(true);
        if let Some(task) = &self.osc_task {
            task.abort();
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start the LAN server. Resolves once the sockets are bound (so the caller
/// can surface the real port), then serves until the handle is dropped.
pub async fn start(
    cfg: ServerCfg,
    cmd_tx: mpsc::Sender<RemoteRequest>,
    snap_tx: watch::Sender<Option<StateSnapshot>>,
) -> std::io::Result<ServerHandle> {
    let pin = resolve_http_pin(cfg.pin.clone(), cfg.allow_open)
        .map_err(|msg| std::io::Error::new(std::io::ErrorKind::InvalidInput, msg))?;
    let (stop_tx, stopped) = watch::channel(false);
    let state = ServerState {
        cmd_tx: cmd_tx.clone(),
        snap_tx,
        pin,
        limiter: Arc::new(Mutex::new(AuthLimiter::from_policy(&cfg.auth))),
        auth_timeout: cfg.auth_timeout,
        stopped: stopped.clone(),
    };

    // /api/v1 + /ws/v1 are the canonical public surface; the unversioned
    // paths remain as aliases of v1 for the embedded remote and existing
    // Companion mappings. Both go through the same RemoteCommandV1 allowlist.
    let app = Router::new()
        .route("/", get(serve_remote_ui))
        .route("/api/v1/state", get(get_state))
        .route("/api/v1/command", post(post_command))
        .route("/ws/v1", get(ws_upgrade))
        .route("/api/state", get(get_state))
        .route("/api/command", post(post_command))
        .route("/ws", get(ws_upgrade))
        // Remote commands are tiny; bound request bodies accordingly.
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            refuse_once_stopped,
        ))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(cfg.http_addr).await?;
    let http_addr = listener.local_addr()?;
    let osc_socket = match cfg.osc_addr {
        Some(addr) => Some(tokio::net::UdpSocket::bind(addr).await?),
        None => None,
    };
    let osc_addr = osc_socket.as_ref().map(|s| s.local_addr()).transpose()?;
    let osc_task = osc_socket.map(|s| tokio::spawn(osc::run_osc_listener(s, cmd_tx)));
    tokio::spawn(async move {
        let mut stopped = stopped;
        let until_stopped = async move {
            let _ = stopped.wait_for(|stopped| *stopped).await;
        };
        let make_svc = app.into_make_service_with_connect_info::<SocketAddr>();
        let _ = axum::serve(listener, make_svc)
            .with_graceful_shutdown(until_stopped)
            .await;
    });

    Ok(ServerHandle {
        http_addr,
        osc_addr,
        stop_tx,
        osc_task,
    })
}

/// The connections still open when the server stops may finish their request.
/// It must not reach the show any more, however slowly it came in.
async fn refuse_once_stopped(
    State(mut state): State<ServerState>,
    request: Request,
    next: Next,
) -> Response {
    tokio::select! {
        biased;
        _ = state.stopped.wait_for(|stopped| *stopped) => {
            (StatusCode::SERVICE_UNAVAILABLE, "server stopped").into_response()
        }
        response = next.run(request) => response,
    }
}

#[derive(Clone, Copy)]
enum PinOutcome {
    Ok,
    Denied,
    Locked,
}

fn limiter_lock(state: &ServerState) -> std::sync::MutexGuard<'_, AuthLimiter> {
    state.limiter.lock().unwrap_or_else(|e| e.into_inner())
}

fn conclude_pin(
    limiter: &mut AuthLimiter,
    ip: IpAddr,
    now: Instant,
    expected: &str,
    provided: &str,
) -> PinOutcome {
    if limiter.lockout_remaining(ip, now).is_some() {
        return PinOutcome::Locked;
    }
    if pin_matches(expected, provided) {
        limiter.record_success(ip);
        PinOutcome::Ok
    } else {
        limiter.record_failure(ip, now);
        PinOutcome::Denied
    }
}

fn pin_denied_response(outcome: PinOutcome) -> Option<Response> {
    match outcome {
        PinOutcome::Ok => None,
        PinOutcome::Denied => Some((StatusCode::UNAUTHORIZED, "PIN required").into_response()),
        PinOutcome::Locked => {
            Some((StatusCode::TOO_MANY_REQUESTS, "too many PIN attempts").into_response())
        }
    }
}

fn pin_outcome(state: &ServerState, headers: &HeaderMap, ip: IpAddr) -> PinOutcome {
    let Some(expected) = state.pin.as_deref() else {
        return PinOutcome::Ok;
    };
    let now = Instant::now();
    let mut limiter = limiter_lock(state);
    if limiter.lockout_remaining(ip, now).is_some() {
        return PinOutcome::Locked;
    }
    let Some(provided) = headers.get("x-hardout-pin").and_then(|v| v.to_str().ok()) else {
        // Missing header is not a guess; the browser remote uses WS auth.
        return PinOutcome::Denied;
    };
    conclude_pin(&mut limiter, ip, now, expected, provided)
}

fn pin_gate(state: &ServerState, headers: &HeaderMap, ip: IpAddr) -> Option<Response> {
    pin_denied_response(pin_outcome(state, headers, ip))
}

/// Browsers attach Origin to WebSocket upgrades and cross-site POSTs; the
/// bundled remote is served from this same host, so a present Origin must
/// match our Host. Otherwise any web page open on a machine that can reach
/// this server could drive a show that has no PIN. Programmatic clients
/// (Companion etc.) send no Origin and pass. Origin without Host is rejected:
/// there is nothing to match against.
fn origin_ok(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let Some(host) = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .filter(|h| !h.is_empty())
    else {
        return false;
    };
    let origin_host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or(origin);
    origin_host == host
}

async fn serve_remote_ui() -> impl IntoResponse {
    Html(remote_ui::REMOTE_HTML)
}

async fn get_state(
    State(state): State<ServerState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Some(resp) = pin_gate(&state, &headers, addr.ip()) {
        return resp;
    }
    let latest = state.snap_tx.borrow().clone();
    match latest {
        Some(snap) => axum::Json(snap).into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, "no snapshot yet").into_response(),
    }
}

fn ack_http_response(ack: CommandAck) -> axum::response::Response {
    let status = match &ack {
        CommandAck::Applied { .. } => StatusCode::OK,
        CommandAck::Rejected { .. } => StatusCode::CONFLICT,
    };
    (status, axum::Json(ack)).into_response()
}

async fn post_command(
    State(state): State<ServerState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: String,
) -> impl IntoResponse {
    if !origin_ok(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin request rejected").into_response();
    }
    if let Some(resp) = pin_gate(&state, &headers, addr.ip()) {
        return resp;
    }
    let (id, cmd) = match remote::parse_remote_json_with_id(&body) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    let (req, rx) = make_request(id, cmd, CommandSource::HttpApi, true);
    let rx = rx.expect("want_reply=true");
    if state.cmd_tx.send(req).await.is_err() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "engine command channel closed",
        )
            .into_response();
    }
    match tokio::time::timeout(ACK_TIMEOUT, rx).await {
        Ok(Ok(ack)) => ack_http_response(ack),
        Ok(Err(_)) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "engine dropped ack without reply",
        )
            .into_response(),
        Err(_) => (StatusCode::GATEWAY_TIMEOUT, "engine ack timed out").into_response(),
    }
}

async fn ws_upgrade(
    State(state): State<ServerState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    if !origin_ok(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin WebSocket rejected").into_response();
    }
    let ip = addr.ip();
    // Programmatic clients may pre-authenticate via the PIN header;
    // browsers omit it and use the in-band handshake. A present header is a
    // counted guess: a wrong value must not upgrade into a first-frame oracle.
    let preauthed = match state.pin.as_deref() {
        None => true,
        Some(expected) => {
            let now = Instant::now();
            let mut limiter = limiter_lock(&state);
            if limiter.lockout_remaining(ip, now).is_some() {
                return (StatusCode::TOO_MANY_REQUESTS, "too many PIN attempts").into_response();
            }
            match headers.get("x-hardout-pin").and_then(|v| v.to_str().ok()) {
                Some(provided) => {
                    let outcome = conclude_pin(&mut limiter, ip, now, expected, provided);
                    if let Some(resp) = pin_denied_response(outcome) {
                        return resp;
                    }
                    true
                }
                None => false,
            }
        }
    };
    ws.max_message_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| {
            state
                .clone()
                .until_stopped(handle_ws(socket, state, preauthed, ip))
        })
        .into_response()
}

/// Upper bound on any WS frame we accept.
const MAX_WS_MESSAGE_BYTES: usize = 64 * 1024;
/// Commands accepted per rolling second per connection; excess is dropped.
const MAX_COMMANDS_PER_SEC: u32 = 25;

fn control_msg(kind: &str) -> Message {
    Message::Text(format!("{{\"type\":\"{kind}\"}}").into())
}

/// Explicit auth handshake: `auth_required` -> `authenticate(pin)` ->
/// `authenticated` / `auth_failed`. NOTHING (no snapshots, no command
/// processing) happens before authentication succeeds. One attempt; failure
/// or timeout closes the socket.
async fn handle_ws(mut socket: WebSocket, state: ServerState, preauthed: bool, ip: IpAddr) {
    let mut snap_rx = state.snap_tx.subscribe();

    if !preauthed {
        if socket.send(control_msg("auth_required")).await.is_err() {
            return;
        }
        #[derive(serde::Deserialize)]
        struct AuthMsg {
            r#type: String,
            pin: String,
        }
        let first = tokio::time::timeout(state.auth_timeout, socket.recv()).await;
        let ok = match first {
            Ok(Some(Ok(Message::Text(text)))) => match serde_json::from_str::<AuthMsg>(&text) {
                Ok(m) if m.r#type == "authenticate" => {
                    let now = Instant::now();
                    let mut limiter = limiter_lock(&state);
                    match state.pin.as_deref() {
                        None => true,
                        Some(expected) => {
                            matches!(
                                conclude_pin(&mut limiter, ip, now, expected, &m.pin),
                                PinOutcome::Ok
                            )
                        }
                    }
                }
                _ => false,
            },
            _ => false, // timeout, close, non-text, or transport error
        };
        if !ok {
            let _ = socket.send(control_msg("auth_failed")).await;
            let _ = socket.send(Message::Close(None)).await;
            return;
        }
    }
    if socket.send(control_msg("authenticated")).await.is_err() {
        return;
    }

    // Send the latest snapshot immediately so the remote paints instantly.
    // Mark it seen so the subsequent `changed()` loop does not re-emit it.
    let latest_json = {
        let snap = snap_rx.borrow_and_update().clone();
        snap.and_then(|s| serde_json::to_string(&s).ok())
    };
    if let Some(json) = latest_json {
        let _ = socket.send(Message::Text(json.into())).await;
    }

    // Simple per-connection rate limit: rolling one-second window.
    let mut window_start = tokio::time::Instant::now();
    let mut window_count: u32 = 0;
    // Engine acks arrive on a side channel so snapshot fanout is never stalled
    // waiting on a oneshot.
    let (ack_out_tx, mut ack_out_rx) = mpsc::channel::<CommandAck>(64);

    loop {
        tokio::select! {
            changed = snap_rx.changed() => {
                if changed.is_err() {
                    return; // sender dropped
                }
                let snap = snap_rx.borrow_and_update().clone();
                let Some(snap) = snap else { continue };
                let Ok(json) = serde_json::to_string(&snap) else { continue };
                if socket.send(Message::Text(json.into())).await.is_err() {
                    return;
                }
            }
            ack = ack_out_rx.recv() => match ack {
                Some(ack) => {
                    if socket
                        .send(Message::Text(ack.to_ws_json().into()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                None => return,
            },
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(text))) => {
                    let now = tokio::time::Instant::now();
                    if now.duration_since(window_start).as_secs() >= 1 {
                        window_start = now;
                        window_count = 0;
                    }
                    window_count += 1;
                    if window_count > MAX_COMMANDS_PER_SEC {
                        continue; // drop excess; keep the stream alive
                    }
                    if let Ok((id, cmd)) = remote::parse_remote_json_with_id(&text) {
                        let (req, rx) = make_request(id, cmd, CommandSource::WebSocket, true);
                        if state.cmd_tx.send(req).await.is_err() {
                            return;
                        }
                        if let Some(rx) = rx {
                            let ack_out_tx = ack_out_tx.clone();
                            tokio::spawn(async move {
                                // Timeout / dropped reply: no ack; client can retry.
                                if let Ok(Ok(ack)) = tokio::time::timeout(ACK_TIMEOUT, rx).await {
                                    let _ = ack_out_tx.send(ack).await;
                                }
                            });
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | None => return,
                Some(Ok(_)) => continue,
                Some(Err(_)) => return,
            },
        }
    }
}
