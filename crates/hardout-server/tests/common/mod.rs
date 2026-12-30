//! Shared by the test files; each uses only part of it.
#![allow(dead_code)]

use futures_util::StreamExt;
use hardout_core::{Command, Engine, Layout, Project, Segment, Theme, TimeOfDay};
use hardout_server::output::{File, Looks, OutputSource};
use hardout_server::{RecoveryFeed, ServerHandle};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

/// A plain GET. Returns the whole raw reply, headers included.
pub async fn get_raw(addr: SocketAddr, path: &str, pin: Option<&str>) -> String {
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let pin = pin
        .map(|p| format!("X-HardOut-Pin: {p}\r\n"))
        .unwrap_or_default();
    let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{pin}Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

pub fn status(reply: &str) -> u16 {
    reply
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

pub type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub async fn ws_connect(handle: &ServerHandle, path: &str) -> WsStream {
    let url = format!("ws://{}{path}", handle.http_addr);
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

/// The next text frame, or `None` once the socket is closed or silent.
pub async fn next_json(ws: &mut WsStream) -> Option<serde_json::Value> {
    loop {
        match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => return serde_json::from_str(&text).ok(),
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => return None,
            Ok(Some(Ok(_))) => continue,
            Ok(Some(Err(_))) | Err(_) => return None,
        }
    }
}

/// A show that is ten minutes too long for its fixed lunch.
pub fn fake_recovery() -> RecoveryFeed {
    let mut project = Project::default();
    project.rundown.segments = vec![
        Segment::new("Keynote", Duration::from_secs(1800)).at(TimeOfDay::from_minutes(540)),
        Segment::new("Panel", Duration::from_secs(2400)),
        Segment::new("Lunch", Duration::from_secs(3600))
            .at(TimeOfDay::from_minutes(600))
            .anchored(),
    ];
    let mut engine = Engine::new(project);
    let now = Instant::now();
    engine.apply(Command::StartTimer, now);
    let tod_ms = Some(540 * 60_000);
    let view = engine.recovery(now, tod_ms);
    RecoveryFeed {
        latest: tokio::sync::watch::channel(Some(view)).0,
        preview: Arc::new(move |cuts| {
            engine
                .recovery_outcome(cuts, now, tod_ms)
                .map_err(Into::into)
        }),
    }
}

/// Stands in for the app: a page, one script, one SVG logo.
pub struct FakeOutput;

pub fn fake_output() -> Arc<dyn OutputSource> {
    Arc::new(FakeOutput)
}

fn file(bytes: &str, mime: &str) -> Option<File> {
    Some(File {
        bytes: bytes.into(),
        mime: mime.into(),
    })
}

impl OutputSource for FakeOutput {
    fn ui_file(&self, path: &str) -> Option<File> {
        assert!(
            !path.contains("..") && !path.contains("/."),
            "asked for {path}"
        );
        match path {
            "output.html" => file("<title>HardOut Output</title>", "text/html"),
            "assets/output-B_1-x.js" => file("run()", "text/javascript"),
            _ => None,
        }
    }

    fn show_image(&self, id: &str) -> Option<File> {
        (id == "logo-main").then(|| file("<svg/>", "image/svg+xml"))?
    }

    fn looks(&self) -> Looks {
        Looks {
            theme: Theme::default(),
            layouts: Layout::builtins(),
        }
    }
}
