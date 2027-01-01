//! WebSocket auth-handshake + command-ack contract tests against a real
//! bound server. Protocol: auth_required -> authenticate(pin) ->
//! authenticated/auth_failed. No snapshots and no command processing before
//! authentication. Post-auth commands receive `{"type":"ack",...}`.

use futures_util::{SinkExt, StreamExt};
use hardout_core::{Command, CommandSource, Engine, Project, Segment};
use hardout_server::{start, AuthPolicy, CommandAck, RemoteRequest, ServerCfg, ServerHandle};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn spawn_ack_engine(mut cmd_rx: mpsc::Receiver<RemoteRequest>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(req) = cmd_rx.recv().await {
            if let Some(reply) = req.reply {
                let _ = reply.send(CommandAck::Applied {
                    id: req.id,
                    seq: 42,
                });
            }
        }
    })
}

async fn spawn_server(
    pin: Option<String>,
) -> (
    ServerHandle,
    mpsc::Receiver<RemoteRequest>,
    watch::Sender<Option<hardout_core::StateSnapshot>>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel(64);
    let (snap_tx, _) = watch::channel(None);
    let handle = start(
        ServerCfg {
            http_addr: "127.0.0.1:0".parse().unwrap(),
            osc_addr: None,
            pin: pin.clone(),
            allow_open: pin.is_none(),
            auth: AuthPolicy::default(),
            auth_timeout: Duration::from_millis(300),
        },
        cmd_tx,
        snap_tx.clone(),
    )
    .await
    .unwrap();
    (handle, cmd_rx, snap_tx)
}

