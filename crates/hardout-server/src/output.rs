//! The browser output: a stage layout at `/output`, for OBS browser sources,
//! smart TVs and spare laptops.
//!
//! View only. It opens with any of the PINs, ignores anything
//! a viewer sends, and leaves out the operator's notes. Only published layouts
//! are offered, exactly as on the app's own displays.
//!
//! The idea comes from ProTimer by Srdjan Kotarlic
//! (<https://github.com/srdjankotarlic/protimer>); the code does not.

use crate::access::Role;
use crate::{authenticate, origin_ok, ServerState, MAX_WS_MESSAGE_BYTES};
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{ConnectInfo, Path, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use hardout_core::{Layout, Theme};
use serde::Serialize;
use std::net::SocketAddr;

/// Everything but the page's own scripts and data is refused, so a layout
/// from someone else's show file cannot make viewers call out.
const PAGE_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src blob:; font-src 'self'; connect-src 'self' ws:; base-uri 'none'";
/// Images are shown through `<img>` only. An SVG opened as a page of its own
/// must not run scripts on this origin.
const IMAGE_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/// How shows look, without what is in them.
#[derive(Debug, Clone, Serialize)]
pub struct Looks {
    pub theme: Theme,
    pub layouts: Vec<Layout>,
}

pub struct File {
    pub bytes: Vec<u8>,
    pub mime: String,
}

/// What the browser output needs from the app.
pub trait OutputSource: Send + Sync {
    /// A file of the built UI, such as `output.html`.
    fn ui_file(&self, path: &str) -> Option<File>;
    /// An image embedded in the show, such as the logo.
    fn show_image(&self, id: &str) -> Option<File>;
    fn looks(&self) -> Looks;
}

fn file_response(file: Option<File>, csp: &'static str) -> Response {
    let Some(file) = file else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let headers: [(HeaderName, &str); 4] = [
        (header::CONTENT_TYPE, &file.mime),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, csp),
    ];
    (headers, file.bytes).into_response()
}

pub(crate) async fn page(State(state): State<ServerState>) -> Response {
    file_response(state.output.ui_file("output.html"), PAGE_CSP)
}

/// Scripts and styles of the page: public code, so no PIN.
pub(crate) async fn page_asset(
    State(state): State<ServerState>,
    Path(name): Path<String>,
) -> Response {
    // A plain file name only: a development build reads these from disk.
    let plain = !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    let file = plain
        .then(|| state.output.ui_file(&format!("assets/{name}")))
        .flatten();
    file_response(file, PAGE_CSP)
}

pub(crate) async fn looks(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Err(refusal) = state.admit(from, &headers, Role::Crew) {
        return refusal.into_response();
    }
    let no_store = [(header::CACHE_CONTROL, "no-store")];
    (no_store, axum::Json(state.output.looks())).into_response()
}

pub(crate) async fn image(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(refusal) = state.admit(from, &headers, Role::Crew) {
        return refusal.into_response();
    }
    file_response(state.output.show_image(&id), IMAGE_CSP)
}

pub(crate) async fn ws_upgrade(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_ok(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin WebSocket rejected").into_response();
    }
    let preauthed = match state.admit_socket(from, &headers, Role::Crew) {
        Ok(preauthed) => preauthed,
        Err(refusal) => return refusal.into_response(),
    };
    ws.max_message_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| {
            state
                .clone()
                .until_stopped(stream(socket, state, from, preauthed))
        })
}

async fn stream(mut socket: WebSocket, state: ServerState, from: SocketAddr, preauthed: bool) {
    let accept = |pin: &str| state.access.admit(from.ip(), Some(pin), Role::Crew).is_ok();
    if !authenticate(&mut socket, state.auth_timeout, preauthed, accept).await {
        return;
    }
    let mut snap_rx = state.snap_tx.subscribe();
    snap_rx.mark_changed(); // start with the current state
    loop {
        tokio::select! {
            changed = snap_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                let Some(snap) = snap_rx.borrow_and_update().clone() else { continue };
                let Ok(json) = serde_json::to_string(&snap.without_notes()) else { continue };
                if socket.send(Message::Text(json.into())).await.is_err() {
                    return;
                }
            }
            msg = socket.recv() => match msg {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return,
                Some(Ok(_)) => {} // viewers have nothing to say
            },
        }
    }
}
