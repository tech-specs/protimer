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
}

#[derive(Clone)]
struct ServerState {
    cmd_tx: mpsc::Sender<(Command, CommandSource)>,
    snap_tx: broadcast::Sender<StateSnapshot>,
    latest: Arc<Mutex<Option<StateSnapshot>>>,
    pin: Option<String>,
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
    };

    // Track the latest snapshot for GET /api/state.
    {
        let latest = state.latest.clone();
        let mut rx = snap_tx.subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(snap) => *latest.lock().unwrap() = Some(snap),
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
    let latest = { state.latest.lock().unwrap().clone() };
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
    // Browsers can't set custom headers on WS; accept ?pin= via the
    // Sec-WebSocket-Protocol-free path: PIN checked on the query string by
    // the remote UI fetch before opening WS. Header check still applies for
    // programmatic clients that can send it.
    if state.pin.is_some() && !pin_ok(&state, &headers) {
        // Fall through: WS carries a first-message auth instead.
        return ws
            .on_upgrade(move |socket| handle_ws(socket, state, false))
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_ws(socket, state, true))
        .into_response()
}

async fn handle_ws(mut socket: WebSocket, state: ServerState, mut authed: bool) {
    let mut snap_rx = state.snap_tx.subscribe();

    // Unauthed sockets get one chance: first frame must be {"pin": "...."}.
    if !authed {
        match socket.recv().await {
            Some(Ok(Message::Text(text))) => {
                #[derive(serde::Deserialize)]
                struct PinMsg {
                    pin: String,
                }
                if let Ok(msg) = serde_json::from_str::<PinMsg>(&text) {
                    authed = Some(msg.pin) == state.pin;
                }
            }
            _ => return,
        }
        if !authed {
            let _ = socket.send(Message::Text("{\"error\":\"bad pin\"}".into())).await;
            return;
        }
        let _ = socket.send(Message::Text("{\"ok\":true}".into())).await;
    }

    // Send the latest snapshot immediately so the remote paints instantly.
    // (Guard scoped tightly: never hold a std::sync::Mutex across an await.)
    let latest_json = {
        let latest = state.latest.lock().unwrap();
        latest.as_ref().and_then(|s| serde_json::to_string(s).ok())
    };
    if let Some(json) = latest_json {
        let _ = socket.send(Message::Text(json.into())).await;
    }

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
