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

mod access;
pub mod ack;
pub mod osc;
pub mod output;
pub mod recovery;
pub mod remote;
mod remote_ui;

pub use ack::{CommandAck, RemoteCmdTx, RemoteRequest, ACK_TIMEOUT};
pub use output::OutputSource;
pub use recovery::RecoveryFeed;
pub use remote::{RemoteCommandV1, RemoteError};

use access::{Access, Refusal, Role};
use ack::make_request;
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{ConnectInfo, Request, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use hardout_core::{Command, CommandSource, CrewView, StateSnapshot};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub struct ServerCfg {
    pub http_addr: SocketAddr,
    /// OSC UDP listener; `None` disables OSC.
    pub osc_addr: Option<SocketAddr>,
    /// Optional 4-digit PIN for HTTP/WS (OSC stays open per venue convention;
    /// it has its own on/off switch via `osc_addr`).
    pub pin: Option<String>,
    /// Optional PIN for a show lead: the view-only pages, and asking for a way
    /// to get back on time. No control.
    pub lead_pin: Option<String>,
    /// Optional PIN that opens only the view-only pages (crew page and
    /// browser output), so people can follow without being able to run the show.
    pub crew_pin: Option<String>,
    /// How long an unauthenticated WS may sit before being closed.
    pub auth_timeout: Duration,
}

impl ServerCfg {
    pub fn new(http_addr: SocketAddr, osc_addr: Option<SocketAddr>, pin: Option<String>) -> Self {
        Self {
            http_addr,
            osc_addr,
            pin,
            lead_pin: None,
            crew_pin: None,
            auth_timeout: Duration::from_secs(10),
        }
    }

    /// A lead or crew PIN only means "no control" when the control PIN exists
    /// and differs from it; anything else would hand out control by surprise.
    pub fn check_pins(&self) -> Result<(), &'static str> {
        let others = [&self.lead_pin, &self.crew_pin];
        if self.pin.is_none() && others.iter().any(|pin| pin.is_some()) {
            return Err(
                "A lead or crew PIN needs a control PIN too, or anyone can open the remote",
            );
        }
        let same = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
        if others.iter().any(|pin| same(&self.pin, pin)) || same(&self.lead_pin, &self.crew_pin) {
            return Err("The control, lead and crew PINs must all be different");
        }
        Ok(())
    }
}

#[derive(Clone)]
struct ServerState {
    cmd_tx: mpsc::Sender<RemoteRequest>,
    /// Latest-value snapshot fan-out (`None` until the first emit).
    snap_tx: watch::Sender<Option<StateSnapshot>>,
    crew_tx: watch::Sender<Option<CrewView>>,
    recovery: RecoveryFeed,
    output: Arc<dyn OutputSource>,
    access: Arc<Access>,
    auth_timeout: Duration,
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

    /// May the sender of this request do what `needed` stands for?
    fn admit(&self, from: SocketAddr, headers: &HeaderMap, needed: Role) -> Result<(), Refusal> {
        let sent = headers.get("x-hardout-pin").and_then(|v| v.to_str().ok());
        self.access.admit(from.ip(), sent, needed)
    }

    /// As [`Self::admit`], for a socket that may still send its PIN once it is
    /// open: false means it has to.
    fn admit_socket(
        &self,
        from: SocketAddr,
        headers: &HeaderMap,
        needed: Role,
    ) -> Result<bool, Refusal> {
        match self.admit(from, headers, needed) {
            Err(Refusal::WrongPin) => Ok(false),
            other => other.map(|()| true),
        }
    }
}

pub struct ServerHandle {
    pub http_addr: SocketAddr,
    pub osc_addr: Option<SocketAddr>,
    pub pin_required: bool,
    pub lead_pin_set: bool,
    pub crew_pin_set: bool,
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
    crew_tx: watch::Sender<Option<CrewView>>,
    recovery: RecoveryFeed,
    output: Arc<dyn OutputSource>,
) -> std::io::Result<ServerHandle> {
    cfg.check_pins()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let pin_required = cfg.pin.is_some();
    let lead_pin_set = cfg.lead_pin.is_some();
    let crew_pin_set = cfg.crew_pin.is_some();
    let (stop_tx, stopped) = watch::channel(false);
    let state = ServerState {
        cmd_tx: cmd_tx.clone(),
        snap_tx,
        crew_tx,
        recovery,
        output,
        access: Arc::new(Access::new(cfg.pin, cfg.lead_pin, cfg.crew_pin)),
        auth_timeout: cfg.auth_timeout,
        stopped: stopped.clone(),
    };

    // /api/v1 + /ws/v1 are the canonical public surface; the unversioned
    // paths remain as aliases of v1 for the embedded remote and existing
    // Companion mappings. Both go through the same RemoteCommandV1 allowlist.
    let app = Router::new()
        .route("/", get(serve_remote_ui))
        .route("/crew", get(serve_crew_ui))
        .route("/api/v1/crew", get(get_crew))
        .route("/api/v1/recovery", get(recovery::view))
        .route("/api/v1/recovery/preview", post(recovery::preview))
        .route("/api/v1/recovery/request", post(recovery::request))
        .route("/output", get(output::page))
        .route("/assets/{name}", get(output::page_asset))
        .route("/api/v1/output", get(output::looks))
        .route("/api/v1/output/image/{id}", get(output::image))
        .route("/ws/v1/output", get(output::ws_upgrade))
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
        // With the caller's address, to notice PIN guessing.
        let app = app.into_make_service_with_connect_info::<SocketAddr>();
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(until_stopped)
            .await;
    });

    Ok(ServerHandle {
        http_addr,
        osc_addr,
        pin_required,
        lead_pin_set,
        crew_pin_set,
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

/// Browsers attach Origin to WebSocket upgrades and cross-site POSTs; the
/// bundled remote is served from this same host, so a present Origin must
/// match our Host. Otherwise any web page open on a machine that can reach
/// this server could drive a show that has no PIN. Programmatic clients
/// (Companion etc.) send no Origin and pass.
fn origin_ok(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let origin_host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or(origin);
    host.is_empty() || origin_host == host
}

async fn serve_remote_ui() -> impl IntoResponse {
    Html(remote_ui::REMOTE_HTML)
}

async fn serve_crew_ui() -> impl IntoResponse {
    Html(remote_ui::CREW_HTML)
}

async fn get_crew(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Err(refusal) = state.admit(from, &headers, Role::Crew) {
        return refusal.into_response();
    }
    let latest = state.crew_tx.borrow().clone();
    match latest {
        Some(view) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(view)).into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, "no rundown yet").into_response(),
    }
}

