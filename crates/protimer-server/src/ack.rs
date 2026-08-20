//! Authoritative remote command acknowledgements.
//!
//! Transport success (HTTP 2xx / WS frame delivered) is not engine success.
//! Every HTTP/WS command carries an `id` (client-supplied or server-generated)
//! and receives an applied/rejected ack with the resulting snapshot `seq`.

use protimer_core::{Command, CommandSource};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

/// How long HTTP/WS will wait for the engine actor to acknowledge.
pub const ACK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Wire ack returned on HTTP response bodies and as WS control messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CommandAck {
    Applied {
        /// Echo of the request id (client or server generated).
        id: String,
        /// Snapshot sequence after the command was applied (or attempted).
        seq: u64,
    },
    Rejected {
        id: String,
        reason: String,
        seq: u64,
    },
}

impl CommandAck {
    pub fn id(&self) -> &str {
        match self {
            CommandAck::Applied { id, .. } | CommandAck::Rejected { id, .. } => id,
        }
    }

    /// Envelope used on the WebSocket so clients can distinguish acks from
    /// snapshots (`type: "ack"` vs frames that carry `seq` at the top level).
    pub fn to_ws_json(&self) -> String {
        #[derive(Serialize)]
        struct Envelope<'a> {
            r#type: &'static str,
            #[serde(flatten)]
            ack: &'a CommandAck,
        }
        serde_json::to_string(&Envelope {
            r#type: "ack",
            ack: self,
        })
        .expect("CommandAck is always serializable")
    }
}

/// One remote command awaiting engine application.
pub struct RemoteRequest {
    pub id: String,
    pub command: Command,
    pub source: CommandSource,
    /// Present for HTTP/WS so the transport can await the engine result.
    /// OSC leaves this `None` (UDP has no reliable reply path).
    pub reply: Option<oneshot::Sender<CommandAck>>,
}

pub type RemoteCmdTx = mpsc::Sender<RemoteRequest>;
pub type RemoteCmdRx = mpsc::Receiver<RemoteRequest>;

/// Build a request; generates a UUID id when the client omitted one.
pub fn make_request(
    id: Option<String>,
    command: Command,
    source: CommandSource,
    want_reply: bool,
) -> (RemoteRequest, Option<oneshot::Receiver<CommandAck>>) {
    let id = id
        .filter(|s| !s.trim().is_empty() && s.len() <= 128)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let (reply, rx) = if want_reply {
        let (tx, rx) = oneshot::channel();
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };
    (
        RemoteRequest {
            id,
            command,
            source,
            reply,
        },
        rx,
    )
}
