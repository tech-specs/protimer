use protimer_core::{Engine, StateSnapshot};
use protimer_persist::{Assets, RecoveryData};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use tokio::sync::watch;

/// Liveness record for one output window, updated by the display webview
/// itself (`display_ready` / `display_heartbeat`). Health is judged from
/// this, never assumed from window existence alone — a frozen webview still
/// has a window.
#[derive(Debug, Clone)]
pub struct DisplayBeat {
    pub ready: bool,
    pub last_seq: u64,
    pub last_at: Instant,
}

/// Operator-facing autosave health, emitted on transitions as the
/// "autosave-health" event. Cleared to Healthy ONLY by a durable success.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutosaveHealth {
    /// "healthy" | "delayed" | "failed"
    pub status: &'static str,
    pub consecutive_failures: u32,
    pub error: Option<String>,
}

impl AutosaveHealth {
    pub fn healthy() -> Self {
        Self {
            status: "healthy",
            consecutive_failures: 0,
            error: None,
        }
    }
}

/// Shared app state. The engine is the single source of truth for show state;
/// everything else here is app plumbing (assets for `ptasset://`, autosave
/// bookkeeping, pending crash recovery).
pub struct AppState {
    pub engine: Mutex<Engine>,
    pub assets: Mutex<Assets>,
    /// DOCUMENT mutation counter: project content changed (rundown, theme,
    /// layouts, outputs, settings, assets). Forces a full project+assets
    /// autosave. The autosave task tracks the last durably-saved value and
    /// never advances it on a failed write, so failures retry without
    /// needing another mutation.
    pub doc_dirty: AtomicU64,
    /// RUNTIME mutation counter: live show state changed (clocks, cue,
    /// messages, blackout). Only requires a cheap runtime-checkpoint write —
    /// a timer Start must never cost re-zipping every logo. Same
    /// saved-cursor retry discipline as `doc_dirty`.
    pub run_dirty: AtomicU64,
    /// Last snapshot emitted to windows, for change-detection at tick time.
    pub last_emitted: Mutex<Option<StateSnapshot>>,
    pub autosave_dir: PathBuf,
    /// Recovery data found at startup (unclean previous exit), awaiting the
    /// operator's accept/decline.
    pub recovery: Mutex<Option<RecoveryData>>,
    /// Latest-value snapshot fan-out for LAN WebSocket clients. Slow clients
    /// never replay a backlog of stale 100 ms frames — they always observe
    /// the newest snapshot (`watch` semantics).
    pub snap_tx: watch::Sender<Option<StateSnapshot>>,
    /// Running LAN server, if the operator enabled it.
    pub lan_server: Mutex<Option<protimer_server::ServerHandle>>,
    /// Whether the running LAN server was started with a PIN (for status UI).
    pub lan_pin_required: Mutex<bool>,
    /// Per-output liveness beats keyed by window id (display windows report
    /// their own render progress). Basis for operator-visible display health.
    pub display_beats: Mutex<HashMap<String, DisplayBeat>>,
    /// Held while Show Mode is armed; released (and the OS lock with it) on
    /// disarm or app exit.
    pub sleep_inhibitor: Mutex<Option<crate::sleep::SleepInhibitor>>,
}

impl AppState {
    pub fn new(autosave_dir: PathBuf) -> Self {
        Self {
            engine: Mutex::new(Engine::new(Default::default())),
            assets: Mutex::new(Assets::new()),
            doc_dirty: AtomicU64::new(0),
            run_dirty: AtomicU64::new(0),
            last_emitted: Mutex::new(None),
            autosave_dir,
            recovery: Mutex::new(None),
            snap_tx: watch::channel(None).0,
            lan_server: Mutex::new(None),
            lan_pin_required: Mutex::new(false),
            display_beats: Mutex::new(HashMap::new()),
            sleep_inhibitor: Mutex::new(None),
        }
    }
}

impl AppState {
    pub fn mark_doc_dirty(&self) {
        self.doc_dirty.fetch_add(1, Ordering::Relaxed);
    }

    pub fn mark_runtime_dirty(&self) {
        self.run_dirty.fetch_add(1, Ordering::Relaxed);
    }
}

/// Poison-recovering lock: a panicked holder must never take down a live
/// show. The data may reflect a partially-applied operation; the engine's
/// invariants are per-command, so rendering/state stay usable and the next
/// command proceeds. Deliberate policy per the PR review ("handle lock
/// poisoning deliberately").
pub fn relock<'a, T>(m: &'a Mutex<T>) -> std::sync::MutexGuard<'a, T> {
    m.lock().unwrap_or_else(|poisoned| {
        eprintln!("mutex poisoned; recovering (a previous holder panicked)");
        poisoned.into_inner()
    })
}

pub fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