async fn get_state(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Err(refusal) = state.admit(from, &headers, Role::Control) {
        return refusal.into_response();
    }
    let latest = state.snap_tx.borrow().clone();
    match latest {
        Some(snap) => axum::Json(snap).into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, "no snapshot yet").into_response(),
    }
}

fn ack_http_response(ack: CommandAck) -> Response {
    let status = match &ack {
        CommandAck::Applied { .. } => StatusCode::OK,
        CommandAck::Rejected { .. } => StatusCode::CONFLICT,
    };
    (status, axum::Json(ack)).into_response()
}

type Failure = (StatusCode, &'static str);

const CROSS_ORIGIN: Failure = (StatusCode::FORBIDDEN, "cross-origin request rejected");

/// Hand a command to the engine and wait for its answer. `Err` is the reply
/// for when none came.
async fn run(state: &ServerState, id: Option<String>, cmd: Command) -> Result<CommandAck, Failure> {
    let (req, rx) = make_request(id, cmd, CommandSource::HttpApi, true);
    let rx = rx.expect("want_reply=true");
    if state.cmd_tx.send(req).await.is_err() {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "engine command channel closed",
        ));
    }
    match tokio::time::timeout(ACK_TIMEOUT, rx).await {
        Ok(Ok(ack)) => Ok(ack),
        Ok(Err(_)) => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "engine dropped ack without reply",
        )),
        Err(_) => Err((StatusCode::GATEWAY_TIMEOUT, "engine ack timed out")),
    }
}

async fn post_command(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if !origin_ok(&headers) {
        return CROSS_ORIGIN.into_response();
    }
    if let Err(refusal) = state.admit(from, &headers, Role::Control) {
        return refusal.into_response();
    }
    let (id, cmd) = match remote::parse_remote_json_with_id(&body) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    match run(&state, id, cmd).await {
        Ok(ack) => ack_http_response(ack),
        Err(failed) => failed.into_response(),
    }
}

async fn ws_upgrade(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_ok(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin WebSocket rejected").into_response();
    }
    // Programmatic clients may pre-authenticate via the PIN header;
    // browsers use the in-band handshake below.
    let preauthed = match state.admit_socket(from, &headers, Role::Control) {
        Ok(preauthed) => preauthed,
        Err(refusal) => return refusal.into_response(),
    };
    ws.max_message_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| {
            state
                .clone()
                .until_stopped(handle_ws(socket, state, from, preauthed))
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
/// or timeout closes the socket. Returns whether the client may stay.
async fn authenticate(
    socket: &mut WebSocket,
    timeout: Duration,
    preauthed: bool,
    accept: impl Fn(&str) -> bool,
) -> bool {
    if !preauthed {
        if socket.send(control_msg("auth_required")).await.is_err() {
            return false;
        }
        #[derive(serde::Deserialize)]
        struct AuthMsg {
            r#type: String,
            pin: String,
        }
        let first = tokio::time::timeout(timeout, socket.recv()).await;
        let ok = match first {
            Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<AuthMsg>(&text)
                .map(|m| m.r#type == "authenticate" && accept(&m.pin))
                .unwrap_or(false),
            _ => false, // timeout, close, non-text, or transport error
        };
        if !ok {
            let _ = socket.send(control_msg("auth_failed")).await;
            let _ = socket.send(Message::Close(None)).await;
            return false;
        }
    }
    socket.send(control_msg("authenticated")).await.is_ok()
}

async fn handle_ws(mut socket: WebSocket, state: ServerState, from: SocketAddr, preauthed: bool) {
    let mut snap_rx = state.snap_tx.subscribe();
    let accept = |pin: &str| {
        state
            .access
            .admit(from.ip(), Some(pin), Role::Control)
            .is_ok()
    };
    if !authenticate(&mut socket, state.auth_timeout, preauthed, accept).await {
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
