//! The Tauri command surface — thin adapters between the webview and the
//! engine/persist layers. serde on the tagged `Command` enum IS the IPC schema.

use crate::runtime::{dispatch_command, emit_snapshot};
use crate::state::{wall_ms, AppState};
use crate::windows::MonitorInfo;
use protimer_core::{
    Command, CommandSource, Layout, ProjectMeta, Rundown, Settings, StateSnapshot, Theme,
};
use protimer_persist::ProjectBundle;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;
use tauri::{AppHandle, Manager, State};

type CmdResult<T = ()> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Serialize)]
pub struct ConfigView {
    pub meta: ProjectMeta,
    pub theme: Theme,
    pub layouts: Vec<Layout>,
    pub outputs: Vec<protimer_core::OutputConfig>,
    pub settings: Settings,
    pub asset_ids: Vec<String>,
}

#[derive(Serialize)]
pub struct RecoveryInfo {
    pub wall_ms: u64,
    pub downtime_ms: u64,
    /// False when only the project could be recovered (no runtime checkpoint
    /// consistent with a loadable project) — cue/clock restore unavailable.
    pub has_runtime: bool,
}

fn parse_source(source: &str) -> CommandSource {
    match source {
        "keyboard" => CommandSource::Keyboard,
        "http" => CommandSource::HttpApi,
        "ws" => CommandSource::WebSocket,
        "osc" => CommandSource::Osc,
        "system" => CommandSource::System,
        _ => CommandSource::OperatorUi,
    }
}

#[tauri::command]
pub fn dispatch(app: AppHandle, cmd: Command, source: Option<String>) {
    let source = parse_source(source.as_deref().unwrap_or("operator_ui"));
    dispatch_command(&app, cmd, source);
}

#[tauri::command]
pub fn get_snapshot(state: State<AppState>) -> StateSnapshot {
    state
        .engine
        .lock()
        .unwrap()
        .snapshot(Instant::now(), wall_ms())
}

#[tauri::command]
pub fn get_config(state: State<AppState>) -> ConfigView {
    let engine = state.engine.lock().unwrap();
    let project = engine.project();
    ConfigView {
        meta: project.meta.clone(),
        theme: project.theme.clone(),
        layouts: project.all_layouts(),
        outputs: project.outputs.clone(),
        settings: project.settings.clone(),
        asset_ids: state.assets.lock().unwrap().keys().cloned().collect(),
    }
}

#[tauri::command]
pub fn get_rundown(state: State<AppState>) -> Rundown {
    state.engine.lock().unwrap().project().rundown.clone()
}

/// Full append-only run history (post-show reporting, per-segment actuals).
#[tauri::command]
pub fn get_run_ledger(state: State<AppState>) -> Vec<protimer_core::SegmentRun> {
    state.engine.lock().unwrap().ledger().to_vec()
}

#[tauri::command]
pub fn list_monitors(app: AppHandle) -> Vec<MonitorInfo> {
    crate::windows::list_monitors(&app)
}

#[tauri::command]
pub fn open_output(
    app: AppHandle,
    window_id: String,
    monitor_index: Option<usize>,
) -> CmdResult {
    crate::windows::open_output(&app, &window_id, monitor_index)
}

#[tauri::command]
pub fn close_output(app: AppHandle, window_id: String) {
    crate::windows::close_output(&app, &window_id);
}

#[tauri::command]
pub fn identify_outputs(app: AppHandle) {
    crate::windows::identify_outputs(&app);
}

/// Surfaced from webview error handlers so display-page failures are
/// visible in the app's stderr/log instead of dying silently on a monitor.
#[tauri::command]
pub fn frontend_log(window_id: String, message: String) {
    eprintln!("[webview {window_id}] {message}");
}

