//! Embedded LAN control server: HTTP + WebSocket (axum) and OSC (rosc).
//!
//! Fully offline by design — this is the only network surface in ProTimer,
//! it binds a closed-venue LAN, is OFF by default, and only ever *hosts*.
//! Never sees Tauri: construction takes an mpsc command sender and a
//! broadcast snapshot receiver, so every remote command converges on the
//! same engine funnel as the operator UI and keyboard.

pub mod osc;
pub mod remote;
mod remote_ui;

pub use remote::{RemoteCommandV1, RemoteError};

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse};
use axum::routing::{get, post};
use axum::Router;
use protimer_core::{Command, CommandSource, StateSnapshot};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

/// Poison-recovering lock: a panicked holder must never take down the LAN
/// surface mid-show (see the same policy in the app crate).
fn relock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub struct ServerCfg {
    pub http_addr: SocketAddr,
    /// OSC UDP listener; `None` disables OSC.
    pub osc_addr: Option<SocketAddr>,
    /// Optional 4-digit PIN for HTTP/WS (OSC stays open per venue convention;
    /// it has its own on/off switch via `osc_addr`).
    pub pin: Option<String>,
    /// How long an unauthenticated WS may sit before being closed.
    pub auth_timeout: std::time::Duration,
}

impl ServerCfg {
    pub fn new(http_addr: SocketAddr, osc_addr: Option<SocketAddr>, pin: Option<String>) -> Self {
        Self {
            http_addr,
            osc_addr,
            pin,
            auth_timeout: std::time::Duration::from_secs(10),
        }
    }
}

#[derive(Clone)]
struct ServerState {
    cmd_tx: mpsc::Sender<(Command, CommandSource)>,
    snap_tx: broadcast::Sender<StateSnapshot>,
    latest: Arc<Mutex<Option<StateSnapshot>>>,
    pin: Option<String>,
    auth_timeout: std::time::Duration,
}

pub struct ServerHandle {
    pub http_addr: SocketAddr,
    pub osc_addr: Option<SocketAddr>,
    tasks: Vec<JoinHandle<()>>,
}

impl ServerHandle {
    pub fn stop(&self) {
        for task in &self.tasks {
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
    cmd_tx: mpsc::Sender<(Command, CommandSource)>,
    snap_tx: broadcast::Sender<StateSnapshot>,
) -> std::io::Result<ServerHandle> {
    let state = ServerState {
        cmd_tx: cmd_tx.clone(),
        snap_tx: snap_tx.clone(),
        latest: Arc::new(Mutex::new(None)),
        pin: cfg.pin.clone(),
        auth_timeout: cfg.auth_timeout,
    };

    // Track the latest snapshot for GET /api/state.
    {
        let latest = state.latest.clone();
        let mut rx = snap_tx.subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(snap) => *relock(&latest) = Some(snap),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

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
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(cfg.http_addr).await?;
    let http_addr = listener.local_addr()?;
    let mut tasks = vec![tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    })];

    let osc_addr = match cfg.osc_addr {
        Some(addr) => {
            let socket = tokio::net::UdpSocket::bind(addr).await?;
            let bound = socket.local_addr()?;
            let cmd_tx = cmd_tx.clone();
            tasks.push(tokio::spawn(osc::run_osc_listener(socket, cmd_tx)));
            Some(bound)
        }
        None => None,
    };

    Ok(ServerHandle {
        http_addr,
        osc_addr,
        tasks,
    })
}

fn pin_ok(state: &ServerState, headers: &HeaderMap) -> bool {
    match &state.pin {
        None => true,
        Some(pin) => headers
            .get("x-protimer-pin")
            .and_then(|v| v.to_str().ok())
            .map(|v| v == pin)
            .unwrap_or(false),
    }
}

async fn serve_remote_ui() -> impl IntoResponse {
    Html(remote_ui::REMOTE_HTML)
}

async fn get_state(State(state): State<ServerState>, headers: HeaderMap) -> impl IntoResponse {
    if !pin_ok(&state, &headers) {
        return (StatusCode::UNAUTHORIZED, "PIN required").into_response();
    }
    let latest = { relock(&state.latest).clone() };
    match latest {
        Some(snap) => axum::Json(snap).into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, "no snapshot yet").into_response(),
    }
}

async fn post_command(
    State(state): State<ServerState>,
    headers: HeaderMap,
    body: String,
) -> impl IntoResponse {
    if !pin_ok(&state, &headers) {
        return (StatusCode::UNAUTHORIZED, "PIN required").into_response();
    }
    match remote::parse_remote_json(&body) {
        Ok(cmd) => {
            let _ = state.cmd_tx.send((cmd, CommandSource::HttpApi)).await;
            (StatusCode::ACCEPTED, "ok").into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

async fn ws_upgrade(
    State(state): State<ServerState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    // Origin check: browsers always send Origin on WS. The bundled remote is
    // served from this same host, so a present Origin must match our Host.
    // Programmatic clients (Companion etc.) send no Origin and pass.
    if let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) {
        let host = headers
            .get("host")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let origin_host = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .unwrap_or(origin);
        if !host.is_empty() && origin_host != host {
            return (StatusCode::FORBIDDEN, "cross-origin WebSocket rejected").into_response();
        }
    }
    // Programmatic clients may pre-authenticate via the PIN header;
    // browsers use the in-band handshake below.
    let preauthed = state.pin.is_none() || pin_ok(&state, &headers);
    ws.max_message_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| handle_ws(socket, state, preauthed))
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
async fn handle_ws(mut socket: WebSocket, state: ServerState, preauthed: bool) {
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
            Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<AuthMsg>(&text)
                .map(|m| m.r#type == "authenticate" && Some(m.pin) == state.pin)
                .unwrap_or(false),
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
    // (Guard scoped tightly: never hold a std::sync::Mutex across an await.)
    let latest_json = {
        let latest = relock(&state.latest);
        latest.as_ref().and_then(|s| serde_json::to_string(s).ok())
    };
    if let Some(json) = latest_json {
        let _ = socket.send(Message::Text(json.into())).await;
    }

    // Simple per-connection rate limit: rolling one-second window.
    let mut window_start = tokio::time::Instant::now();
    let mut window_count: u32 = 0;

    loop {
        tokio::select! {
            snap = snap_rx.recv() => match snap {
                Ok(snap) => {
                    let Ok(json) = serde_json::to_string(&snap) else { continue };
                    if socket.send(Message::Text(json.into())).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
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
                    if let Ok(cmd) = remote::parse_remote_json(&text) {
                        let _ = state.cmd_tx.send((cmd, CommandSource::WebSocket)).await;
                    }
                }
                Some(Ok(Message::Close(_))) | None => return,
                Some(Ok(_)) => continue,
                Some(Err(_)) => return,
            },
        }
    }
}
