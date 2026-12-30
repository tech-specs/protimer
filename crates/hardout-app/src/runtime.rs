//! The engine heartbeat: a 10 Hz tick task that owns snapshot broadcasting.
//!
//! Displays never own time — they render pushed snapshots. A running timer
//! changes every tick; an idle show only re-emits when the wall-clock second
//! flips or state actually changed, so quiet shows cost nothing.

use crate::state::{wall_ms, AppState};
use chrono::Timelike;
use hardout_core::{
    Command, CommandSource, Cut, Engine, Event, Goal, RecoveryView, ShowMode, StateSnapshot,
};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Snapshot the engine with the local wall clock attached.
///
/// Every app-side snapshot goes through here: a snapshot taken without the
/// time of day silently falls back to the duration-chain diff, which for a
/// fixed-schedule show is the wrong answer rather than a missing one.
pub fn snapshot_now(state: &AppState, engine: &mut Engine, now: Instant) -> StateSnapshot {
    let armed = engine.show_mode() == ShowMode::Show;
    engine.snapshot_at(now, wall_ms(), Some(state.local_tod_ms(armed)))
}

/// Refresh what the LAN pages serve. Requests read these copies, so however
/// many phones are watching, none of them ever waits on (or holds) the engine.
///
/// Returns the ways to get back on time if they changed, for the operator
/// window.
fn publish_views(state: &AppState, engine: &Engine, now: Instant) -> Option<RecoveryView> {
    let armed = engine.show_mode() == ShowMode::Show;
    let tod_ms = Some(state.local_tod_ms(armed));
    let _ = state
        .crew_tx
        .send_replace(Some(engine.crew_view(now, tod_ms)));
    let view = engine.recovery(now, tod_ms);
    let previous = state.recovery_tx.send_replace(Some(view.clone()));
    (previous.as_ref() != Some(&view)).then_some(view)
}

/// How things would stand after these cuts. Changes nothing.
pub fn preview_cuts(state: &AppState, cuts: &[Cut]) -> Result<Vec<Goal>, String> {
    let engine = crate::state::relock(&state.engine);
    let armed = engine.show_mode() == ShowMode::Show;
    engine
        .recovery_outcome(cuts, Instant::now(), Some(state.local_tod_ms(armed)))
        .map_err(Into::into)
}

fn emit_recovery(app: &AppHandle, view: Option<RecoveryView>) {
    if let Some(view) = view {
        let _ = app.emit("time-recovery", &view);
    }
}

/// Result of applying a command through the funnel — used for remote acks.
#[derive(Debug, Clone)]
pub struct DispatchResult {
    pub seq: u64,
    pub rejected: Option<String>,
}

/// Apply a command through the one funnel every control surface uses.
/// Emits the resulting events to the operator log and pushes a fresh
/// snapshot immediately so button presses feel instant.
pub fn dispatch_command(app: &AppHandle, cmd: Command, source: CommandSource) -> DispatchResult {
    let state = app.state::<AppState>();
    let now = Instant::now();
    let (events, doc_changed, recovery, snapshot) = {
        let mut engine = crate::state::relock(&state.engine);
        let doc_rev = engine.doc_rev();
        let events = engine.apply_with_wall(cmd, now, wall_ms());
        let doc_changed = engine.doc_rev() != doc_rev;
        let recovery = publish_views(&state, &engine, now);
        let snapshot = snapshot_now(&state, &mut engine, now);
        (events, doc_changed, recovery, snapshot)
    };
    let rejected = events.iter().find_map(|e| match e {
        Event::CommandRejected { reason } => Some(reason.clone()),
        _ => None,
    });
    // Rejected commands leave state unchanged; still emit so remotes see seq.
    // A changed document forces a full project+assets autosave; live control
    // only needs a cheap runtime checkpoint. Jumping to a dropped segment
    // brings it back, so the command alone does not tell which it was.
    if rejected.is_none() {
        if doc_changed {
            state.mark_doc_dirty();
        } else {
            state.mark_runtime_dirty();
        }
    }
    for event in &events {
        log_event(app, event, source);
    }
    // Sleep prevention tracks Show Mode: armed = machine may not blank or
    // suspend; disarmed (or exit — the inhibitor drops with the process)
    // releases the OS lock.
    for event in &events {
        if let Event::ShowModeChanged { mode } = event {
            sync_sleep_inhibition(app, *mode);
        }
    }
    let seq = snapshot.seq;
    emit_snapshot(app, snapshot);
    emit_recovery(app, recovery);
    DispatchResult { seq, rejected }
}

