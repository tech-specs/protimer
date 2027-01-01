//! Integration tests against a real bound server on an ephemeral port, with
//! fake engine channels — no Tauri, no engine, just the contract.

use hardout_core::{Command, CommandSource, Engine, Project, Segment};
use hardout_server::{start, AuthPolicy, CommandAck, RemoteRequest, ServerCfg};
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

fn test_cfg(pin: Option<String>, osc: bool) -> ServerCfg {
    ServerCfg {
        http_addr: "127.0.0.1:0".parse().unwrap(),
        osc_addr: osc.then(|| "127.0.0.1:0".parse().unwrap()),
        pin: pin.clone(),
        allow_open: pin.is_none(),
        auth: AuthPolicy::default(),
        auth_timeout: Duration::from_millis(300),
    }
}

async fn spawn_server(
    pin: Option<String>,
    osc: bool,
) -> (
    hardout_server::ServerHandle,
    mpsc::Receiver<RemoteRequest>,
    watch::Sender<Option<hardout_core::StateSnapshot>>,
) {
    spawn_server_with(test_cfg(pin, osc)).await
}

async fn spawn_server_with(
    cfg: ServerCfg,
) -> (
    hardout_server::ServerHandle,
    mpsc::Receiver<RemoteRequest>,
    watch::Sender<Option<hardout_core::StateSnapshot>>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let (snap_tx, _) = watch::channel(None);
    let handle = start(cfg, cmd_tx, snap_tx.clone()).await.unwrap();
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
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let pin_header = pin
        .map(|p| format!("X-HardOut-Pin: {p}\r\n"))
        .unwrap_or_default();
    let req =
        format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{pin_header}Connection: close\r\n\r\n");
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

async fn http_post(addr: std::net::SocketAddr, path: &str, body: &str) -> (u16, String) {
    http_post_from(addr, path, body, None).await
}

async fn http_post_from(
    addr: std::net::SocketAddr,
    path: &str,
    body: &str,
    origin: Option<&str>,
) -> (u16, String) {
    http_post_headers(addr, path, body, Some("localhost"), origin).await
}

async fn http_post_headers(
    addr: std::net::SocketAddr,
    path: &str,
    body: &str,
    host: Option<&str>,
    origin: Option<&str>,
) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let host = host.map(|h| format!("Host: {h}\r\n")).unwrap_or_default();
    let origin = origin
        .map(|o| format!("Origin: {o}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "POST {path} HTTP/1.1\r\n{host}{origin}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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
    let (handle, _cmd_rx, snap_tx) = spawn_server(Some("123456".into()), false).await;
    snap_tx.send_replace(Some(sample_snapshot()));
    tokio::time::sleep(Duration::from_millis(50)).await;

    let (status, _) = http_get(handle.http_addr, "/api/state", None).await;
    assert_eq!(status, 401);
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("999999")).await;
    assert_eq!(status, 401);
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("123456")).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn start_refuses_missing_pin_unless_allow_open() {
    let (cmd_tx, _cmd_rx) = mpsc::channel(1);
    let (snap_tx, _) = watch::channel(None);
    let err = start(
        ServerCfg {
            allow_open: false,
            ..test_cfg(None, false)
        },
        cmd_tx,
        snap_tx,
    )
    .await
    .err()
    .expect("missing PIN must refuse to start");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}

#[tokio::test]
async fn start_refuses_a_short_pin() {
    let (cmd_tx, _cmd_rx) = mpsc::channel(1);
    let (snap_tx, _) = watch::channel(None);
    let err = start(
        ServerCfg {
            pin: Some("12345".into()),
            allow_open: false,
            ..test_cfg(Some("12345".into()), false)
        },
        cmd_tx,
        snap_tx,
    )
    .await
    .err()
    .expect("short PIN must refuse to start");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}

#[tokio::test]
async fn failed_pin_attempts_lock_out_the_ip() {
    let (handle, _cmd_rx, snap_tx) = spawn_server_with(ServerCfg {
        pin: Some("123456".into()),
        allow_open: false,
        auth: AuthPolicy {
            max_failures: 2,
            base_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(2),
        },
        ..test_cfg(Some("123456".into()), false)
    })
    .await;
    snap_tx.send_replace(Some(sample_snapshot()));
    tokio::time::sleep(Duration::from_millis(50)).await;

    let (status, _) = http_get(handle.http_addr, "/api/state", Some("000000")).await;
    assert_eq!(status, 401);
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("111111")).await;
    assert_eq!(status, 401);
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("222222")).await;
    assert_eq!(status, 429);
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("123456")).await;
    assert_eq!(status, 429, "correct PIN is refused while locked");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("123456")).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn missing_pin_does_not_consume_attempt_budget() {
    let (handle, _cmd_rx, snap_tx) = spawn_server_with(ServerCfg {
        pin: Some("123456".into()),
        allow_open: false,
        auth: AuthPolicy {
            max_failures: 2,
            base_backoff: Duration::from_secs(30),
            max_backoff: Duration::from_secs(30),
        },
        ..test_cfg(Some("123456".into()), false)
    })
    .await;
    snap_tx.send_replace(Some(sample_snapshot()));
    tokio::time::sleep(Duration::from_millis(50)).await;
    for _ in 0..8 {
        let (status, _) = http_get(handle.http_addr, "/api/state", None).await;
        assert_eq!(status, 401);
    }
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("123456")).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn concurrent_http_pin_guesses_cannot_outrun_lockout() {
    let (handle, _cmd_rx, snap_tx) = spawn_server_with(ServerCfg {
        pin: Some("123456".into()),
        allow_open: false,
        auth: AuthPolicy {
            max_failures: 2,
            base_backoff: Duration::from_secs(30),
            max_backoff: Duration::from_secs(30),
        },
        ..test_cfg(Some("123456".into()), false)
    })
    .await;
    snap_tx.send_replace(Some(sample_snapshot()));
    tokio::time::sleep(Duration::from_millis(50)).await;

    let addr = handle.http_addr;
    let mut joins = Vec::new();
    for _ in 0..8 {
        joins.push(tokio::spawn(async move {
            http_get(addr, "/api/state", Some("000000")).await.0
        }));
    }
    let mut statuses = Vec::new();
    for join in joins {
        statuses.push(join.await.unwrap());
    }
    assert!(
        statuses.iter().all(|&s| s == 401 || s == 429),
        "burst must be denied or locked, got {statuses:?}"
    );
    assert!(
        statuses.iter().filter(|&&s| s == 401).count() <= 2,
        "at most max_failures guesses may land before lockout, got {statuses:?}"
    );
    let (status, _) = http_get(handle.http_addr, "/api/state", Some("123456")).await;
    assert_eq!(
        status, 429,
        "correct PIN is refused after a concurrent burst"
    );
}

