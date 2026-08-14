//! Integration tests against a real bound server on an ephemeral port, with
//! fake engine channels — no Tauri, no engine, just the contract.

use protimer_core::{Command, CommandSource, Engine, Project, Segment};
use protimer_server::{start, ServerCfg};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc};

async fn spawn_server(
    pin: Option<String>,
    osc: bool,
) -> (
    protimer_server::ServerHandle,
    mpsc::Receiver<(Command, CommandSource)>,
    broadcast::Sender<protimer_core::StateSnapshot>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let (snap_tx, _) = broadcast::channel(16);
    let handle = start(
        ServerCfg {
            http_addr: "127.0.0.1:0".parse().unwrap(),
            osc_addr: osc.then(|| "127.0.0.1:0".parse().unwrap()),
            pin,
            auth_timeout: Duration::from_millis(300),
        },
        cmd_tx,
        snap_tx.clone(),
    )
    .await
    .unwrap();
    (handle, cmd_rx, snap_tx)
}

fn sample_snapshot() -> protimer_core::StateSnapshot {
    let mut project = Project::default();
    project
        .rundown
        .segments
        .push(Segment::new("Only", Duration::from_secs(60)));
    let mut engine = Engine::new(project);
    let now = Instant::now();
    engine.apply(Command::StartTimer, now);
    engine.snapshot(now, 1_000_000)
}

async fn http_get(addr: std::net::SocketAddr, path: &str, pin: Option<&str>) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let pin_header = pin
        .map(|p| format!("X-ProTimer-Pin: {p}\r\n"))
        .unwrap_or_default();
    let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{pin_header}Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    let raw = String::from_utf8_lossy(&buf).to_string();
    let status: u16 = raw
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

async fn http_post(addr: std::net::SocketAddr, path: &str, body: &str) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf)
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

#[tokio::test]
async fn remote_ui_is_served() {
    let (handle, _cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let (status, body) = http_get(handle.http_addr, "/", None).await;
    assert_eq!(status, 200);
    assert!(body.contains("ProTimer Remote"));
}

#[tokio::test]
async fn command_post_reaches_engine_channel() {
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let status = http_post(
        handle.http_addr,
        "/api/command",
        r#"{"type":"adjust_timer","delta_ms":60000}"#,
    )
    .await;
    assert_eq!(status, 202);
    let (cmd, source) = cmd_rx.recv().await.unwrap();
    assert!(matches!(cmd, Command::AdjustTimer { delta_ms: 60000 }));
    assert_eq!(source, CommandSource::HttpApi);
}

#[tokio::test]
async fn bad_command_is_rejected() {
    let (handle, _cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let status = http_post(handle.http_addr, "/api/command", r#"{"type":"nonsense"}"#).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn internal_commands_rejected_at_http_boundary() {
    // Document/config operations exist internally but must never be
    // reachable over the network (RemoteCommandV1 allowlist).
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    for (path, body) in [
        ("/api/command", r#"{"type":"set_rundown","rundown":{"segments":[]}}"#),
        ("/api/v1/command", r#"{"type":"load_project","project":{}}"#),
        ("/api/v1/command", r#"{"type":"set_outputs","outputs":[]}"#),
        ("/api/v1/command", r#"{"type":"adjust_timer","delta_ms":99999999999}"#),
    ] {
        let status = http_post(handle.http_addr, path, body).await;
        assert_eq!(status, 400, "must reject {body} on {path}");
    }
    // Nothing leaked through to the engine channel.
    assert!(
        tokio::time::timeout(Duration::from_millis(200), cmd_rx.recv())
            .await
            .is_err(),
        "no command may reach the engine from rejected payloads"
    );
}

#[tokio::test]
async fn v1_routes_serve_state_and_commands() {
    let (handle, mut cmd_rx, snap_tx) = spawn_server(None, false).await;
    snap_tx.send(sample_snapshot()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (status, _) = http_get(handle.http_addr, "/api/v1/state", None).await;
    assert_eq!(status, 200);
    let status = http_post(handle.http_addr, "/api/v1/command", r#"{"type":"next_cue"}"#).await;
    assert_eq!(status, 202);
    let (cmd, _) = cmd_rx.recv().await.unwrap();
    assert!(matches!(cmd, Command::NextCue));
}

#[tokio::test]
async fn state_endpoint_serves_latest_snapshot() {
    let (handle, _cmd_rx, snap_tx) = spawn_server(None, false).await;
    let (status, _) = http_get(handle.http_addr, "/api/state", None).await;
    assert_eq!(status, 503, "no snapshot yet");

    snap_tx.send(sample_snapshot()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (status, body) = http_get(handle.http_addr, "/api/state", None).await;
    assert_eq!(status, 200);
    let snap: protimer_core::StateSnapshot = serde_json::from_str(body.trim()).unwrap();
    assert!(snap.timer.running);
}

#[tokio::test]
async fn pin_gates_http() {
    let (handle, _cmd_rx, snap_tx) = spawn_server(Some("1234".into()), false).await;
    snap_tx.send(sample_snapshot()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;

    let (status, _) = http_get(handle.http_addr, "/api/state", None).await;
    assert_eq!(status, 401);
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("9999")).await;
    assert_eq!(status, 401);
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("1234")).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn osc_datagram_reaches_engine_channel() {
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, true).await;
    let osc_addr = handle.osc_addr.unwrap();

    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let packet = rosc::encoder::encode(&rosc::OscPacket::Message(rosc::OscMessage {
        addr: "/protimer/cue/next".into(),
        args: vec![],
    }))
    .unwrap();
    socket.send_to(&packet, osc_addr).await.unwrap();

    let (cmd, source) =
        tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .expect("timed out waiting for OSC command")
            .unwrap();
    assert!(matches!(cmd, Command::NextCue));
    assert_eq!(source, CommandSource::Osc);
}

#[tokio::test]
async fn oversized_body_is_rejected() {
    // Regression for the 64KB body bound: a huge payload must be refused
    // before parsing and nothing may reach the engine.
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let big = format!(
        r#"{{"type":"set_message","text":"{}"}}"#,
        "x".repeat(100 * 1024)
    );
    let status = http_post(handle.http_addr, "/api/v1/command", &big).await;
    assert_eq!(status, 413, "payload too large");
    assert!(
        tokio::time::timeout(Duration::from_millis(200), cmd_rx.recv())
            .await
            .is_err()
    );
}