fn sync_sleep_inhibition(app: &AppHandle, mode: hardout_core::ShowMode) {
    let state = app.state::<AppState>();
    let mut slot = crate::state::relock(&state.sleep_inhibitor);
    match mode {
        hardout_core::ShowMode::Show if slot.is_none() => {
            match crate::sleep::SleepInhibitor::acquire() {
                Ok(inhibitor) => {
                    let _ = app.emit(
                        "show-log",
                        &format!("sleep prevention ON ({})", inhibitor.method),
                    );
                    *slot = Some(inhibitor);
                    // A spawned inhibitor can die right after a successful
                    // spawn (e.g. no logind); verify shortly after and tell
                    // the operator rather than silently holding nothing.
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(750)).await;
                        let state = app.state::<AppState>();
                        let mut slot = crate::state::relock(&state.sleep_inhibitor);
                        if let Some(inhibitor) = slot.as_mut() {
                            if !inhibitor.still_held() {
                                *slot = None;
                                let _ = app.emit(
                                    "show-log",
                                    "sleep prevention LOST (inhibitor exited) — disable OS sleep manually",
                                );
                            }
                        }
                    });
                }
                Err(e) => {
                    // Never fatal: the show runs, the operator is told.
                    let _ = app.emit("show-log", &format!("sleep prevention UNAVAILABLE: {e}"));
                }
            }
        }
        hardout_core::ShowMode::Setup => {
            if let Some(inhibitor) = slot.take() {
                inhibitor.release();
                let _ = app.emit("show-log", "sleep prevention off");
            }
        }
        _ => {}
    }
}

pub fn emit_snapshot(app: &AppHandle, snapshot: StateSnapshot) {
    let state = app.state::<AppState>();
    *crate::state::relock(&state.last_emitted) = Some(snapshot.clone());
    // Latest-value fan-out for LAN WebSocket clients. `send_replace` always
    // succeeds even when no WS clients are subscribed yet.
    let _ = state.snap_tx.send_replace(Some(snapshot.clone()));
    let _ = app.emit("snapshot", &snapshot);
}

fn log_event(app: &AppHandle, event: &Event, source: CommandSource) {
    // Local time: the operator reads this against the clock in the room.
    let now = chrono::Local::now().time();
    let stamp = format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second());
    let source = match source {
        CommandSource::OperatorUi => "ui",
        CommandSource::Keyboard => "key",
        CommandSource::HttpApi => "http",
        CommandSource::WebSocket => "ws",
        CommandSource::Osc => "osc",
        CommandSource::System => "sys",
    };
    let line = format!("{stamp} [{source}] {}", describe(event));
    let _ = app.emit("show-log", &line);
}

fn describe(event: &Event) -> String {
    use Event::*;
    match event {
        TimerStarted => "timer started".into(),
        TimerPaused => "timer paused".into(),
        TimerReset => "timer reset".into(),
        TimeUp => "time is up".into(),
        TimerAdjusted { delta_ms } => format!("timer adjusted {:+}s", delta_ms / 1000),
        PhaseChanged { phase } => format!("phase -> {phase:?}").to_lowercase(),
        CueChanged { index } => match index {
            Some(i) => format!("cue -> {}", i + 1),
            None => "cue cleared".into(),
        },
        TrtStarted => "TRT started".into(),
        TrtPaused => "TRT paused".into(),
        TrtReset => "TRT reset".into(),
        MessageSet { text } => format!("message: {text}"),
        MessageCleared => "message cleared".into(),
        BlackoutChanged { on } => format!("blackout {}", if *on { "ON" } else { "off" }),
        Flash => "displays flashed".into(),
        RundownChanged => "rundown edited".into(),
        RecoveryApplied { segments: 1 } => "back on time: 1 segment cut".into(),
        RecoveryApplied { segments } => format!("back on time: {segments} segments cut"),
        RecoveryRequested { by } if by.is_empty() => "show lead asks to cut segments".into(),
        RecoveryRequested { by } => format!("show lead {by} asks to cut segments"),
        RecoveryDeclined => "request to cut segments declined".into(),
        RecoveryUndone => "cut segments restored".into(),
        ThemeChanged => "theme changed".into(),
        LayoutsChanged => "layouts published".into(),
        LayoutDraftChanged => "layout draft changed".into(),
        OutputsChanged => "outputs changed".into(),
        ProjectLoaded => "project loaded".into(),
        ShowModeChanged { mode } => format!("show mode -> {mode:?}").to_lowercase(),
        CommandRejected { reason } => format!("REJECTED: {reason}"),
    }
}

/// True when a fresh snapshot deserves an emit: any display-relevant change,
/// with clock compared at second granularity.
fn worth_emitting(prev: &StateSnapshot, next: &StateSnapshot) -> bool {
    prev.timer != next.timer
        || prev.trt != next.trt
        || prev.diff_ms != next.diff_ms
        || prev.cue != next.cue
        || prev.message != next.message
        || prev.blackout != next.blackout
        || prev.flash_seq != next.flash_seq
        || prev.time_up_seq != next.time_up_seq
        || prev.theme_rev != next.theme_rev
        || prev.layout_rev != next.layout_rev
        || prev.rundown_rev != next.rundown_rev
        || prev.doc_rev != next.doc_rev
        || prev.show_mode != next.show_mode
        || prev.clock_ms / 1000 != next.clock_ms / 1000
}

