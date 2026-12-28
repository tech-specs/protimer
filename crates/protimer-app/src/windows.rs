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

/// Bring the operator console to the front, recreating it if it was closed.
///
/// Open outputs keep the app running after the console closes, so a stray
/// click on its close button leaves the stage up with nothing to control it.
/// Launching ProTimer again is the way back.
pub fn surface_operator(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("operator") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    // Off this thread: creating a window inside an event handler deadlocks on
    // Windows (wry#583).
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let windows = &app.config().app.windows;
        let Some(config) = windows.iter().find(|w| w.label == "operator") else {
            return;
        };
        let built = WebviewWindowBuilder::from_config(&app, config).and_then(|b| b.build());
        if let Err(e) = built {
            eprintln!("could not reopen the operator window: {e}");
        }
    });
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

/// How a monitor was chosen — the Show Mode re-homing policy needs to know
/// whether the saved target actually resolved or we fell back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MonitorChoice {
    Explicit(usize),
    /// The project's saved MonitorRef matched a connected monitor.
    Saved(usize),
    /// No explicit index and the saved target (if any) is not connected.
    Fallback(usize),
}

impl MonitorChoice {
    fn index(self) -> usize {
        match self {
            MonitorChoice::Explicit(i) | MonitorChoice::Saved(i) | MonitorChoice::Fallback(i) => i,
        }
    }
}

/// True when `saved` matches a currently-connected monitor (name first, then
/// position — projectors lie about names).
fn monitor_connected(monitors: &[MonitorInfo], saved: &MonitorRef) -> Option<usize> {
    if let Some(name) = &saved.name {
        if let Some(m) = monitors.iter().find(|m| m.name.as_ref() == Some(name)) {
            return Some(m.index);
        }
    }
    monitors
        .iter()
        .find(|m| m.position == saved.position)
        .map(|m| m.index)
}

/// Choose a monitor for an output: explicit index wins, then the project's
/// saved MonitorRef, then any monitor without a display window, preferring
/// non-primary.
fn pick_monitor(
    monitors: &[MonitorInfo],
    explicit: Option<usize>,
    saved: Option<&MonitorRef>,
) -> Option<MonitorChoice> {
    if let Some(i) = explicit {
        return monitors.get(i).map(|m| MonitorChoice::Explicit(m.index));
    }
    if let Some(saved) = saved {
        if let Some(i) = monitor_connected(monitors, saved) {
            return Some(MonitorChoice::Saved(i));
        }
    }
    monitors
        .iter()
        .filter(|m| m.in_use_by.is_none())
        .max_by_key(|m| !m.is_primary)
        .map(|m| MonitorChoice::Fallback(m.index))
        .or(if monitors.is_empty() {
            None
        } else {
            Some(MonitorChoice::Fallback(0))
        })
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
    let (saved_ref, show_mode) = {
        let engine = crate::state::relock(&state.engine);
        (
            engine
                .project()
                .outputs
                .iter()
                .find(|o| o.window_id == window_id)
                .and_then(|o| o.monitor.clone()),
            engine.show_mode(),
        )
    };
    let monitors = list_monitors(app);
    let chosen = pick_monitor(&monitors, monitor_index, saved_ref.as_ref())
        .ok_or_else(|| "no monitors detected".to_string())?;
    // Show Mode re-homing policy: if this output has a saved target monitor
    // that is NOT connected, never silently open it somewhere else (usually
    // the operator's primary) while armed. The operator must pick a monitor
    // explicitly — a deliberate act, visible in the log.
    if show_mode == protimer_core::ShowMode::Show
        && saved_ref.is_some()
        && matches!(chosen, MonitorChoice::Fallback(_))
    {
        return Err(format!(
            "{window_id}: target monitor disconnected — refusing to re-home while Show Mode \
             is armed; reconnect it or choose a monitor explicitly"
        ));
    }
    let monitor = &monitors[chosen.index()];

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
    crate::runtime::dispatch_command(app, Command::SetOutputs { outputs }, CommandSource::System);
    Ok(())
}

pub fn close_output(app: &AppHandle, window_id: &str) {
    if let Some(window) = app.get_webview_window(window_id) {
        // Destroy (not close): close is intercepted for stray-Alt-F4 safety.
        let _ = window.destroy();
    }
    // A deliberate close is not a health incident; drop the beat so a later
    // reopen starts from "opening" instead of inheriting stale liveness.
    let state = app.state::<AppState>();
    crate::state::relock(&state.display_beats).remove(window_id);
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
    if std::env::var("PROTIMER_AUTO_OPEN")
        .map(|v| v == "1")
        .unwrap_or(false)
    {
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

/// Snapshot-age beyond which an open, ready display is STALE. Idle shows
/// still emit at least one frame per second (clock flip), so 3 s means
/// several consecutive missed frames — a frozen or wedged webview.
const STALE_AFTER_MS: u64 = 3_000;

/// Operator-facing health for one configured output. Emitted at 1 Hz (on
/// change) as the "display-health" event.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutputHealth {
    pub window_id: String,
    pub window_open: bool,
    pub ready: bool,
    pub last_seq: u64,
    pub last_seen_age_ms: Option<u64>,
    /// False only when a saved target monitor is not currently connected.
    pub monitor_connected: bool,
    pub layout_id: String,
    /// "live" | "stale" | "opening" | "closed" | "monitor_disconnected"
    pub status: &'static str,
}

/// Status precedence, pure so it can be tested: a lost target monitor
/// outranks everything (the stage is dark or the content is on the wrong
/// screen); then closed, then not-yet-rendered, then staleness.
fn health_status(
    window_open: bool,
    ready: bool,
    monitor_connected: bool,
    last_seen_age_ms: Option<u64>,
) -> &'static str {
    if !monitor_connected {
        "monitor_disconnected"
    } else if !window_open {
        "closed"
    } else if !ready {
        "opening"
    } else if last_seen_age_ms.is_none_or(|age| age > STALE_AFTER_MS) {
        "stale"
    } else {
        "live"
    }
}

