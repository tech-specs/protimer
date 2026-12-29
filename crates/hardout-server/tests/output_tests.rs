//! The browser output: who may open it, and that it can only ever look.

mod common;

use futures_util::{SinkExt, StreamExt};
use hardout_core::{Command, Engine, Project, Segment, StateSnapshot};
use hardout_server::{start, RemoteRequest, ServerCfg, ServerHandle};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

fn snapshot_with_notes() -> StateSnapshot {
    let mut project = Project::default();
    for title in ["Keynote", "Panel"] {
        let mut segment = Segment::new(title, Duration::from_secs(600));
        segment.notes = "PRIVATE NOTE".into();
        project.rundown.segments.push(segment);
    }
    let mut engine = Engine::new(project);
    let now = Instant::now();
    engine.apply(Command::StartTimer, now);
    engine.snapshot(now, 1_000_000)
}

async fn spawn(
    pin: Option<&str>,
    crew_pin: Option<&str>,
) -> (
    ServerHandle,
    mpsc::Receiver<RemoteRequest>,
    watch::Sender<Option<StateSnapshot>>,
) {
    let addr = "127.0.0.1:0".parse().unwrap();
    let mut cfg = ServerCfg::new(addr, None, pin.map(str::to_string));
    cfg.crew_pin = crew_pin.map(str::to_string);
    cfg.auth_timeout = Duration::from_millis(300);
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let snap_tx = watch::channel(Some(snapshot_with_notes())).0;
    let crew_tx = watch::channel(None).0;
    let handle = start(cfg, cmd_tx, snap_tx.clone(), crew_tx, common::fake_output())
        .await
        .unwrap();
    (handle, cmd_rx, snap_tx)
}

/// The whole raw response, headers included.
async fn get(handle: &ServerHandle, path: &str, pin: Option<&str>) -> String {
    let mut stream = tokio::net::TcpStream::connect(handle.http_addr)
        .await
        .unwrap();
    let pin = pin
        .map(|p| format!("X-HardOut-Pin: {p}\r\n"))
        .unwrap_or_default();
    let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{pin}Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    reply
}

fn status(reply: &str) -> u16 {
    reply.split(' ').nth(1).unwrap().parse().unwrap()
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(handle: &ServerHandle, path: &str) -> Ws {
    let url = format!("ws://{}{path}", handle.http_addr);
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

/// Next text frame, or `None` once closed or silent.
async fn next(ws: &mut Ws) -> Option<serde_json::Value> {
    match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str(&text).ok(),
        _ => None,
    }
}

async fn authenticate(ws: &mut Ws, pin: &str) -> serde_json::Value {
    assert_eq!(next(ws).await.unwrap()["type"], "auth_required");
    let auth = serde_json::json!({"type": "authenticate", "pin": pin}).to_string();
    ws.send(Message::Text(auth.into())).await.unwrap();
    next(ws).await.unwrap()["type"].clone()
}

#[tokio::test]
async fn the_page_is_public_but_the_show_is_not() {
    let (handle, _cmd_rx, _snap_tx) = spawn(Some("1234"), Some("5678")).await;
    let page = get(&handle, "/output?layout=x", None).await;
    assert_eq!(status(&page), 200);
    assert!(page.contains("HardOut Output"));
    assert!(page.contains("content-security-policy: default-src 'none'"));
    let script = get(&handle, "/assets/output-B_1-x.js", None).await;
    assert!(script.ends_with("run()"), "{script}");

    for path in ["/api/v1/output", "/api/v1/output/image/logo-main"] {
        for (pin, want) in [
            (Some("5678"), 200),
            (Some("1234"), 200),
            (Some("0000"), 401),
            (None, 401),
        ] {
            let reply = get(&handle, path, pin).await;
            assert_eq!(status(&reply), want, "{path} with {pin:?}");
        }
    }
}

#[tokio::test]
async fn only_plain_file_names_reach_the_app() {
    let (handle, _cmd_rx, _snap_tx) = spawn(None, None).await;
    for name in [
        "..%2Foperator.html",
        "%2e%2e%2f%2e%2e%2fCargo.toml",
        "..",
        ".env",
        "a%5C..%5Cb",
        "%252e%252e%252fx",
        "missing.js",
    ] {
        let reply = get(&handle, &format!("/assets/{name}"), None).await;
        assert_eq!(status(&reply), 404, "{name}");
    }
}

#[tokio::test]
async fn a_logo_opened_as_a_page_cannot_run_scripts() {
    let (handle, _cmd_rx, _snap_tx) = spawn(None, None).await;
    let reply = get(&handle, "/api/v1/output/image/logo-main", None).await;
    assert!(reply.contains("content-type: image/svg+xml"));
    assert!(reply.contains("sandbox"), "{reply}");
    assert_eq!(
        status(&get(&handle, "/api/v1/output/image/nope", None).await),
        404
    );
}

#[tokio::test]
async fn the_crew_pin_streams_the_show_without_notes() {
    let (handle, _cmd_rx, snap_tx) = spawn(Some("1234"), Some("5678")).await;
    for pin in ["5678", "1234"] {
        let mut ws = connect(&handle, "/ws/v1/output").await;
        assert_eq!(authenticate(&mut ws, pin).await, "authenticated");
        // The current state right away, then every change.
        for _ in 0..2 {
            let frame = next(&mut ws).await.unwrap();
            assert_eq!(frame["cue"]["current"]["title"], "Keynote");
            assert_eq!(frame["cue"]["next"]["title"], "Panel");
            assert!(!frame.to_string().contains("PRIVATE"), "{frame}");
            snap_tx.send_replace(Some(snapshot_with_notes()));
        }
    }
}

#[tokio::test]
async fn a_wrong_or_missing_pin_sees_nothing() {
    let (handle, _cmd_rx, _snap_tx) = spawn(Some("1234"), Some("5678")).await;
    let mut ws = connect(&handle, "/ws/v1/output").await;
    assert_eq!(authenticate(&mut ws, "0000").await, "auth_failed");
    assert!(next(&mut ws).await.is_none());

    let mut silent = connect(&handle, "/ws/v1/output").await;
    assert_eq!(next(&mut silent).await.unwrap()["type"], "auth_required");
    assert_eq!(next(&mut silent).await.unwrap()["type"], "auth_failed");
}

#[tokio::test]
async fn commands_from_a_viewer_go_nowhere() {
    let (handle, mut cmd_rx, snap_tx) = spawn(Some("1234"), Some("5678")).await;
    // Not even with the control PIN: this connection is for looking.
    let mut ws = connect(&handle, "/ws/v1/output").await;
    assert_eq!(authenticate(&mut ws, "1234").await, "authenticated");
    next(&mut ws).await.unwrap();
    ws.send(Message::Text(r#"{"type":"next_cue"}"#.into()))
        .await
        .unwrap();
    snap_tx.send_replace(Some(snapshot_with_notes()));
    let frame = next(&mut ws).await.unwrap();
    assert!(frame["seq"].is_number(), "still streaming: {frame}");
    assert!(cmd_rx.try_recv().is_err(), "no command may get through");
}

#[tokio::test]
async fn other_sites_cannot_watch() {
    let (handle, _cmd_rx, _snap_tx) = spawn(None, None).await;
    let url = format!("ws://{}/ws/v1/output", handle.http_addr);
    let mut req = url.into_client_request().unwrap();
    req.headers_mut()
        .insert("Origin", "http://evil.example".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(req).await.is_err());
}
