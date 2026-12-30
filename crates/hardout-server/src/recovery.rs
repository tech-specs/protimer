//! Getting back on time, for a show lead: see the options, try numbers, ask
//! the operator. The lead PIN opens this and the view-only pages, not control.

use crate::access::Role;
use crate::ack::CommandAck;
use crate::{ack_http_response, origin_ok, run, ServerState, CROSS_ORIGIN};
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use hardout_core::{Command, Cut, Goal, RecoveryView};
use serde::Deserialize;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::watch;
use uuid::Uuid;

/// How the goals would stand after these cuts, or why they cannot be made.
pub type Preview = dyn Fn(&[Cut]) -> Result<Vec<Goal>, String> + Send + Sync;

/// What the show lead's page needs from the app.
#[derive(Clone)]
pub struct RecoveryFeed {
    /// The latest options (`None` until the first update).
    pub latest: watch::Sender<Option<RecoveryView>>,
    pub preview: Arc<Preview>,
}

fn latest(state: &ServerState) -> Response {
    let view = state.recovery.latest.borrow().clone();
    match view {
        Some(view) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(view)).into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, "no rundown yet").into_response(),
    }
}

pub(crate) async fn view(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    match state.admit(from, &headers, Role::Lead) {
        Ok(()) => latest(&state),
        Err(refusal) => refusal.into_response(),
    }
}

/// Shared by the two POSTs: may this caller send, and what did they send?
fn read<T: for<'de> Deserialize<'de>>(
    state: &ServerState,
    from: SocketAddr,
    headers: &HeaderMap,
    body: &str,
) -> Result<T, (StatusCode, String)> {
    let refuse = |(status, why): (StatusCode, &str)| (status, why.to_string());
    if !origin_ok(headers) {
        return Err(refuse(CROSS_ORIGIN));
    }
    state
        .admit(from, headers, Role::Lead)
        .map_err(|refusal| refuse(refusal.answer()))?;
    serde_json::from_str(body).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

#[derive(Deserialize)]
struct Try {
    cuts: Vec<Cut>,
}

/// Changes nothing.
pub(crate) async fn preview(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let wanted: Try = match read(&state, from, &headers, &body) {
        Ok(wanted) => wanted,
        Err(refused) => return refused.into_response(),
    };
    match (state.recovery.preview)(&wanted.cuts) {
        Ok(goals) => axum::Json(goals).into_response(),
        Err(reason) => {
            let body = serde_json::json!({ "status": "rejected", "reason": reason });
            (StatusCode::CONFLICT, axum::Json(body)).into_response()
        }
    }
}

#[derive(Deserialize)]
struct Ask {
    stamp: Uuid,
    cuts: Vec<Cut>,
    #[serde(default)]
    by: String,
}

/// Answers with the updated options, in which the request now appears.
pub(crate) async fn request(
    State(state): State<ServerState>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let Ask { stamp, cuts, by } = match read(&state, from, &headers, &body) {
        Ok(ask) => ask,
        Err(refused) => return refused.into_response(),
    };
    match run(&state, None, Command::RequestRecovery { stamp, cuts, by }).await {
        Ok(CommandAck::Applied { .. }) => latest(&state),
        Ok(rejected) => ack_http_response(rejected),
        Err(failed) => failed.into_response(),
    }
}