pub fn compute_display_health(app: &AppHandle) -> Vec<OutputHealth> {
    let state = app.state::<AppState>();
    let outputs = {
        let engine = crate::state::relock(&state.engine);
        engine.project().outputs.clone()
    };
    let monitors = list_monitors(app);
    let beats = crate::state::relock(&state.display_beats).clone();
    outputs
        .into_iter()
        .map(|o| {
            let window_open = app.get_webview_window(&o.window_id).is_some();
            let beat = beats.get(&o.window_id);
            let ready = window_open && beat.is_some_and(|b| b.ready);
            let last_seen_age_ms = if window_open {
                beat.map(|b| b.last_at.elapsed().as_millis() as u64)
            } else {
                None
            };
            let monitor_connected = o
                .monitor
                .as_ref()
                .map(|saved| monitor_connected(&monitors, saved).is_some())
                .unwrap_or(true);
            OutputHealth {
                status: health_status(window_open, ready, monitor_connected, last_seen_age_ms),
                window_id: o.window_id,
                window_open,
                ready,
                last_seq: beat.map(|b| b.last_seq).unwrap_or(0),
                last_seen_age_ms,
                monitor_connected,
                layout_id: o.layout_id,
            }
        })
        .collect()
}

/// 1 Hz health evaluation, emitted only on change (status/openness/monitor
/// transitions — ages tick internally without spamming the event bus).
pub fn spawn_display_health_task(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        let mut last_sig: Option<Vec<(String, &'static str, bool, String)>> = None;
        loop {
            interval.tick().await;
            let health = compute_display_health(&app);
            let sig: Vec<_> = health
                .iter()
                .map(|h| {
                    (
                        h.window_id.clone(),
                        h.status,
                        h.monitor_connected,
                        h.layout_id.clone(),
                    )
                })
                .collect();
            if last_sig.as_ref() != Some(&sig) {
                last_sig = Some(sig);
                let _ = app.emit("display-health", &health);
            }
        }
    });
}

/// No reliable cross-platform hotplug event exists; poll every 2 s and let
/// the operator UI react. Never crash, never steal the operator screen.
/// Name, position, size — enough identity to notice hotplug changes.
type MonitorSig = (Option<String>, (i32, i32), (u32, u32));

pub fn spawn_monitor_watch(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        let mut last: Option<Vec<MonitorSig>> = None;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(index: usize, name: Option<&str>, position: (i32, i32), primary: bool) -> MonitorInfo {
        MonitorInfo {
            index,
            name: name.map(String::from),
            position,
            size: (1920, 1080),
            scale: 1.0,
            is_primary: primary,
            in_use_by: None,
        }
    }

    #[test]
    fn saved_monitor_resolves_by_name_then_position() {
        let monitors = vec![
            mon(0, Some("eDP-1"), (0, 0), true),
            mon(1, Some("HDMI-1"), (1920, 0), false),
        ];
        // Name match wins even if position moved.
        let saved = MonitorRef {
            name: Some("HDMI-1".into()),
            position: (99, 99),
            size: (1920, 1080),
        };
        assert_eq!(
            pick_monitor(&monitors, None, Some(&saved)),
            Some(MonitorChoice::Saved(1))
        );
        // Nameless projector: position match.
        let saved = MonitorRef {
            name: None,
            position: (1920, 0),
            size: (1920, 1080),
        };
        assert_eq!(
            pick_monitor(&monitors, None, Some(&saved)),
            Some(MonitorChoice::Saved(1))
        );
        // Disconnected target: provenance must say Fallback so Show Mode
        // policy can refuse the re-home.
        let saved = MonitorRef {
            name: Some("DP-3".into()),
            position: (3840, 0),
            size: (1920, 1080),
        };
        assert!(matches!(
            pick_monitor(&monitors, None, Some(&saved)),
            Some(MonitorChoice::Fallback(_))
        ));
        // Explicit index always wins.
        assert_eq!(
            pick_monitor(&monitors, Some(0), Some(&saved)),
            Some(MonitorChoice::Explicit(0))
        );
    }

    #[test]
    fn health_status_precedence() {
        // Monitor loss outranks everything, even a closed window.
        assert_eq!(
            health_status(false, false, false, None),
            "monitor_disconnected"
        );
        assert_eq!(
            health_status(true, true, false, Some(0)),
            "monitor_disconnected"
        );
        assert_eq!(health_status(false, false, true, None), "closed");
        assert_eq!(health_status(true, false, true, None), "opening");
        // Ready but silent past the threshold: stale.
        assert_eq!(
            health_status(true, true, true, Some(STALE_AFTER_MS + 1)),
            "stale"
        );
        assert_eq!(health_status(true, true, true, None), "stale");
        assert_eq!(health_status(true, true, true, Some(500)), "live");
    }
}
