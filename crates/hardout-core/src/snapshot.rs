use crate::rundown::SegmentId;
use crate::timer::TrtMode;
use serde::{Deserialize, Serialize};

/// Countdown color state, computed engine-side so every display agrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Green,
    Amber,
    Red,
    Overtime,
}

/// Operator authority mode. Setup allows structural edits; Show blocks
/// destructive/structural commands in the Rust engine (not only the UI).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowMode {
    #[default]
    Setup,
    Show,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimerView {
    /// Signed; negative = overtime. Includes operator adjustments.
    pub remaining_ms: i64,
    pub elapsed_ms: u64,
    pub allotted_ms: u64,
    pub adjustment_ms: i64,
    pub running: bool,
    pub phase: Phase,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrtView {
    pub elapsed_ms: u64,
    /// Present only in countdown mode; signed, negative = over.
    pub remaining_ms: Option<i64>,
    #[serde(flatten)]
    pub mode: TrtMode,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CueInfo {
    pub id: SegmentId,
    pub title: String,
    pub presenter: String,
    pub notes: String,
    pub planned_ms: u64,
    /// Scheduled start as ms since local midnight, when the rundown carries
    /// wall-clock times. `None` for duration-only rundowns.
    #[serde(default)]
    pub scheduled_start_ms: Option<i64>,
    /// True when this segment is a hard anchor (starts at its scheduled
    /// time regardless of overruns before it).
    #[serde(default)]
    pub anchor: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CueView {
    pub index: Option<usize>,
    pub total: usize,
    pub current: Option<CueInfo>,
    pub next: Option<CueInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageView {
    pub text: String,
    pub flash: bool,
    /// Milliseconds until auto-clear, if set.
    pub expires_in_ms: Option<u64>,
}

/// The single wire format every renderer consumes — Tauri windows and LAN
/// WebSocket clients alike. ~300-600 bytes of JSON, pushed at up to 10 Hz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateSnapshot {
    /// Monotonic sequence number; clients drop stale frames.
    pub seq: u64,
    pub timer: TimerView,
    pub trt: TrtView,
    /// Schedule diff: positive = behind, negative = ahead.
    pub diff_ms: i64,
    /// Wall clock, epoch ms — clients format time-of-day locally.
    pub clock_ms: u64,
    pub cue: CueView,
    pub message: Option<MessageView>,
    pub blackout: bool,
    /// Increments on FlashDisplays; clients animate on change.
    pub flash_seq: u64,
    /// Increments when the live segment's time runs out, bell on or off;
    /// the operator window rings on change.
    #[serde(default)]
    pub time_up_seq: u64,
    /// Bumps signal clients to refetch config (layouts/theme are pulled,
    /// not pushed at 10 Hz).
    pub theme_rev: u32,
    pub layout_rev: u32,
    /// Bumps when rundown CONTENT changes (edit/move/remove/replace/project
    /// load). Operator UIs refetch the segment list exactly then — no
    /// eventual polling.
    #[serde(default)]
    pub rundown_rev: u32,
    /// Bumps on ANY applied document mutation (rundown, theme, layouts,
    /// outputs, settings). Explicit freshness signal for editors and
    /// settings panels.
    #[serde(default)]
    pub doc_rev: u32,
    /// Setup vs armed Show Mode (session authority).
    #[serde(default)]
    pub show_mode: ShowMode,
}

impl StateSnapshot {
    /// The same state for people outside the control room: segment notes are
    /// the operator's own.
    pub fn without_notes(mut self) -> Self {
        for cue in [&mut self.cue.current, &mut self.cue.next]
            .into_iter()
            .flatten()
        {
            cue.notes.clear();
        }
        self
    }
}