async fn ws_connect(handle: &ServerHandle) -> WsStream {
    let url = format!("ws://{}/ws/v1", handle.http_addr);
    let (stream, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    stream
}

async fn next_json(ws: &mut WsStream) -> Option<serde_json::Value> {
    loop {
        match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                return serde_json::from_str(&text).ok();
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => return None,
            Ok(Some(Ok(_))) => continue,
            Ok(Some(Err(_))) | Err(_) => return None,
        }
    }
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

#[tokio::test]
async fn no_pin_authenticates_immediately_and_streams() {
    let (handle, _cmd_rx, snap_tx) = spawn_server(None).await;
    let mut ws = ws_connect(&handle).await;
    let first = next_json(&mut ws).await.unwrap();
    assert_eq!(first["type"], "authenticated");

    snap_tx.send_replace(Some(sample_snapshot()));
    let snap = next_json(&mut ws).await.unwrap();
    assert!(snap["seq"].is_number(), "snapshot flows after auth");
}

#[tokio::test]
async fn pin_flow_good_pin_and_command_ack() {
    let (handle, cmd_rx, snap_tx) = spawn_server(Some("123456".into())).await;
    spawn_ack_engine(cmd_rx);
    let mut ws = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "auth_required");

    ws.send(Message::Text(
        r#"{"type":"authenticate","pin":"123456"}"#.into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "authenticated");

    // Commands receive an authoritative ack; snapshots still flow.
    ws.send(Message::Text(r#"{"id":"ws-1","type":"next_cue"}"#.into()))
        .await
        .unwrap();
    let ack = next_json(&mut ws).await.unwrap();
    assert_eq!(ack["type"], "ack");
    assert_eq!(ack["status"], "applied");
    assert_eq!(ack["id"], "ws-1");
    assert_eq!(ack["seq"], 42);

    snap_tx.send_replace(Some(sample_snapshot()));
    assert!(next_json(&mut ws).await.unwrap()["seq"].is_number());
}

#[tokio::test]
async fn bad_pin_gets_auth_failed_and_close() {
    let (handle, _cmd_rx, _snap_tx) = spawn_server(Some("123456".into())).await;
    let mut ws = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "auth_required");
    ws.send(Message::Text(
        r#"{"type":"authenticate","pin":"9999"}"#.into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "auth_failed");
    assert!(
        next_json(&mut ws).await.is_none(),
        "socket closes after failure"
    );
}

#[tokio::test]
async fn no_state_leaks_and_no_commands_before_auth() {
    let (handle, mut cmd_rx, snap_tx) = spawn_server(Some("123456".into())).await;
    // A snapshot exists before the client connects.
    snap_tx.send_replace(Some(sample_snapshot()));
    tokio::time::sleep(Duration::from_millis(50)).await;

    let mut ws = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "auth_required");

    // Try to issue a command INSTEAD of authenticating.
    ws.send(Message::Text(r#"{"type":"next_cue"}"#.into()))
        .await
        .unwrap();
    // Live snapshots broadcast while unauthenticated must not reach us either.
    snap_tx.send_replace(Some(sample_snapshot()));

    // The only thing we may see is auth_failed followed by close — never a
    // snapshot (nothing with a seq), and no command reaches the engine.
    while let Some(msg) = next_json(&mut ws).await {
        assert!(
            msg["seq"].is_null(),
            "pre-auth client must never receive a snapshot: {msg}"
        );
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(200), cmd_rx.recv())
            .await
            .is_err(),
        "pre-auth command must not reach the engine"
    );
}

#[tokio::test]
async fn silent_client_times_out() {
    let (handle, _cmd_rx, _snap_tx) = spawn_server(Some("123456".into())).await;
    let mut ws = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "auth_required");
    // Say nothing; auth_timeout (300ms in tests) closes us out.
    let started = Instant::now();
    while next_json(&mut ws).await.is_some() {}
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn header_preauth_still_works_for_programmatic_clients() {
    let (handle, cmd_rx, _snap_tx) = spawn_server(Some("123456".into())).await;
    spawn_ack_engine(cmd_rx);
    let url = format!("ws://{}/ws/v1", handle.http_addr);
    let mut request =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(
            url.as_str(),
        )
        .unwrap();
    request
        .headers_mut()
        .insert("x-hardout-pin", "123456".parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "authenticated");
    ws.send(Message::Text(r#"{"type":"flash_displays"}"#.into()))
        .await
        .unwrap();
    let ack = next_json(&mut ws).await.unwrap();
    assert_eq!(ack["type"], "ack");
    assert_eq!(ack["status"], "applied");
}

#[tokio::test]
async fn reconnect_after_failure_can_succeed() {
    let (handle, _cmd_rx, _snap_tx) = spawn_server(Some("123456".into())).await;
    // First attempt fails.
    let mut ws = ws_connect(&handle).await;
    next_json(&mut ws).await;
    ws.send(Message::Text(r#"{"type":"authenticate","pin":"0"}"#.into()))
        .await
        .unwrap();
    while next_json(&mut ws).await.is_some() {}
    // Fresh connection with the right PIN succeeds.
    let mut ws2 = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws2).await.unwrap()["type"], "auth_required");
    ws2.send(Message::Text(
        r#"{"type":"authenticate","pin":"123456"}"#.into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws2).await.unwrap()["type"], "authenticated");
}

#[tokio::test]
async fn failed_ws_pin_attempts_lock_out_the_ip() {
    let (cmd_tx, _cmd_rx) = mpsc::channel(64);
    let (snap_tx, _) = watch::channel(None);
    let handle = start(
        ServerCfg {
            http_addr: "127.0.0.1:0".parse().unwrap(),
            osc_addr: None,
            pin: Some("123456".into()),
            allow_open: false,
            auth: AuthPolicy {
                max_failures: 2,
                base_backoff: Duration::from_millis(250),
                max_backoff: Duration::from_secs(2),
            },
            auth_timeout: Duration::from_millis(300),
        },
        cmd_tx,
        snap_tx,
    )
    .await
    .unwrap();

    for bad in ["000000", "111111"] {
        let mut ws = ws_connect(&handle).await;
        assert_eq!(next_json(&mut ws).await.unwrap()["type"], "auth_required");
        ws.send(Message::Text(
            format!(r#"{{"type":"authenticate","pin":"{bad}"}}"#).into(),
        ))
        .await
        .unwrap();
        assert_eq!(next_json(&mut ws).await.unwrap()["type"], "auth_failed");
        while next_json(&mut ws).await.is_some() {}
    }

    let url = format!("ws://{}/ws/v1", handle.http_addr);
    let err = tokio_tungstenite::connect_async(&url)
        .await
        .expect_err("lockout must refuse the upgrade");
    let msg = err.to_string();
    assert!(
        msg.contains("429") || msg.to_ascii_lowercase().contains("too many"),
        "unexpected connect error: {msg}"
    );

    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut ws = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "auth_required");
    ws.send(Message::Text(
        r#"{"type":"authenticate","pin":"123456"}"#.into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "authenticated");
}

#[tokio::test]
async fn wrong_ws_header_pin_counts_toward_lockout() {
    let (cmd_tx, _cmd_rx) = mpsc::channel(64);
    let (snap_tx, _) = watch::channel(None);
    let handle = start(
        ServerCfg {
            http_addr: "127.0.0.1:0".parse().unwrap(),
            osc_addr: None,
            pin: Some("123456".into()),
            allow_open: false,
            auth: AuthPolicy {
                max_failures: 2,
                base_backoff: Duration::from_secs(30),
                max_backoff: Duration::from_secs(30),
            },
            auth_timeout: Duration::from_millis(300),
        },
        cmd_tx,
        snap_tx,
    )
    .await
    .unwrap();

    for bad in ["000000", "111111"] {
        let url = format!("ws://{}/ws/v1", handle.http_addr);
        let mut request =
            tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(
                url.as_str(),
            )
            .unwrap();
        request
            .headers_mut()
            .insert("x-hardout-pin", bad.parse().unwrap());
        let err = tokio_tungstenite::connect_async(request)
            .await
            .expect_err("wrong header PIN must not upgrade");
        let msg = err.to_string();
        assert!(
            msg.contains("401") || msg.to_ascii_lowercase().contains("pin"),
            "unexpected connect error: {msg}"
        );
    }

    let url = format!("ws://{}/ws/v1", handle.http_addr);
    let err = tokio_tungstenite::connect_async(&url)
        .await
        .expect_err("lockout must refuse the upgrade after header guesses");
    let msg = err.to_string();
    assert!(
        msg.contains("429") || msg.to_ascii_lowercase().contains("too many"),
        "unexpected connect error: {msg}"
    );
}

#[tokio::test]
async fn ws_watch_delivers_latest_not_backlog() {
    // Slow clients must not replay a queue of stale 100 ms frames: after a
    // burst of updates, the next observed snapshot is the newest only.
    let (handle, _cmd_rx, snap_tx) = spawn_server(None).await;
    let mut ws = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "authenticated");

    let mut project = Project::default();
    project
        .rundown
        .segments
        .push(Segment::new("Only", Duration::from_secs(60)));
    let mut engine = Engine::new(project);
    let now = Instant::now();
    engine.apply(Command::StartTimer, now);

    // Burst many updates without giving the client time to drain.
    let mut last_seq = 0u64;
    for i in 0..20 {
        let snap = engine.snapshot(now + Duration::from_millis(i * 100), 1_000_000 + i);
        last_seq = snap.seq;
        snap_tx.send_replace(Some(snap));
    }
    // Brief pause so the WS task can observe the final watch value.
    tokio::time::sleep(Duration::from_millis(50)).await;

    let observed = next_json(&mut ws).await.unwrap();
    assert_eq!(
        observed["seq"].as_u64().unwrap(),
        last_seq,
        "client must land on the latest seq, not an intermediate frame"
    );
    // No further queued snapshots should follow without a new send.
    assert!(
        tokio::time::timeout(Duration::from_millis(150), next_json(&mut ws))
            .await
            .is_err(),
        "watch must not leave a backlog after the latest frame"
    );
}

#[tokio::test]
async fn ws_rejected_ack_surfaces_engine_reason() {
    let (handle, mut cmd_rx, _snap_tx) = spawn_server(None).await;
    tokio::spawn(async move {
        while let Some(req) = cmd_rx.recv().await {
            assert_eq!(req.source, CommandSource::WebSocket);
            if let Some(reply) = req.reply {
                let _ = reply.send(CommandAck::Rejected {
                    id: req.id,
                    reason: "show mode blocks structural edits".into(),
                    seq: 9,
                });
            }
        }
    });
    let mut ws = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "authenticated");
    ws.send(Message::Text(r#"{"id":"x","type":"pause_all"}"#.into()))
        .await
        .unwrap();
    let ack = next_json(&mut ws).await.unwrap();
    assert_eq!(ack["type"], "ack");
    assert_eq!(ack["status"], "rejected");
    assert_eq!(ack["reason"], "show mode blocks structural edits");
    assert_eq!(ack["seq"], 9);
}

#[tokio::test]
async fn stopping_the_server_cuts_off_connected_clients() {
    let (handle, mut cmd_rx, snap_tx) = spawn_server(None).await;
    let mut ws = ws_connect(&handle).await;
    assert_eq!(next_json(&mut ws).await.unwrap()["type"], "authenticated");

    handle.stop();
    tokio::time::sleep(Duration::from_millis(100)).await;

    let _ = ws
        .send(Message::Text(r#"{"type":"next_cue"}"#.into()))
        .await;
    snap_tx.send_replace(Some(sample_snapshot()));
    assert!(next_json(&mut ws).await.is_none(), "still fed");
    assert!(cmd_rx.try_recv().is_err(), "still in control");
}
