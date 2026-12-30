//! LAN control server lifecycle (Phase 2 surface): started from the operator
//! console, OFF by default, binds the closed venue network only.

use crate::runtime::dispatch_command;
use crate::state::AppState;
use hardout_core::ShowMode;
use hardout_server::output::{File, Looks, OutputSource};
use hardout_server::RecoveryFeed;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;

/// How to start the server. Blank PINs count as not set.
#[derive(Deserialize)]
pub struct LanConfig {
    http_port: u16,
    /// `None` leaves OSC off.
    osc_port: Option<u16>,
    pin: Option<String>,
    lead_pin: Option<String>,
    crew_pin: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LanStatus {
    pub running: bool,
    pub http_port: Option<u16>,
    pub osc_port: Option<u16>,
    pub pin_required: bool,
    /// A separate PIN is set for a show lead.
    pub lead_pin_set: bool,
    /// A separate PIN is set that opens only the view-only pages.
    pub crew_pin_set: bool,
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

/// Feeds the browser output from the running show.
struct AppOutput(AppHandle);

impl OutputSource for AppOutput {
    fn ui_file(&self, path: &str) -> Option<File> {
        let asset = self.0.asset_resolver().get(path.to_string())?;
        Some(File {
            bytes: asset.bytes,
            mime: asset.mime_type,
        })
    }

    fn show_image(&self, id: &str) -> Option<File> {
        let state = self.0.state::<AppState>();
        let bytes = crate::state::relock(&state.assets).get(id)?.clone();
        Some(File {
            mime: crate::mime_for(&bytes).to_string(),
            bytes,
        })
    }

    fn looks(&self) -> Looks {
        let state = self.0.state::<AppState>();
        let engine = crate::state::relock(&state.engine);
        Looks {
            theme: engine.project().theme.clone(),
            layouts: engine.project().all_layouts(),
        }
    }
}

#[tauri::command]
pub fn lan_status(state: tauri::State<AppState>) -> LanStatus {
    let server = crate::state::relock(&state.lan_server);
    match server.as_ref() {
        Some(handle) => LanStatus {
            running: true,
            http_port: Some(handle.http_addr.port()),
            osc_port: handle.osc_addr.map(|a| a.port()),
            pin_required: *crate::state::relock(&state.lan_pin_required),
            lead_pin_set: handle.lead_pin_set,
            crew_pin_set: handle.crew_pin_set,
            addresses: lan_addresses(),
        },
        None => LanStatus {
            running: false,
            http_port: None,
            osc_port: None,
            pin_required: false,
            lead_pin_set: false,
            crew_pin_set: false,
            addresses: lan_addresses(),
        },
    }
}

/// Headless/rack auto-start: `HARDOUT_LAN_PORT=4590 [HARDOUT_OSC_PORT=4591]
/// [HARDOUT_LAN_PIN=1234] [HARDOUT_LAN_LEAD_PIN=3456]
/// [HARDOUT_LAN_CREW_PIN=5678]` starts the LAN server at launch — for show
/// machines that must always expose control without operator interaction.
pub fn autostart_from_env(app: &AppHandle) {
    let Some(http_port) = std::env::var("HARDOUT_LAN_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
    else {
        return;
    };
    let config = LanConfig {
        http_port,
        osc_port: std::env::var("HARDOUT_OSC_PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok()),
        pin: std::env::var("HARDOUT_LAN_PIN").ok(),
        lead_pin: std::env::var("HARDOUT_LAN_LEAD_PIN").ok(),
        crew_pin: std::env::var("HARDOUT_LAN_CREW_PIN").ok(),
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match start_lan_server_inner(app.clone(), config).await {
            Ok(status) => {
                use tauri::Emitter;
                let _ = app.emit(
                    "show-log",
                    format!(
                        "LAN server auto-started on port {} (env)",
                        status.http_port.unwrap_or(http_port)
                    ),
                );
            }
            Err(e) => eprintln!("HARDOUT_LAN_PORT auto-start failed: {e}"),
        }
    });
}

#[tauri::command]
pub async fn start_lan_server(
    window: tauri::WebviewWindow,
    app: AppHandle,
    config: LanConfig,
) -> Result<LanStatus, String> {
    crate::commands::require_control_window(&window)?;
    drop(window);
    start_lan_server_inner(app, config).await
}

/// Guard-free entry shared by the Tauri command (window-validated above) and
/// the headless env auto-start, which has no calling webview.
async fn start_lan_server_inner(app: AppHandle, config: LanConfig) -> Result<LanStatus, String> {
    let state = app.state::<AppState>();
    if crate::state::relock(&state.engine).show_mode() == ShowMode::Show {
        return Err(
            "LAN bind changes blocked while Show Mode is armed — exit Show Mode first".into(),
        );
    }
    if crate::state::relock(&state.lan_server).is_some() {
        return Err("LAN server already running".into());
    }
    let set = |pin: Option<String>| pin.filter(|p| !p.trim().is_empty());
    let mut cfg = hardout_server::ServerCfg::new(
        ([0, 0, 0, 0], config.http_port).into(),
        config.osc_port.map(|port| ([0, 0, 0, 0], port).into()),
        set(config.pin),
    );
    cfg.lead_pin = set(config.lead_pin);
    cfg.crew_pin = set(config.crew_pin);
    cfg.check_pins()?;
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

    let recovery = RecoveryFeed {
        latest: state.recovery_tx.clone(),
        preview: {
            let app = app.clone();
            Arc::new(move |cuts| crate::runtime::preview_cuts(&app.state::<AppState>(), cuts))
        },
    };
    let handle = hardout_server::start(
        cfg,
        cmd_tx,
        state.snap_tx.clone(),
        state.crew_tx.clone(),
        recovery,
        Arc::new(AppOutput(app.clone())),
    )
    .await
    .map_err(|e| format!("failed to bind LAN server: {e}"))?;

    *crate::state::relock(&state.lan_pin_required) = pin_required;
    *crate::state::relock(&state.lan_server) = Some(handle);
    Ok(lan_status(app.state()))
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