#[tauri::command]
pub fn open_editor(app: AppHandle) -> CmdResult {
    if let Some(existing) = app.get_webview_window("editor") {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(
        &app,
        "editor",
        tauri::WebviewUrl::App("editor.html".into()),
    )
    .title("ProTimer — Layout Editor")
    .inner_size(1280.0, 800.0)
    .min_inner_size(1000.0, 640.0)
    .build()
    .map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn display_ready(app: AppHandle, window_id: String) {
    if let Some(window) = app.get_webview_window(&window_id) {
        let _ = window.show();
        // Raise above the operator window; on real rigs the display sits on
        // another monitor, so this never hides the console.
        let _ = window.set_focus();
    }
}

#[tauri::command]
pub fn display_escape(app: AppHandle, window_id: String) {
    if let Some(window) = app.get_webview_window(&window_id) {
        #[cfg(target_os = "macos")]
        let _ = window.set_simple_fullscreen(false);
        #[cfg(not(target_os = "macos"))]
        let _ = window.set_fullscreen(false);
        let _ = window.set_decorations(true);
    }
}

#[tauri::command]
pub fn save_project(state: State<AppState>, path: PathBuf) -> CmdResult {
    let bundle = ProjectBundle {
        project: state.engine.lock().unwrap().project().clone(),
        assets: state.assets.lock().unwrap().clone(),
    };
    protimer_persist::save_project(&path, &bundle).map_err(err)
}

#[tauri::command]
pub fn load_project_file(app: AppHandle, path: PathBuf) -> CmdResult {
    if app.state::<AppState>().engine.lock().unwrap().show_mode() == protimer_core::ShowMode::Show {
        return Err(
            "project load blocked while Show Mode is armed — exit Show Mode first".into(),
        );
    }
    let bundle = protimer_persist::load_project(&path).map_err(err)?;
    *app.state::<AppState>().assets.lock().unwrap() = bundle.assets;
    dispatch_command(
        &app,
        Command::LoadProject {
            project: bundle.project,
        },
        CommandSource::OperatorUi,
    );
    Ok(())
}

#[tauri::command]
pub fn import_csv_file(app: AppHandle, path: PathBuf) -> CmdResult<Rundown> {
    if app.state::<AppState>().engine.lock().unwrap().show_mode() == protimer_core::ShowMode::Show {
        return Err(
            "rundown import blocked while Show Mode is armed — exit Show Mode first".into(),
        );
    }
    let rundown = protimer_persist::import_csv(&path).map_err(err)?;
    dispatch_command(
        &app,
        Command::SetRundown {
            rundown: rundown.clone(),
        },
        CommandSource::OperatorUi,
    );
    Ok(rundown)
}

#[tauri::command]
pub fn export_csv_file(state: State<AppState>, path: PathBuf) -> CmdResult {
    let rundown = state.engine.lock().unwrap().project().rundown.clone();
    protimer_persist::export_csv(&path, &rundown).map_err(err)
}

/// Store/replace the show logo under the well-known id every built-in layout
/// references. Displays refetch on the layout_rev bump.
#[tauri::command]
pub fn upload_logo(app: AppHandle, path: PathBuf) -> CmdResult<String> {
    const LOGO_ID: &str = "logo-main";
    let bytes = std::fs::read(&path).map_err(err)?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err("logo file too large (32 MB max)".into());
    }
    let state = app.state::<AppState>();
    state
        .assets
        .lock()
        .unwrap()
        .insert(LOGO_ID.to_string(), bytes);
    state.mark_dirty();
    // Bump layout_rev via the command funnel so every window refetches.
    let outputs = state.engine.lock().unwrap().project().outputs.clone();
    dispatch_command(&app, Command::SetOutputs { outputs }, CommandSource::System);
    Ok(LOGO_ID.to_string())
}

#[tauri::command]
pub fn check_recovery(state: State<AppState>) -> Option<RecoveryInfo> {
    state.recovery.lock().unwrap().as_ref().map(|r| {
        let stamp = r.runtime.as_ref().map(|rt| rt.wall_ms).unwrap_or(0);
        RecoveryInfo {
            wall_ms: stamp,
            downtime_ms: wall_ms().saturating_sub(stamp),
            has_runtime: r.runtime.is_some(),
        }
    })
}

#[tauri::command]
pub fn accept_recovery(app: AppHandle, include_downtime: bool) -> CmdResult {
    let state = app.state::<AppState>();
    let recovery = state
        .recovery
        .lock()
        .unwrap()
        .take()
        .ok_or("no recovery pending")?;
    *state.assets.lock().unwrap() = recovery.bundle.assets;
    let snapshot = {
        let mut engine = state.engine.lock().unwrap();
        let now = Instant::now();
        engine.apply(
            Command::LoadProject {
                project: recovery.bundle.project,
            },
            now,
        );
        // Runtime restore only when a checkpoint consistent with this exact
        // project was found; a mismatched pair never restores clocks.
        if let Some(runtime) = &recovery.runtime {
            let downtime = if include_downtime {
                std::time::Duration::from_millis(wall_ms().saturating_sub(runtime.wall_ms))
            } else {
                std::time::Duration::ZERO
            };
            engine.restore_runtime(runtime, downtime);
        }
        engine.snapshot(now, wall_ms())
    };
    emit_snapshot(&app, snapshot);
    protimer_persist::clear_recovery(&state.autosave_dir);
    Ok(())
}

#[tauri::command]
pub fn decline_recovery(state: State<AppState>) {
    state.recovery.lock().unwrap().take();
    protimer_persist::clear_recovery(&state.autosave_dir);
}