#[tokio::test]
async fn osc_stays_off_unless_opted_in() {
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    assert!(
        handle.osc_addr.is_none(),
        "HTTP-only start must not bind OSC"
    );

    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let packet = rosc::encoder::encode(&rosc::OscPacket::Message(rosc::OscMessage {
        addr: "/hardout/display/blackout".into(),
        args: vec![rosc::OscType::Int(1)],
    }))
    .unwrap();
    let _ = socket.send_to(&packet, handle.http_addr).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(200), cmd_rx.recv())
            .await
            .is_err(),
        "OSC commands including blackout must not run when OSC is off"
    );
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

#[tokio::test]
async fn origin_without_host_is_rejected() {
    let (handle, cmd_rx, _snap_tx) = spawn_server(None, false).await;
    spawn_ack_engine(cmd_rx);
    let body = r#"{"type":"next_cue"}"#;
    for host in [None, Some("")] {
        let (status, _) = http_post_headers(
            handle.http_addr,
            "/api/v1/command",
            body,
            host,
            Some("http://evil.example"),
        )
        .await;
        assert_eq!(status, 403, "Origin with host {host:?} must be rejected");
    }
}

#[tokio::test]
async fn companion_request_with_no_origin_passes() {
    let (handle, cmd_rx, _snap_tx) = spawn_server(None, false).await;
    spawn_ack_engine(cmd_rx);
    let (status, _) = http_post_from(
        handle.http_addr,
        "/api/v1/command",
        r#"{"type":"next_cue"}"#,
        None,
    )
    .await;
    assert_eq!(status, 200, "no Origin (Companion) must still pass");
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

#[tokio::test]
async fn a_kept_open_connection_ends_with_the_server() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let mut stream = tokio::net::TcpStream::connect(handle.http_addr)
        .await
        .unwrap();
    // No `Connection: close`: the connection stays open for more requests.
    let get = "GET /none HTTP/1.1\r\nHost: localhost\r\n\r\n";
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

#[tokio::test]
async fn a_half_sent_command_does_not_outlive_the_server() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None, false).await;
    let addr = handle.http_addr;
    let body = r#"{"type":"next_cue"}"#;
    let request = format!(
        "POST /api/v1/command HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    // One stalls within the headers, the other within the body.
    let mut stalled = Vec::new();
    for sent in [20, request.len() - 5] {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(&request.as_bytes()[..sent]).await.unwrap();
        stalled.push((stream, sent));
    }
    tokio::time::sleep(Duration::from_millis(50)).await;

    handle.stop();
    tokio::time::sleep(Duration::from_millis(50)).await;
    tokio::net::TcpListener::bind(addr)
        .await
        .expect("the port is free for a restart");
    for (mut stream, sent) in stalled {
        let _ = stream.write_all(&request.as_bytes()[sent..]).await;
        let mut answer = Vec::new();
        let read = tokio::time::timeout(Duration::from_secs(1), stream.read_to_end(&mut answer));
        assert!(read.await.is_ok(), "still connected after {sent} bytes");
        assert!(cmd_rx.try_recv().is_err(), "still ran after {sent} bytes");
    }
}
