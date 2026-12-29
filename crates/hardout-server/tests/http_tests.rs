//! Integration tests against a real bound server on an ephemeral port, with
//! fake engine channels — no Tauri, no engine, just the contract.

mod common;

use hardout_core::{Command, CommandSource, Engine, Project, Segment};
use hardout_server::{start, CommandAck, RemoteRequest, ServerCfg};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};

/// Drain remote requests and reply with synthetic applied acks (seq = 1).
fn spawn_ack_engine(mut cmd_rx: mpsc::Receiver<RemoteRequest>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(req) = cmd_rx.recv().await {
            if let Some(reply) = req.reply {
                let _ = reply.send(CommandAck::Applied { id: req.id, seq: 1 });
            }
        }
    })
}

async fn spawn_server(
    pin: Option<String>,
    osc: bool,
) -> (
    hardout_server::ServerHandle,
    mpsc::Receiver<RemoteRequest>,
    watch::Sender<Option<hardout_core::StateSnapshot>>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let (snap_tx, _) = watch::channel(None);
    let handle = start(
        ServerCfg {
            http_addr: "127.0.0.1:0".parse().unwrap(),
            osc_addr: osc.then(|| "127.0.0.1:0".parse().unwrap()),
            pin,
            crew_pin: None,
            auth_timeout: Duration::from_millis(300),
        },
        cmd_tx,
        snap_tx.clone(),
        watch::channel(None).0,
        common::fake_output(),
    )
    .await
    .unwrap();
    (handle, cmd_rx, snap_tx)
}

fn sample_snapshot() -> hardout_core::StateSnapshot {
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
    let raw = common::get_raw(addr, path, pin).await;
    let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (common::status(&raw), body)
}

async fn http_post(addr: std::net::SocketAddr, path: &str, body: &str) -> (u16, String) {
    http_post_from(addr, path, body, None).await
}

