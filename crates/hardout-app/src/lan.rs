//! LAN control server lifecycle (Phase 2 surface): started from the operator
//! console, OFF by default, binds the closed venue network only.

use crate::runtime::dispatch_command;
use crate::state::AppState;
use hardout_core::ShowMode;
use hardout_server::{env_flag, parse_autostart_env, resolve_osc_addr};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize)]
pub struct LanStatus {
    pub running: bool,
    pub http_port: Option<u16>,
    pub osc_port: Option<u16>,
    pub osc_bind: Option<String>,
    pub pin_required: bool,
    pub autostart_approved: bool,
    /// Non-loopback IPv4 addresses the venue can reach this machine on.
    pub addresses: Vec<String>,
}

fn lan_addresses() -> Vec<String> {
    local_ip_address::list_afinet_netifas()
        .map(|ifas| {
            ifas.into_iter()
                .filter(|(_, ip)| ip.is_ipv4() && !ip.is_loopback())
                .map(|(_, ip)| ip.to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn autostart_flag_path(autosave_dir: &Path) -> PathBuf {
    autosave_dir
        .parent()
        .unwrap_or(autosave_dir)
        .join("lan_autostart_approved")
}

fn read_autostart_approved(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .is_some_and(|s| env_flag(Some(s.trim())))
}

fn status_from(state: &AppState) -> LanStatus {
    let autostart_approved = read_autostart_approved(&autostart_flag_path(&state.autosave_dir));
    let server = crate::state::relock(&state.lan_server);
    match server.as_ref() {
        Some(handle) => LanStatus {
            running: true,
            http_port: Some(handle.http_addr.port()),
            osc_port: handle.osc_addr.map(|a| a.port()),
            osc_bind: handle.osc_addr.map(|a| a.ip().to_string()),
            pin_required: *crate::state::relock(&state.lan_pin_required),
            autostart_approved,
            addresses: lan_addresses(),
        },
        None => LanStatus {
            running: false,
            http_port: None,
            osc_port: None,
            osc_bind: None,
            pin_required: false,
            autostart_approved,
            addresses: lan_addresses(),
        },
    }
}

#[tauri::command]
pub fn lan_status(state: tauri::State<AppState>) -> LanStatus {
    status_from(&state)
}

/// Persist operator consent for `HARDOUT_LAN_PORT` auto-start. The env var
/// alone is not enough; this file or `HARDOUT_LAN_AUTOSTART=1` is.
#[tauri::command]
pub fn set_lan_autostart_approved(
    window: tauri::WebviewWindow,
    app: AppHandle,
    approved: bool,
) -> Result<LanStatus, String> {
    crate::commands::require_control_window(&window)?;
    let state = app.state::<AppState>();
    let path = autostart_flag_path(&state.autosave_dir);
    if approved {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, "1\n").map_err(|e| e.to_string())?;
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(status_from(&state))
}

/// Headless/rack auto-start: `HARDOUT_LAN_PORT=4590` plus consent
/// (`HARDOUT_LAN_AUTOSTART=1` or the operator-console approval) and a PIN
/// of at least 6 digits (or `HARDOUT_LAN_ALLOW_OPEN=1`). OSC stays off
/// unless `HARDOUT_OSC_PORT` and `HARDOUT_OSC_BIND` are set; UDP cannot carry a PIN.
pub fn autostart_from_env(app: &AppHandle) {
    let persisted = {
        let state = app.state::<AppState>();
        read_autostart_approved(&autostart_flag_path(&state.autosave_dir))
    };
    let spec = match parse_autostart_env(|k| std::env::var(k).ok(), persisted) {
        Ok(Some(spec)) => spec,
        Ok(None) => return,
        Err(e) => {
            eprintln!("HARDOUT_LAN_PORT auto-start failed: {e}");
            return;
        }
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match start_lan_server_inner(
            app.clone(),
            spec.http_port,
            spec.osc_bind,
            spec.pin,
            spec.allow_open,
        )
        .await
        {
            Ok(status) => {
                use tauri::Emitter;
                let _ = app.emit(
                    "show-log",
                    format!(
                        "LAN server auto-started on port {} (env)",
                        status.http_port.unwrap_or(spec.http_port)
                    ),
                );
            }
            Err(e) => eprintln!("HARDOUT_LAN_PORT auto-start failed: {e}"),
        }
    });
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn start_lan_server(
    window: tauri::WebviewWindow,
    app: AppHandle,
    http_port: u16,
    osc_enabled: bool,
    osc_port: u16,
    osc_bind: Option<String>,
    pin: Option<String>,
    allow_open: bool,
) -> Result<LanStatus, String> {
    crate::commands::require_control_window(&window)?;
    drop(window);
    let osc_addr = resolve_osc_addr(osc_enabled, osc_bind.as_deref(), osc_port)?;
    start_lan_server_inner(app, http_port, osc_addr, pin, allow_open).await
}

/// Guard-free entry shared by the Tauri command (window-validated above) and
/// the headless env auto-start, which has no calling webview.
async fn start_lan_server_inner(
    app: AppHandle,
    http_port: u16,
    osc_addr: Option<std::net::SocketAddr>,
    pin: Option<String>,
    allow_open: bool,
) -> Result<LanStatus, String> {
    let state = app.state::<AppState>();
    if crate::state::relock(&state.engine).show_mode() == ShowMode::Show {
        return Err(
            "LAN bind changes blocked while Show Mode is armed — exit Show Mode first".into(),
        );
    }
    if crate::state::relock(&state.lan_server).is_some() {
        return Err("LAN server already running".into());
    }

    let cfg = hardout_server::ServerCfg::new(
        format!("0.0.0.0:{http_port}")
            .parse()
            .map_err(|e| format!("{e}"))?,
        osc_addr,
        pin,
        allow_open,
    )?;
    let pin_required = cfg.pin.is_some();

    // Remote commands funnel through the same dispatch as every other surface.
    // HTTP/WS requests carry a oneshot so the transport can return an
    // authoritative applied/rejected ack with the resulting snapshot seq.
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<hardout_server::RemoteRequest>(64);
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(req) = cmd_rx.recv().await {
                let result = dispatch_command(&app, req.command, req.source);
                if let Some(reply) = req.reply {
                    let ack = match result.rejected {
                        None => hardout_server::CommandAck::Applied {
                            id: req.id,
                            seq: result.seq,
                        },
                        Some(reason) => hardout_server::CommandAck::Rejected {
                            id: req.id,
                            reason,
                            seq: result.seq,
                        },
                    };
                    let _ = reply.send(ack);
                }
            }
        });
    }

    let handle = hardout_server::start(cfg, cmd_tx, state.snap_tx.clone())
        .await
        .map_err(|e| format!("failed to bind LAN server: {e}"))?;

    *crate::state::relock(&state.lan_pin_required) = pin_required;
    *crate::state::relock(&state.lan_server) = Some(handle);
    Ok(status_from(&state))
}

#[tauri::command]
pub fn stop_lan_server(window: tauri::WebviewWindow, app: AppHandle) -> Result<(), String> {
    crate::commands::require_control_window(&window)?;
    let state = app.state::<AppState>();
    if crate::state::relock(&state.engine).show_mode() == ShowMode::Show {
        return Err(
            "LAN bind changes blocked while Show Mode is armed — exit Show Mode first".into(),
        );
    }
    // Dropping the handle aborts the server tasks.
    crate::state::relock(&state.lan_server).take();
    *crate::state::relock(&state.lan_pin_required) = false;
    Ok(())
}
