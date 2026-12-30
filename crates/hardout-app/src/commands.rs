//! The Tauri command surface — thin adapters between the webview and the
//! engine/persist layers. serde on the tagged `Command` enum IS the IPC schema.

use crate::runtime::{dispatch_command, emit_snapshot};
use crate::state::{wall_ms, AppState};
use crate::windows::MonitorInfo;
use hardout_core::{
    Command, CommandSource, Cut, Goal, Layout, ProjectMeta, RecoveryView, Rundown, Settings,
    ShowMode, StateSnapshot, Theme,
};
use hardout_persist::{ProjectBundle, RundownImport};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;
use tauri::{AppHandle, Manager, State};

type CmdResult<T = ()> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Per-window authority (PR review item 12): displays are render/listen
/// only. Mutating/sensitive commands may only be invoked from the operator
/// console (or the editor where noted); the capability files narrow the
/// plugin surface the same way.
pub(crate) fn require_control_window(window: &tauri::WebviewWindow) -> CmdResult {
    match window.label() {
        "operator" | "editor" => Ok(()),
        other => Err(format!("command not permitted from window '{other}'")),
    }
}

#[derive(Serialize)]
pub struct ConfigView {
    pub meta: ProjectMeta,
    pub theme: Theme,
    /// Published layouts (+ builtins). Live displays render from this list.
    pub layouts: Vec<Layout>,
    /// Unpublished editor drafts. Never assigned to live outputs.
    pub layout_drafts: Vec<Layout>,
    pub outputs: Vec<hardout_core::OutputConfig>,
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

/// Returns why the command was refused, if it was.
#[tauri::command]
pub fn dispatch(
    window: tauri::WebviewWindow,
    app: AppHandle,
    cmd: Command,
    source: Option<String>,
) -> CmdResult<Option<String>> {
    require_control_window(&window)?;
    let source = parse_source(source.as_deref().unwrap_or("operator_ui"));
    Ok(dispatch_command(&app, cmd, source).rejected)
}

#[tauri::command]
pub fn get_snapshot(state: State<AppState>) -> StateSnapshot {
    let mut engine = crate::state::relock(&state.engine);
    crate::runtime::snapshot_now(&state, &mut engine, Instant::now())
}

/// What will be missed as things stand, and the ways to win time back. After
/// this first look, changes arrive as `time-recovery` events.
#[tauri::command]
pub fn get_time_recovery(state: State<AppState>) -> Option<RecoveryView> {
    state.recovery_tx.borrow().clone()
}

/// How things would stand after these cuts. Changes nothing.
#[tauri::command]
pub fn preview_cuts(state: State<AppState>, cuts: Vec<Cut>) -> CmdResult<Vec<Goal>> {
    let engine = crate::state::relock(&state.engine);
    let armed = engine.show_mode() == ShowMode::Show;
    engine
        .recovery_outcome(&cuts, Instant::now(), Some(state.local_tod_ms(armed)))
        .map_err(Into::into)
}

#[tauri::command]
pub fn get_config(state: State<AppState>) -> ConfigView {
    let engine = crate::state::relock(&state.engine);
    let project = engine.project();
    ConfigView {
        meta: project.meta.clone(),
        theme: project.theme.clone(),
        layouts: project.all_layouts(),
        layout_drafts: project.layout_drafts.clone(),
        outputs: project.outputs.clone(),
        settings: project.settings.clone(),
        asset_ids: crate::state::relock(&state.assets)
            .keys()
            .cloned()
            .collect(),
    }
}

#[tauri::command]
pub fn get_rundown(state: State<AppState>) -> Rundown {
    crate::state::relock(&state.engine)
        .project()
        .rundown
        .clone()
}

/// Full append-only run history (post-show reporting, per-segment actuals).
#[tauri::command]
pub fn get_run_ledger(state: State<AppState>) -> Vec<hardout_core::SegmentRun> {
    crate::state::relock(&state.engine).ledger().to_vec()
}

#[tauri::command]
pub fn list_monitors(app: AppHandle) -> Vec<MonitorInfo> {
    crate::windows::list_monitors(&app)
}

/// Async because it creates a window: on Windows that deadlocks from a
/// synchronous command, which runs on the main thread (wry#583).
#[tauri::command(async)]
pub fn open_output(
    window: tauri::WebviewWindow,
    app: AppHandle,
    window_id: String,
    monitor_index: Option<usize>,
) -> CmdResult {
    require_control_window(&window)?;
    crate::windows::open_output(&app, &window_id, monitor_index)
}

#[tauri::command]
pub fn close_output(window: tauri::WebviewWindow, app: AppHandle, window_id: String) -> CmdResult {
    require_control_window(&window)?;
    crate::windows::close_output(&app, &window_id);
    Ok(())
}

#[tauri::command]
pub fn identify_outputs(window: tauri::WebviewWindow, app: AppHandle) -> CmdResult {
    require_control_window(&window)?;
    crate::windows::identify_outputs(&app);
    Ok(())
}

/// Surfaced from webview error handlers so display-page failures are
/// visible in the app's stderr/log instead of dying silently on a monitor.
#[tauri::command]
pub fn frontend_log(window_id: String, message: String) {
    eprintln!("[webview {window_id}] {message}");
}

/// Async for the same reason as [`open_output`].
#[tauri::command(async)]
pub fn open_editor(window: tauri::WebviewWindow, app: AppHandle) -> CmdResult {
    require_control_window(&window)?;
    if let Some(existing) = app.get_webview_window("editor") {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(&app, "editor", tauri::WebviewUrl::App("editor.html".into()))
        .title("HardOut — Layout Editor")
        .inner_size(1280.0, 800.0)
        .min_inner_size(1000.0, 640.0)
        .build()
        .map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn display_ready(app: AppHandle, window_id: String) {
    record_beat(&app, &window_id, 0, true);
    if let Some(window) = app.get_webview_window(&window_id) {
        let _ = window.show();
        // Raise above the operator window; on real rigs the display sits on
        // another monitor, so this never hides the console.
        let _ = window.set_focus();
    }
}

/// Displays self-report render progress (throttled to ~1 Hz webview-side).
/// A window may only report its OWN heartbeat — the caller label must match
/// the claimed id, so one webview can't vouch for another's liveness.
#[tauri::command]
pub fn display_heartbeat(
    window: tauri::WebviewWindow,
    app: AppHandle,
    window_id: String,
    seq: u64,
) -> CmdResult {
    if window.label() != window_id {
        return Err("heartbeat must come from the window it describes".into());
    }
    record_beat(&app, &window_id, seq, true);
    Ok(())
}

fn record_beat(app: &AppHandle, window_id: &str, seq: u64, ready: bool) {
    let state = app.state::<AppState>();
    let mut beats = crate::state::relock(&state.display_beats);
    let beat = beats
        .entry(window_id.to_string())
        .or_insert(crate::state::DisplayBeat {
            ready,
            last_seq: seq,
            last_at: Instant::now(),
        });
    beat.ready = beat.ready || ready;
    beat.last_seq = beat.last_seq.max(seq);
    beat.last_at = Instant::now();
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
pub fn save_project(
    window: tauri::WebviewWindow,
    state: State<AppState>,
    path: PathBuf,
) -> CmdResult {
    require_control_window(&window)?;
    let bundle = ProjectBundle {
        project: crate::state::relock(&state.engine).project().clone(),
        assets: crate::state::relock(&state.assets).clone(),
    };
    hardout_persist::save_project(&path, &bundle).map_err(err)
}

#[tauri::command]
pub fn load_project_file(window: tauri::WebviewWindow, app: AppHandle, path: PathBuf) -> CmdResult {
    require_control_window(&window)?;
    if crate::state::relock(&app.state::<AppState>().engine).show_mode()
        == hardout_core::ShowMode::Show
    {
        return Err("project load blocked while Show Mode is armed — exit Show Mode first".into());
    }
    let bundle = hardout_persist::load_project(&path).map_err(err)?;
    *crate::state::relock(&app.state::<AppState>().assets) = bundle.assets;
    dispatch_command(
        &app,
        Command::LoadProject {
            project: bundle.project,
        },
        CommandSource::OperatorUi,
    );
    Ok(())
}

/// Read a CSV file for the import preview. Nothing changes until the operator
/// accepts it, which arrives as an ordinary rundown command.
#[tauri::command]
pub fn read_csv_file(window: tauri::WebviewWindow, path: PathBuf) -> CmdResult<RundownImport> {
    require_control_window(&window)?;
    hardout_persist::import_csv(&path).map_err(err)
}

/// As [`read_csv_file`], for cells pasted from a spreadsheet.
#[tauri::command]
pub fn read_pasted_rundown(window: tauri::WebviewWindow, text: String) -> CmdResult<RundownImport> {
    require_control_window(&window)?;
    hardout_persist::parse_rundown_text(&text).map_err(err)
}

#[tauri::command]
pub fn export_csv_file(
    window: tauri::WebviewWindow,
    state: State<AppState>,
    path: PathBuf,
) -> CmdResult {
    require_control_window(&window)?;
    let rundown = crate::state::relock(&state.engine)
        .project()
        .rundown
        .clone();
    hardout_persist::export_csv(&path, &rundown).map_err(err)
}

/// Store/replace the show logo under the well-known id every built-in layout
/// references. Displays refetch on the layout_rev bump.
#[tauri::command]
pub fn upload_logo(
    window: tauri::WebviewWindow,
    app: AppHandle,
    path: PathBuf,
) -> CmdResult<String> {
    require_control_window(&window)?;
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
    // Assets are part of the document: force a full autosave.
    state.mark_doc_dirty();
    // Bump layout_rev via the command funnel so every window refetches.
    let outputs = crate::state::relock(&state.engine)
        .project()
        .outputs
        .clone();
    dispatch_command(&app, Command::SetOutputs { outputs }, CommandSource::System);
    Ok(LOGO_ID.to_string())
}

/// Everything the operator should know BEFORE arming Show Mode (review
/// §19). Document checks come from hardout-core (pure, tested); runtime
/// checks are assembled here. Warnings are overridable; `can_arm` is false
/// only on hard failures (none currently defined — the plumbing exists for
/// genuinely impossible conditions).
#[derive(Serialize)]
pub struct PreflightReport {
    pub checks: Vec<hardout_core::PreflightCheck>,
    pub can_arm: bool,
}

#[tauri::command]
pub fn run_show_preflight(
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> CmdResult<PreflightReport> {
    use hardout_core::{CheckStatus, PreflightCheck};
    require_control_window(&window)?;
    let state = app.state::<AppState>();

    let (project, asset_ids) = {
        let engine = crate::state::relock(&state.engine);
        let assets = crate::state::relock(&state.assets);
        (
            engine.project().clone(),
            assets.keys().cloned().collect::<Vec<_>>(),
        )
    };
    let mut checks = hardout_core::document_checks(&project, &asset_ids);

    // Crash recovery still pending? Arming over an unresolved prompt means
    // the operator hasn't decided whose clocks these are.
    if crate::state::relock(&state.recovery).is_some() {
        checks.push(PreflightCheck::warn(
            "recovery",
            "Crash recovery",
            "recovery data pending — accept or decline it before the show".into(),
        ));
    } else {
        checks.push(PreflightCheck::pass("recovery", "Crash recovery"));
    }

    // Autosave writability: prove a byte can land in the autosave dir NOW.
    let autosave_ok = std::fs::create_dir_all(&state.autosave_dir)
        .and_then(|_| {
            let probe = state.autosave_dir.join(".preflight-probe");
            std::fs::write(&probe, b"ok")?;
            std::fs::remove_file(&probe)
        })
        .is_ok();
    if autosave_ok {
        checks.push(PreflightCheck::pass("autosave", "Autosave storage"));
    } else {
        checks.push(PreflightCheck::warn(
            "autosave",
            "Autosave storage",
            format!(
                "cannot write to {} — a crash mid-show would lose state",
                state.autosave_dir.display()
            ),
        ));
    }

    // Displays: every configured output should be open, live, and on its
    // monitor. Reuses the health model the Displays panel shows.
    let health = crate::windows::compute_display_health(&app);
    let unhealthy: Vec<_> = health
        .iter()
        .filter(|h| h.status != "live")
        .map(|h| format!("{} is {}", h.window_id, h.status.replace('_', " ")))
        .collect();
    if health.is_empty() {
        // No outputs configured — already warned by the document check.
    } else if unhealthy.is_empty() {
        checks.push(PreflightCheck::pass("displays", "Stage displays"));
    } else {
        checks.push(PreflightCheck::warn(
            "displays",
            "Stage displays",
            unhealthy.join("; "),
        ));
    }

    // LAN posture: informational warnings, never blockers.
    {
        let lan = crate::state::relock(&state.lan_server);
        if let Some(handle) = lan.as_ref() {
            let pin_required = *crate::state::relock(&state.lan_pin_required);
            let mut notes = vec![format!("HTTP/WS on {}", handle.http_addr)];
            if !pin_required {
                notes.push("no PIN set — anyone on the show network has control".into());
            }
            if let Some(osc) = handle.osc_addr {
                notes.push(format!("OSC on {osc} (unauthenticated UDP)"));
            }
            if pin_required && handle.osc_addr.is_none() {
                checks.push(PreflightCheck::pass("lan", "LAN remote"));
            } else {
                checks.push(PreflightCheck::warn("lan", "LAN remote", notes.join("; ")));
            }
        } else {
            checks.push(PreflightCheck::pass("lan", "LAN remote"));
        }
    }

    // Sleep inhibition availability (acquired automatically on arm).
    if crate::sleep::SleepInhibitor::available() {
        checks.push(PreflightCheck::pass("sleep", "Sleep prevention"));
    } else {
        checks.push(PreflightCheck::warn(
            "sleep",
            "Sleep prevention",
            "no mechanism available — disable OS sleep/screen blanking manually".into(),
        ));
    }

    let can_arm = !checks.iter().any(|c| c.status == CheckStatus::Fail);
    Ok(PreflightReport { checks, can_arm })
}

#[tauri::command]
pub fn check_recovery(state: State<AppState>) -> Option<RecoveryInfo> {
    crate::state::relock(&state.recovery).as_ref().map(|r| {
        let stamp = r.runtime.as_ref().map(|rt| rt.wall_ms).unwrap_or(0);
        RecoveryInfo {
            wall_ms: stamp,
            downtime_ms: wall_ms().saturating_sub(stamp),
            has_runtime: r.runtime.is_some(),
        }
    })
}

#[tauri::command]
pub fn accept_recovery(
    window: tauri::WebviewWindow,
    app: AppHandle,
    include_downtime: bool,
) -> CmdResult {
    require_control_window(&window)?;
    let state = app.state::<AppState>();
    let recovery = state
        .recovery
        .lock()
        .unwrap()
        .take()
        .ok_or("no recovery pending")?;
    *crate::state::relock(&state.assets) = recovery.bundle.assets;
    let snapshot = {
        let mut engine = crate::state::relock(&state.engine);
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
        crate::runtime::snapshot_now(&state, &mut engine, now)
    };
    emit_snapshot(&app, snapshot);
    hardout_persist::clear_recovery(&state.autosave_dir);
    // The recovered state exists only in memory now (the checkpoint was just
    // cleared): mark the document dirty so the next autosave tick makes it
    // durable again instead of waiting for the next operator mutation.
    state.mark_doc_dirty();
    Ok(())
}

#[tauri::command]
pub fn decline_recovery(window: tauri::WebviewWindow, state: State<AppState>) -> CmdResult {
    require_control_window(&window)?;
    crate::state::relock(&state.recovery).take();
    hardout_persist::clear_recovery(&state.autosave_dir);
    Ok(())
}
