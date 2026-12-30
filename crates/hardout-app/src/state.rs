use hardout_core::{CrewView, Engine, RecoveryView, StateSnapshot};
use hardout_persist::{Assets, RecoveryData};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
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
/// everything else here is app plumbing (assets for `showasset://`, autosave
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
    /// Latest crew view for the LAN crew page, refreshed about once a second.
    pub crew_tx: watch::Sender<Option<CrewView>>,
    /// Ways to get back on time, for the operator window and show leads.
    pub recovery_tx: watch::Sender<Option<RecoveryView>>,
    /// Running LAN server, if the operator enabled it.
    pub lan_server: Mutex<Option<hardout_server::ServerHandle>>,
    /// Whether the running LAN server was started with a PIN (for status UI).
    pub lan_pin_required: Mutex<bool>,
    /// Per-output liveness beats keyed by window id (display windows report
    /// their own render progress). Basis for operator-visible display health.
    pub display_beats: Mutex<HashMap<String, DisplayBeat>>,
    /// Held while Show Mode is armed; released (and the OS lock with it) on
    /// disarm or app exit.
    pub sleep_inhibitor: Mutex<Option<crate::sleep::SleepInhibitor>>,
    /// The show day, as a local calendar day number, that scheduled starts
    /// are measured from. `NO_SHOW_DAY` until the first time of day is asked
    /// for. See [`AppState::local_tod_ms`].
    show_day: AtomicI64,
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
            crew_tx: watch::channel(None).0,
            recovery_tx: watch::channel(None).0,
            lan_server: Mutex::new(None),
            lan_pin_required: Mutex::new(false),
            display_beats: Mutex::new(HashMap::new()),
            sleep_inhibitor: Mutex::new(None),
            show_day: AtomicI64::new(NO_SHOW_DAY),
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

const NO_SHOW_DAY: i64 = i64::MIN;

impl AppState {
    /// Local wall-clock time of day in ms, measured from midnight **on the
    /// show day** — the calendar day the running show started on.
    ///
    /// Two things this must get right, and epoch arithmetic gets both wrong:
    ///
    /// - **Time zone.** `scheduled_start` is a local label ("12:00 lunch").
    ///   Taking `epoch_ms % 24h` would answer in UTC, so every schedule
    ///   would be off by the local offset everywhere but Greenwich. The
    ///   local hour/minute/second is read from the calendar instead, which
    ///   also keeps a DST shift meaning what the wall clock in the room
    ///   says.
    /// - **Past midnight.** A show that runs to 02:30 is at 26:30 on its own
    ///   day, which is how [`hardout_core::TimeOfDay`] stores it. Snapping
    ///   back to zero at midnight would read as being nineteen hours early.
    ///   So while the show is armed the day stays put and the clock counts
    ///   past 24 h; the day re-anchors once the show is disarmed, or if the
    ///   app has simply been left open (beyond the 48 h `TimeOfDay` range).
    pub fn local_tod_ms(&self, armed: bool) -> i64 {
        use chrono::{Datelike, Local, Timelike};
        let now = Local::now();
        let t = now.time();
        let ms_today = (t.num_seconds_from_midnight() as i64) * 1000
            + (t.nanosecond() / 1_000_000).min(999) as i64;
        self.tod_from(now.date_naive().num_days_from_ce() as i64, ms_today, armed)
    }

    /// The show-day arithmetic of [`AppState::local_tod_ms`], separated from
    /// the calendar so it can be tested without waiting for midnight.
    fn tod_from(&self, today: i64, ms_today: i64, armed: bool) -> i64 {
        let base = self.show_day.load(Ordering::Relaxed);
        // Re-anchor when there is no show day yet, when the show is not
        // running (so tomorrow's show starts from tomorrow's midnight), when
        // the clock went backwards, or when more than one day has passed —
        // beyond that the value would leave TimeOfDay's 48 h range and the
        // app has plainly just been left open.
        let base = if base == NO_SHOW_DAY || !armed || today < base || today - base > 1 {
            self.show_day.store(today, Ordering::Relaxed);
            today
        } else {
            base
        };
        ms_today + 86_400_000 * (today - base)
    }
}

pub fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AppState {
        AppState::new(PathBuf::from("/nonexistent"))
    }

    const NINE_AM: i64 = 9 * 3_600_000;
    const TWO_AM: i64 = 2 * 3_600_000;

    #[test]
    fn an_ordinary_day_is_just_the_time_of_day() {
        let s = state();
        assert_eq!(s.tod_from(700_000, NINE_AM, false), NINE_AM);
        assert_eq!(s.tod_from(700_000, NINE_AM, true), NINE_AM);
    }

    #[test]
    fn an_armed_show_keeps_counting_past_midnight() {
        let s = state();
        // 23:00, show running.
        s.tod_from(700_000, 23 * 3_600_000, true);
        // 02:00 the next morning is 26:00 on the show's own day — the form
        // TimeOfDay uses for a past-midnight scheduled start.
        assert_eq!(s.tod_from(700_001, TWO_AM, true), 26 * 3_600_000);
    }

    #[test]
    fn a_disarmed_show_re_anchors_to_the_new_day() {
        let s = state();
        s.tod_from(700_000, 23 * 3_600_000, true);
        assert_eq!(s.tod_from(700_001, TWO_AM, false), TWO_AM);
        // And stays re-anchored once it arms again.
        assert_eq!(s.tod_from(700_001, NINE_AM, true), NINE_AM);
    }

    #[test]
    fn a_stale_show_day_is_abandoned_rather_than_run_away() {
        let s = state();
        s.tod_from(700_000, NINE_AM, true);
        // Left armed for days: past 48 h the value would be meaningless, so
        // the day re-anchors instead of climbing.
        assert_eq!(s.tod_from(700_005, NINE_AM, true), NINE_AM);
    }

    #[test]
    fn a_clock_moved_backwards_re_anchors() {
        let s = state();
        s.tod_from(700_000, NINE_AM, true);
        assert_eq!(s.tod_from(699_999, NINE_AM, true), NINE_AM);
    }
}