async fn http_post_from(
    addr: std::net::SocketAddr,
    path: &str,
    body: &str,
    origin: Option<&str>,
) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let origin = origin
        .map(|o| format!("Origin: {o}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\n{origin}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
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

#[tokio::test]
async fn remote_ui_is_served() {
    let (handle, _cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let (status, body) = http_get(handle.http_addr, "/", None).await;
    assert_eq!(status, 200);
    assert!(body.contains("HardOut Remote"));
}

#[tokio::test]
async fn command_post_awaits_engine_ack() {
    let (handle, cmd_rx, _snap_tx) = spawn_server(None, false).await;
    spawn_ack_engine(cmd_rx);
    let (status, body) = http_post(
        handle.http_addr,
        "/api/command",
        r#"{"id":"op-1","type":"adjust_timer","delta_ms":60000}"#,
    )
    .await;
    assert_eq!(status, 200, "body={body}");
    let ack: CommandAck = serde_json::from_str(body.trim()).unwrap();
    assert_eq!(
        ack,
        CommandAck::Applied {
            id: "op-1".into(),
            seq: 1
        }
    );
}

#[tokio::test]
async fn command_post_rejected_returns_conflict() {
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    tokio::spawn(async move {
        while let Some(req) = cmd_rx.recv().await {
            if let Some(reply) = req.reply {
                let _ = reply.send(CommandAck::Rejected {
                    id: req.id,
                    reason: "show mode: confirm required".into(),
                    seq: 7,
                });
            }
        }
    });
    let (status, body) = http_post(
        handle.http_addr,
        "/api/v1/command",
        r#"{"id":"r1","type":"reset_timer"}"#,
    )
    .await;
    assert_eq!(status, 409);
    let ack: CommandAck = serde_json::from_str(body.trim()).unwrap();
    assert_eq!(
        ack,
        CommandAck::Rejected {
            id: "r1".into(),
            reason: "show mode: confirm required".into(),
            seq: 7,
        }
    );
}

#[tokio::test]
async fn bad_command_is_rejected() {
    let (handle, _cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let (status, _) = http_post(handle.http_addr, "/api/command", r#"{"type":"nonsense"}"#).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn internal_commands_rejected_at_http_boundary() {
    // Document/config operations exist internally but must never be
    // reachable over the network (RemoteCommandV1 allowlist).
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    for (path, body) in [
        (
            "/api/command",
            r#"{"type":"set_rundown","rundown":{"segments":[]}}"#,
        ),
        ("/api/v1/command", r#"{"type":"load_project","project":{}}"#),
        ("/api/v1/command", r#"{"type":"set_outputs","outputs":[]}"#),
        (
            "/api/v1/command",
            r#"{"type":"adjust_timer","delta_ms":99999999999}"#,
        ),
    ] {
        let (status, _) = http_post(handle.http_addr, path, body).await;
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
    let (seen_tx, mut seen_rx) = mpsc::channel::<Command>(1);
    tokio::spawn(async move {
        while let Some(req) = cmd_rx.recv().await {
            let _ = seen_tx.send(req.command.clone()).await;
            if let Some(reply) = req.reply {
                let _ = reply.send(CommandAck::Applied { id: req.id, seq: 3 });
            }
        }
    });
    snap_tx.send_replace(Some(sample_snapshot()));
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (status, _) = http_get(handle.http_addr, "/api/v1/state", None).await;
    assert_eq!(status, 200);
    let (status, body) = http_post(
        handle.http_addr,
        "/api/v1/command",
        r#"{"type":"next_cue"}"#,
    )
    .await;
    assert_eq!(status, 200);
    let ack: CommandAck = serde_json::from_str(body.trim()).unwrap();
    assert!(matches!(ack, CommandAck::Applied { seq: 3, .. }));
    let cmd = seen_rx.recv().await.unwrap();
    assert!(matches!(cmd, Command::NextCue));
}

#[tokio::test]
async fn state_endpoint_serves_latest_snapshot() {
    let (handle, _cmd_rx, snap_tx) = spawn_server(None, false).await;
    let (status, _) = http_get(handle.http_addr, "/api/state", None).await;
    assert_eq!(status, 503, "no snapshot yet");

    snap_tx.send_replace(Some(sample_snapshot()));
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (status, body) = http_get(handle.http_addr, "/api/state", None).await;
    assert_eq!(status, 200);
    let snap: hardout_core::StateSnapshot = serde_json::from_str(body.trim()).unwrap();
    assert!(snap.timer.running);
}

#[tokio::test]
async fn pin_gates_http() {
    let (handle, _cmd_rx, snap_tx) = spawn_server(Some("1234".into()), false).await;
    snap_tx.send_replace(Some(sample_snapshot()));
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
        addr: "/hardout/cue/next".into(),
        args: vec![],
    }))
    .unwrap();
    socket.send_to(&packet, osc_addr).await.unwrap();

    let req = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
        .await
        .expect("timed out waiting for OSC command")
        .unwrap();
    assert!(matches!(req.command, Command::NextCue));
    assert_eq!(req.source, CommandSource::Osc);
    assert!(req.reply.is_none(), "OSC is fire-and-forget");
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
    let (status, _) = http_post(handle.http_addr, "/api/v1/command", &big).await;
    assert_eq!(status, 413, "payload too large");
    assert!(
        tokio::time::timeout(Duration::from_millis(200), cmd_rx.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn cross_origin_command_post_is_rejected() {
    // A web page on another site can POST here without a CORS preflight, so
    // with no PIN set the Origin check is all that stops it.
    let (handle, cmd_rx, _snap_tx) = spawn_server(None, false).await;
    spawn_ack_engine(cmd_rx);
    let body = r#"{"type":"next_cue"}"#;
    for (origin, want) in [
        (Some("http://evil.example"), 403),
        (Some("null"), 403),
        (Some("http://localhost"), 200),
        (None, 200),
    ] {
        let (status, _) = http_post_from(handle.http_addr, "/api/v1/command", body, origin).await;
        assert_eq!(status, want, "origin {origin:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn osc_listener_survives_a_deeply_nested_bundle() {
    // Sized to fit macOS's 9216-byte limit on sending a datagram; the unit test
    // in osc.rs covers the full depth.
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, true).await;
    let osc_addr = handle.osc_addr.unwrap();
    let nest = |levels: usize| {
        let start = rosc::OscPacket::Message(rosc::OscMessage {
            addr: "/hardout/timer/start".into(),
            args: vec![],
        });
        let mut packet = rosc::encoder::encode(&start).unwrap();
        for _ in 0..levels {
            let mut outer = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec();
            outer.extend((packet.len() as u32).to_be_bytes());
            outer.extend(&packet);
            packet = outer;
        }
        packet
    };
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    socket.send_to(&nest(400), osc_addr).await.unwrap();
    // Still listening, and ordinary bundles still work.
    socket.send_to(&nest(2), osc_addr).await.unwrap();
    let req = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
        .await
        .expect("listener must survive the hostile datagram")
        .unwrap();
    assert!(matches!(req.command, Command::StartTimer));
}

/// A server whose crew channel already holds a one-item rundown.
async fn spawn_crew_server(
    pin: Option<&str>,
    crew_pin: Option<&str>,
) -> std::io::Result<(hardout_server::ServerHandle, mpsc::Receiver<RemoteRequest>)> {
    let mut segment = Segment::new("Keynote <b>", Duration::from_secs(600));
    segment.notes = "PRIVATE NOTE".into();
    let mut project = Project::default();
    project.rundown.segments.push(segment);
    let mut engine = Engine::new(project);
    let now = Instant::now();
    engine.apply(Command::StartTimer, now);
    let view = engine.crew_view(now, Some(9 * 3_600_000));

    let mut cfg = ServerCfg::new(
        "127.0.0.1:0".parse().unwrap(),
        None,
        pin.map(str::to_string),
    );
    cfg.crew_pin = crew_pin.map(str::to_string);
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let snap_tx = watch::channel(Some(sample_snapshot())).0;
    let handle = start(
        cfg,
        cmd_tx,
        snap_tx,
        watch::channel(Some(view)).0,
        common::fake_output(),
    )
    .await?;
    Ok((handle, cmd_rx))
}

#[tokio::test]
async fn crew_page_and_view_are_served() {
    let (handle, _cmd_rx) = spawn_crew_server(None, None).await.unwrap();
    let (status, page) = http_get(handle.http_addr, "/crew", None).await;
    assert_eq!(status, 200);
    assert!(page.contains("HardOut Crew"));
    let (status, body) = http_get(handle.http_addr, "/api/v1/crew", None).await;
    assert_eq!(status, 200);
    let view: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(view["items"][0]["title"], "Keynote <b>");
    assert_eq!(view["items"][0]["status"], "live");
    assert_eq!(view["items"][0]["expected_end_ms"], 9 * 3_600_000 + 600_000);
    assert!(!body.contains("PRIVATE NOTE"), "notes are the operator's");
}

#[tokio::test]
async fn crew_view_is_unavailable_before_the_first_update() {
    let (handle, _cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let (status, _) = http_get(handle.http_addr, "/api/v1/crew", None).await;
    assert_eq!(status, 503);
}

#[tokio::test]
async fn crew_pin_opens_the_crew_view_and_nothing_else() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let (handle, mut cmd_rx) = spawn_crew_server(Some("1234"), Some("5678")).await.unwrap();
    let addr = handle.http_addr;
    assert!(handle.crew_pin_set);
    for (pin, want) in [
        (Some("5678"), 200),
        (Some("1234"), 200),
        (Some("0000"), 401),
        (None, 401),
    ] {
        let (status, _) = http_get(addr, "/api/v1/crew", pin).await;
        assert_eq!(status, want, "crew view with {pin:?}");
    }
    for path in ["/api/v1/state", "/api/state"] {
        assert_eq!(http_get(addr, path, Some("5678")).await.0, 401, "{path}");
    }

    // Commands: refused over HTTP and over an authenticating WebSocket.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let body = r#"{"type":"next_cue"}"#;
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST /api/v1/command HTTP/1.1\r\nHost: localhost\r\nX-HardOut-Pin: 5678\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 401"), "{reply}");

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws/v1"))
        .await
        .unwrap();
    let first = ws.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(first.contains("auth_required"));
    ws.send(Message::Text(
        r#"{"type":"authenticate","pin":"5678"}"#.into(),
    ))
    .await
    .unwrap();
    let second = ws.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(second.contains("auth_failed"), "{second}");
    assert!(cmd_rx.try_recv().is_err(), "no command may get through");
}

#[tokio::test]
async fn a_crew_pin_that_would_give_away_control_is_refused() {
    for (pin, crew) in [(None, "5678"), (Some("1234"), "1234")] {
        let err = spawn_crew_server(pin, Some(crew)).await.err().unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }
}

#[tokio::test]
async fn a_kept_open_connection_ends_with_the_server() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let mut stream = tokio::net::TcpStream::connect(handle.http_addr)
        .await
        .unwrap();
    // No `Connection: close`: the connection stays open for more requests.
    let get = "GET /assets/none HTTP/1.1\r\nHost: localhost\r\n\r\n";
    stream.write_all(get.as_bytes()).await.unwrap();
    let mut buf = [0u8; 1024];
    assert!(stream.read(&mut buf).await.unwrap() > 0);

    handle.stop();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let body = r#"{"type":"next_cue"}"#;
    let post = format!(
        "POST /api/v1/command HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(post.as_bytes()).await;
    assert!(matches!(stream.read(&mut buf).await, Ok(0) | Err(_)));
    assert!(cmd_rx.try_recv().is_err(), "still in control");
    assert!(
        tokio::net::TcpStream::connect(handle.http_addr)
            .await
            .is_err(),
        "still listening"
    );
}
