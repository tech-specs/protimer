//! Output (display) window lifecycle: creation on target monitors,
//! fullscreen/kiosk behavior, hotplug polling, identify.

use crate::state::AppState;
use protimer_core::{Command, CommandSource, MonitorRef};
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Debug, Clone, Serialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: Option<String>,
    pub position: (i32, i32),
    pub size: (u32, u32),
    pub scale: f64,
    pub is_primary: bool,
    pub in_use_by: Option<String>,
}

pub fn is_display_window(label: &str) -> bool {
    label.starts_with("display-")
}

pub fn list_monitors(app: &AppHandle) -> Vec<MonitorInfo> {
    let primary = app.primary_monitor().ok().flatten();
    let primary_pos = primary.as_ref().map(|m| (m.position().x, m.position().y));
    let windows = app.webview_windows();

    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(index, m)| {
            let position = (m.position().x, m.position().y);
            let in_use_by = windows
                .iter()
                .filter(|(label, _)| is_display_window(label))
                .find(|(_, w)| {
                    w.outer_position()
                        .map(|p| {
                            let size = m.size();
                            p.x >= position.0
                                && p.y >= position.1
                                && p.x < position.0 + size.width as i32
                                && p.y < position.1 + size.height as i32
                        })
                        .unwrap_or(false)
                })
                .map(|(label, _)| label.clone());
            MonitorInfo {
                index,
                name: m.name().cloned(),
                position,
                size: (m.size().width, m.size().height),
                scale: m.scale_factor(),
                is_primary: primary_pos == Some(position),
                in_use_by,
            }
        })
        .collect()
}

/// Choose a monitor for an output: explicit index wins, then the project's
/// saved MonitorRef (name, then position — projectors lie about names),
/// then any monitor without a display window, preferring non-primary.
fn pick_monitor(
    monitors: &[MonitorInfo],
    explicit: Option<usize>,
    saved: Option<&MonitorRef>,
) -> Option<usize> {
    if let Some(i) = explicit {
        return monitors.get(i).map(|m| m.index);
    }
    if let Some(saved) = saved {
        if let Some(name) = &saved.name {
            if let Some(m) = monitors.iter().find(|m| m.name.as_ref() == Some(name)) {
                return Some(m.index);
            }
        }
        if let Some(m) = monitors.iter().find(|m| m.position == saved.position) {
            return Some(m.index);
        }
    }
    monitors
        .iter()
        .filter(|m| m.in_use_by.is_none())
        .max_by_key(|m| !m.is_primary)
        .map(|m| m.index)
        .or(if monitors.is_empty() { None } else { Some(0) })
}

pub fn open_output(
    app: &AppHandle,
    window_id: &str,
    monitor_index: Option<usize>,
) -> Result<(), String> {
    if !is_display_window(window_id) {
        return Err(format!("not an output window id: {window_id}"));
    }
    // Already open: refocus/reposition instead of duplicating.
    if let Some(existing) = app.get_webview_window(window_id) {
        let _ = existing.show();
        return Ok(());
    }

    let state = app.state::<AppState>();
    let saved_ref = {
        let engine = crate::state::relock(&state.engine);
        engine
            .project()
            .outputs
            .iter()
            .find(|o| o.window_id == window_id)
            .and_then(|o| o.monitor.clone())
    };
    let monitors = list_monitors(app);
    let chosen = pick_monitor(&monitors, monitor_index, saved_ref.as_ref())
        .ok_or_else(|| "no monitors detected".to_string())?;
    let monitor = &monitors[chosen];

    let url = format!("display.html?window={window_id}");
    let window = WebviewWindowBuilder::new(app, window_id, WebviewUrl::App(url.into()))
        .title(format!("ProTimer Output — {window_id}"))
        .decorations(false)
        // Shown by `display_ready` after the first real frame renders —
        // never a white flash on a confidence monitor.
        .visible(false)
        .position(monitor.position.0 as f64, monitor.position.1 as f64)
        .inner_size(
            monitor.size.0 as f64 / monitor.scale,
            monitor.size.1 as f64 / monitor.scale,
        )
        .build()
        .map_err(|e| e.to_string())?;

    // macOS: simple (pre-Spaces) fullscreen — native fullscreen animates into
    // its own Space and reveals the menu bar on mouse-to-top; both are
    // unacceptable on stage.
    #[cfg(target_os = "macos")]
    let _ = window.set_simple_fullscreen(true);
    #[cfg(not(target_os = "macos"))]
    let _ = window.set_fullscreen(true);

    // Persist the monitor binding in the project so reopening lands on the
    // same physical display.
    let mref = MonitorRef {
        name: monitor.name.clone(),
        position: monitor.position,
        size: monitor.size,
    };
    let outputs = {
        let engine = crate::state::relock(&state.engine);
        let mut outputs = engine.project().outputs.clone();
        if let Some(out) = outputs.iter_mut().find(|o| o.window_id == window_id) {
            out.monitor = Some(mref);
        } else {
            outputs.push(protimer_core::OutputConfig {
                window_id: window_id.to_string(),
                monitor: Some(mref),
                layout_id: "builtin.stage".to_string(),
            });
        }
        outputs
    };
    crate::runtime::dispatch_command(
        app,
        Command::SetOutputs { outputs },
        CommandSource::System,
    );
    Ok(())
}

pub fn close_output(app: &AppHandle, window_id: &str) {
    if let Some(window) = app.get_webview_window(window_id) {
        // Destroy (not close): close is intercepted for stray-Alt-F4 safety.
        let _ = window.destroy();
    }
}

pub fn identify_outputs(app: &AppHandle) {
    for (label, _window) in app
        .webview_windows()
        .iter()
        .filter(|(label, _)| is_display_window(label))
    {
        let number = label.strip_prefix("display-").unwrap_or(label);
        let _ = app.emit_to(label.as_str(), "identify", number.to_string());
    }
}

/// Kiosk/show-machine auto-open: `PROTIMER_AUTO_OPEN=1` opens every
/// configured output at launch, so a rebooted rack machine comes back
/// showing its displays without operator interaction.
pub fn autoopen_from_env(app: AppHandle) {
    if std::env::var("PROTIMER_AUTO_OPEN").map(|v| v == "1").unwrap_or(false) {
        tauri::async_runtime::spawn(async move {
            // Give the webview + engine a moment to settle.
            tokio::time::sleep(Duration::from_secs(3)).await;
            let outputs = {
                let state = app.state::<AppState>();
                let engine = crate::state::relock(&state.engine);
                engine.project().outputs.clone()
            };
            for output in outputs {
                if let Err(e) = open_output(&app, &output.window_id, None) {
                    eprintln!("auto-open {} failed: {e}", output.window_id);
                }
            }
        });
    }
}

/// No reliable cross-platform hotplug event exists; poll every 2 s and let
/// the operator UI react. Never crash, never steal the operator screen.
pub fn spawn_monitor_watch(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        let mut last: Option<Vec<(Option<String>, (i32, i32), (u32, u32))>> = None;
        loop {
            interval.tick().await;
            let sig: Vec<_> = list_monitors(&app)
                .into_iter()
                .map(|m| (m.name, m.position, m.size))
                .collect();
            if let Some(prev) = &last {
                if *prev != sig {
                    let _ = app.emit("monitors-changed", ());
                }
            }
            last = Some(sig);
        }
    });
}