pub fn spawn_tick_task(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(100));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let state = app.state::<AppState>();
            let now = Instant::now();
            let (events, recovery, snapshot, should_emit) = {
                let mut engine = crate::state::relock(&state.engine);
                let events = engine.tick(now);
                let snapshot = snapshot_now(&state, &mut engine, now);
                let (should_emit, new_second) = {
                    let last = crate::state::relock(&state.last_emitted);
                    match last.as_ref() {
                        Some(prev) => (
                            worth_emitting(prev, &snapshot),
                            prev.clock_ms / 1000 != snapshot.clock_ms / 1000,
                        ),
                        None => (true, true),
                    }
                };
                let recovery = new_second
                    .then(|| publish_views(&state, &engine, now))
                    .flatten();
                (events, recovery, snapshot, should_emit)
            };
            for event in &events {
                log_event(&app, event, CommandSource::System);
            }
            if should_emit {
                emit_snapshot(&app, snapshot);
            }
            emit_recovery(&app, recovery);
        }
    });
}

/// Debounced autosave with retry and operator-visible health.
///
/// Two write paths, chosen by which mutation counter moved:
/// - DOCUMENT changed (or no durable document exists yet this session):
///   full project+assets container write plus runtime checkpoint.
/// - only RUNTIME changed: a single small atomic `runtime.json` write,
///   stamped with the identity of the last durable document write. A timer
///   Start/Pause/Next never re-zips the project or its logos.
///
/// Both counters are captured before the write and each "saved" cursor
/// advances ONLY after durable success, so a failed checkpoint retries on
/// the next tick without requiring another user mutation. Health transitions
/// (healthy / delayed / failed) are emitted as "autosave-health" and cleared
/// exclusively by a successful checkpoint.
pub fn spawn_autosave_task(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        let mut doc_saved: u64 = 0;
        let mut run_saved: u64 = 0;
        // Identity of the last durable full save THIS SESSION. Runtime-only
        // checkpoints may only pair with a document this process wrote; until
        // the first full save, any change takes the full path.
        let mut saved_identity: Option<hardout_persist::ProjectIdentity> = None;
        let mut failures: u32 = 0;
        loop {
            interval.tick().await;
            let state = app.state::<AppState>();
            let doc_gen = state.doc_dirty.load(Ordering::Relaxed);
            let run_gen = state.run_dirty.load(Ordering::Relaxed);
            if doc_gen == doc_saved && run_gen == run_saved {
                continue;
            }
            let need_full = doc_gen != doc_saved || saved_identity.is_none();
            let dir = state.autosave_dir.clone();

            let export_runtime = |generation: u64| {
                let engine = crate::state::relock(&state.engine);
                let mut runtime = engine.export_runtime(Instant::now(), wall_ms());
                runtime.generation = generation;
                runtime
            };

            let result: Result<
                Result<Option<hardout_persist::ProjectIdentity>, hardout_persist::PersistError>,
                _,
            > = if need_full {
                let (bundle, runtime) = {
                    let engine = crate::state::relock(&state.engine);
                    let assets = crate::state::relock(&state.assets);
                    let mut runtime = engine.export_runtime(Instant::now(), wall_ms());
                    runtime.generation = doc_gen + run_gen;
                    (
                        hardout_persist::ProjectBundle {
                            project: engine.project().clone(),
                            assets: assets.clone(),
                        },
                        runtime,
                    )
                };
                tauri::async_runtime::spawn_blocking(move || {
                    hardout_persist::save_autosave(&dir, &bundle, &runtime).map(Some)
                })
                .await
            } else {
                let runtime = export_runtime(doc_gen + run_gen);
                let identity = saved_identity.expect("checked above");
                tauri::async_runtime::spawn_blocking(move || {
                    hardout_persist::save_runtime_checkpoint(&dir, &runtime, identity)
                        .map(|()| None)
                })
                .await
            };
            match result {
                Ok(Ok(identity)) => {
                    if let Some(identity) = identity {
                        saved_identity = Some(identity);
                        doc_saved = doc_gen;
                    }
                    run_saved = run_gen;
                    if failures > 0 {
                        failures = 0;
                        emit_autosave_health(&app, crate::state::AutosaveHealth::healthy());
                        let _ = app.emit("show-log", "autosave recovered");
                    }
                }
                Ok(Err(e)) => {
                    failures += 1;
                    report_autosave_failure(&app, failures, e.to_string());
                }
                Err(e) => {
                    failures += 1;
                    report_autosave_failure(&app, failures, format!("task join: {e}"));
                }
            }
        }
    });
}

fn report_autosave_failure(app: &AppHandle, failures: u32, error: String) {
    let _ = app.emit(
        "show-log",
        &format!("autosave failed ({failures}x): {error}"),
    );
    emit_autosave_health(
        app,
        crate::state::AutosaveHealth {
            status: if failures >= 3 { "failed" } else { "delayed" },
            consecutive_failures: failures,
            error: Some(error),
        },
    );
}

fn emit_autosave_health(app: &AppHandle, health: crate::state::AutosaveHealth) {
    let _ = app.emit("autosave-health", &health);
}
