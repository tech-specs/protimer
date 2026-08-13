//! LAN control server lifecycle (Phase 2 surface): started from the operator
//! console, OFF by default, binds the closed venue network only.

use crate::runtime::dispatch_command;
use crate::state::AppState;
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize)]
pub struct LanStatus {
    pub running: bool,
    pub http_port: Option<u16>,
    pub osc_port: Option<u16>,
    pub pin_required: bool,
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

#[tauri::command]
pub fn lan_status(state: tauri::State<AppState>) -> LanStatus {
    let server = state.lan_server.lock().unwrap();
    match server.as_ref() {
        Some(handle) => LanStatus {
            running: true,
            http_port: Some(handle.http_addr.port()),
            osc_port: handle.osc_addr.map(|a| a.port()),
            pin_required: false, // reported by start; not stored on the handle
            addresses: lan_addresses(),
        },
        None => LanStatus {
            running: false,
            http_port: None,
            osc_port: None,
            pin_required: false,
            addresses: lan_addresses(),
        },
    }
}

#[tauri::command]
pub async fn start_lan_server(
    app: AppHandle,
    http_port: u16,
    osc_enabled: bool,
    osc_port: u16,
    pin: Option<String>,
) -> Result<LanStatus, String> {
    let state = app.state::<AppState>();
    if state.lan_server.lock().unwrap().is_some() {
        return Err("LAN server already running".into());
    }
    let pin = pin.filter(|p| !p.trim().is_empty());
    let pin_required = pin.is_some();

    // Remote commands funnel through the same dispatch as every other surface.
    let (cmd_tx, mut cmd_rx) = mpsc::channel(64);
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            while let Some((cmd, source)) = cmd_rx.recv().await {
                dispatch_command(&app, cmd, source);
            }
        });
    }

    let cfg = protimer_server::ServerCfg {
        http_addr: format!("0.0.0.0:{http_port}").parse().map_err(|e| format!("{e}"))?,
        osc_addr: osc_enabled
            .then(|| format!("0.0.0.0:{osc_port}").parse())
            .transpose()
            .map_err(|e| format!("{e}"))?,
        pin,
    };
    let handle = protimer_server::start(cfg, cmd_tx, state.snap_tx.clone())
        .await
        .map_err(|e| format!("failed to bind LAN server: {e}"))?;

    let status = LanStatus {
        running: true,
        http_port: Some(handle.http_addr.port()),
        osc_port: handle.osc_addr.map(|a| a.port()),
        pin_required,
        addresses: lan_addresses(),
    };
    *state.lan_server.lock().unwrap() = Some(handle);
    Ok(status)
}

#[tauri::command]
pub fn stop_lan_server(state: tauri::State<AppState>) {
    // Dropping the handle aborts the server tasks.
    state.lan_server.lock().unwrap().take();
}
