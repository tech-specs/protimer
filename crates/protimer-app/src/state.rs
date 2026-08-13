use protimer_core::{Engine, StateSnapshot};
use protimer_persist::{Assets, RecoveryData};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use tokio::sync::broadcast;

/// Shared app state. The engine is the single source of truth for show state;
/// everything else here is app plumbing (assets for `ptasset://`, autosave
/// bookkeeping, pending crash recovery).
pub struct AppState {
    pub engine: Mutex<Engine>,
    pub assets: Mutex<Assets>,
    /// Set on any mutating command; drained by the autosave task.
    pub dirty: AtomicBool,
    /// Last snapshot emitted to windows, for change-detection at tick time.
    pub last_emitted: Mutex<Option<StateSnapshot>>,
    pub autosave_dir: PathBuf,
    /// Recovery data found at startup (unclean previous exit), awaiting the
    /// operator's accept/decline.
    pub recovery: Mutex<Option<RecoveryData>>,
    /// Snapshot fan-out shared with the LAN server's WebSocket clients.
    pub snap_tx: broadcast::Sender<StateSnapshot>,
    /// Running LAN server, if the operator enabled it.
    pub lan_server: Mutex<Option<protimer_server::ServerHandle>>,
}

impl AppState {
    pub fn new(autosave_dir: PathBuf) -> Self {
        Self {
            engine: Mutex::new(Engine::new(Default::default())),
            assets: Mutex::new(Assets::new()),
            dirty: AtomicBool::new(false),
            last_emitted: Mutex::new(None),
            autosave_dir,
            recovery: Mutex::new(None),
            snap_tx: broadcast::channel(16).0,
            lan_server: Mutex::new(None),
        }
    }
}

pub fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
