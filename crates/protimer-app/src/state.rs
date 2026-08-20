use protimer_core::{Engine, StateSnapshot};
use protimer_persist::{Assets, RecoveryData};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tokio::sync::watch;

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
    /// Mutation counter (doubles as the autosave generation). The autosave
    /// task tracks the last durably-saved value and never advances it on a
    /// failed write, so failures retry without needing another mutation.
    pub dirty: AtomicU64,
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
}

impl AppState {
    pub fn new(autosave_dir: PathBuf) -> Self {
        Self {
            engine: Mutex::new(Engine::new(Default::default())),
            assets: Mutex::new(Assets::new()),
            dirty: AtomicU64::new(0),
            last_emitted: Mutex::new(None),
            autosave_dir,
            recovery: Mutex::new(None),
            snap_tx: watch::channel(None).0,
            lan_server: Mutex::new(None),
            lan_pin_required: Mutex::new(false),
        }
    }
}

impl AppState {
    pub fn mark_dirty(&self) {
        self.dirty.fetch_add(1, Ordering::Relaxed);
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
