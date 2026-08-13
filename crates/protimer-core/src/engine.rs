use crate::command::Command;
use crate::event::Event;
use crate::message::DisplayMessage;
use crate::project::Project;
use crate::rundown::{Segment, SegmentRecord, Thresholds};
use crate::snapshot::{
    CueInfo, CueView, MessageView, Phase, StateSnapshot, TimerView, TrtView,
};
use crate::timer::{compute_diff, compute_phase, ShowClock, SpeakerTimer};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Serializable runtime position, persisted alongside autosaves so a crash
/// mid-show can be recovered (cue position, actuals, timer/TRT accumulation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeState {
    pub current_index: Option<usize>,
    /// Stable identity of the live cue; preferred over `current_index` on
    /// restore so rundown edits between checkpoint and recovery can't shift
    /// the operator onto the wrong segment.
    #[serde(default)]
    pub current_segment_id: Option<crate::rundown::SegmentId>,
    pub records: Vec<SegmentRecord>,
    pub timer_accumulated_ms: u64,
    pub timer_adjustment_ms: i64,
    pub timer_was_running: bool,
    pub trt_accumulated_ms: u64,
    pub trt_was_running: bool,
    /// Wall-clock stamp (epoch ms) at export, so recovery can offer to include
    /// the time that passed while the app was down.
    pub wall_ms: u64,
    /// Monotonic checkpoint generation, paired durably with the project
    /// autosave it belongs to (see protimer-persist).
    #[serde(default)]
    pub generation: u64,
}

/// The authoritative show state machine. Lives inside one actor task; nothing
/// else holds mutable show state. All methods take `now: Instant` so behavior
/// is deterministic under test.
pub struct Engine {
    project: Project,
    current_index: Option<usize>,
    timer: SpeakerTimer,
    trt: ShowClock,
    records: Vec<SegmentRecord>,
    message: Option<DisplayMessage>,
    blackout: bool,
    flash_seq: u64,
    theme_rev: u32,
    layout_rev: u32,
    seq: u64,
    last_phase: Phase,
}

impl Engine {
    pub fn new(project: Project) -> Self {
        let trt_mode = project.settings.trt_mode;
        Self {
            project,
            current_index: None,
            timer: SpeakerTimer::default(),
            trt: ShowClock::with_mode(trt_mode),
            records: Vec::new(),
            message: None,
            blackout: false,
            flash_seq: 0,
            theme_rev: 0,
            layout_rev: 0,
            seq: 0,
            last_phase: Phase::Idle,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current_index
    }

    pub fn records(&self) -> &[SegmentRecord] {
        &self.records
    }

    fn current_segment(&self) -> Option<&Segment> {
        self.current_index
            .and_then(|i| self.project.rundown.segments.get(i))
    }

    fn effective_thresholds(&self) -> Thresholds {
        self.current_segment()
            .and_then(|s| s.thresholds)
            .unwrap_or(self.project.settings.default_thresholds)
    }

    /// Record the current segment's actual time iff the operator actually ran
    /// it. Segments left untouched (zero elapsed, not running) are "skipped"
    /// and contribute nothing to the schedule diff.
    fn freeze_current(&mut self, now: Instant) {
        if let Some(seg) = self.current_segment() {
            let touched = self.timer.is_running() || !self.timer.elapsed(now).is_zero();
            if touched {
                self.records.push(SegmentRecord {
                    segment_id: seg.id,
                    actual: self.timer.elapsed(now),
                    planned: seg.planned,
                });
            }
        }
    }

    fn enter_cue(&mut self, index: Option<usize>, now: Instant, auto_start: bool) -> Vec<Event> {
        self.current_index = index;
        self.timer.reset();
        if auto_start && index.is_some() {
            self.timer.start(now);
        }
        vec![Event::CueChanged { index }]
    }

    /// Apply one command; returns events for the operator activity log.
    pub fn apply(&mut self, cmd: Command, now: Instant) -> Vec<Event> {
        use Command::*;
        let mut events = match cmd {
            StartTimer => {
                if self.current_index.is_none() && !self.project.rundown.segments.is_empty() {
                    let mut ev = self.enter_cue(Some(0), now, false);
                    self.timer.start(now);
                    ev.push(Event::TimerStarted);
                    ev
                } else if self.current_index.is_some() && !self.timer.is_running() {
                    self.timer.start(now);
                    vec![Event::TimerStarted]
                } else {
                    vec![]
                }
            }
            PauseTimer => {
                if self.timer.is_running() {
                    self.timer.pause(now);
                    vec![Event::TimerPaused]
                } else {
                    vec![]
                }
            }
            ToggleTimer => {
                if self.timer.is_running() {
                    self.apply(PauseTimer, now)
                } else {
                    self.apply(StartTimer, now)
                }
            }
            ResetTimer => {
                self.timer.reset();
                vec![Event::TimerReset]
            }
            AdjustTimer { delta_ms } => {
                self.timer.adjust(delta_ms);
                vec![Event::TimerAdjusted { delta_ms }]
            }
            NextCue => {
                let total = self.project.rundown.segments.len();
                match self.current_index {
                    None if total > 0 => {
                        self.enter_cue(Some(0), now, self.project.settings.auto_start_on_advance)
                    }
                    Some(i) if i + 1 < total => {
                        self.freeze_current(now);
                        self.enter_cue(
                            Some(i + 1),
                            now,
                            self.project.settings.auto_start_on_advance,
                        )
                    }
                    _ => vec![],
                }
            }
            PrevCue => match self.current_index {
                Some(i) if i > 0 => {
                    // Going back means "redo": the abandoned segment's progress
                    // is discarded and the previous segment's record removed.
                    let prev_id = self.project.rundown.segments[i - 1].id;
                    self.records.retain(|r| r.segment_id != prev_id);
                    self.enter_cue(Some(i - 1), now, false)
                }
                _ => vec![],
            },
            JumpToCue { id } => match self.project.rundown.index_of(id) {
                Some(i) => self.apply(JumpToIndex { index: i }, now),
                None => vec![],
            },
            JumpToIndex { index } => {
                if index >= self.project.rundown.segments.len()
                    || Some(index) == self.current_index
                {
                    vec![]
                } else {
                    self.freeze_current(now);
                    // Re-running a segment replaces its previous record.
                    let target_id = self.project.rundown.segments[index].id;
                    self.records.retain(|r| r.segment_id != target_id);
                    self.enter_cue(
                        Some(index),
                        now,
                        self.project.settings.auto_start_on_advance,
                    )
                }
            }
            StartTrt => {
                if !self.trt.is_running() {
                    self.trt.start(now);
                    vec![Event::TrtStarted]
                } else {
                    vec![]
                }
            }
            PauseTrt => {
                if self.trt.is_running() {
                    self.trt.pause(now);
                    vec![Event::TrtPaused]
                } else {
                    vec![]
                }
            }
            ResetTrt => {
                self.trt.reset();
                vec![Event::TrtReset]
            }
            SetTrtMode { mode } => {
                self.trt.mode = mode;
                self.project.settings.trt_mode = mode;
                vec![]
            }
            PauseAll => {
                let mut ev = vec![];
                if self.timer.is_running() {
                    self.timer.pause(now);
                    ev.push(Event::TimerPaused);
                }
                if self.trt.is_running() {
                    self.trt.pause(now);
                    ev.push(Event::TrtPaused);
                }
                ev
            }
            SetMessage {
                text,
                flash,
                auto_clear_ms,
            } => {
                self.message = Some(DisplayMessage {
                    text: text.clone(),
                    flash,
                    expires_at: auto_clear_ms.map(|ms| now + Duration::from_millis(ms)),
                });
                vec![Event::MessageSet { text }]
            }
            ClearMessage => {
                if self.message.take().is_some() {
                    vec![Event::MessageCleared]
                } else {
                    vec![]
                }
            }
            Blackout { on } => {
                if self.blackout != on {
                    self.blackout = on;
                    vec![Event::BlackoutChanged { on }]
                } else {
                    vec![]
                }
            }
            FlashDisplays => {
                self.flash_seq += 1;
                vec![Event::Flash]
            }
            UpsertSegment { segment, at } => {
                let segs = &mut self.project.rundown.segments;
                if let Some(existing) = segs.iter_mut().find(|s| s.id == segment.id) {
                    *existing = segment;
                } else {
                    let at = at.unwrap_or(segs.len()).min(segs.len());
                    segs.insert(at, segment);
                    // Keep the operator on the same segment if one was live.
                    if let Some(cur) = self.current_index {
                        if at <= cur {
                            self.current_index = Some(cur + 1);
                        }
                    }
                }
                vec![Event::RundownChanged]
            }
            RemoveSegment { id } => {
                let Some(i) = self.project.rundown.index_of(id) else {
                    return vec![];
                };
                self.project.rundown.segments.remove(i);
                self.records.retain(|r| r.segment_id != id);
                match self.current_index {
                    Some(cur) if i == cur => {
                        self.current_index = None;
                        self.timer.reset();
                    }
                    Some(cur) if i < cur => self.current_index = Some(cur - 1),
                    _ => {}
                }
                vec![Event::RundownChanged]
            }
            MoveSegment { id, to } => {
                let Some(from) = self.project.rundown.index_of(id) else {
                    return vec![];
                };
                let current_id = self.current_segment().map(|s| s.id);
                let seg = self.project.rundown.segments.remove(from);
                let to = to.min(self.project.rundown.segments.len());
                self.project.rundown.segments.insert(to, seg);
                if let Some(cid) = current_id {
                    self.current_index = self.project.rundown.index_of(cid);
                }
                vec![Event::RundownChanged]
            }
            SetRundown { rundown } => {
                self.project.rundown = rundown;
                self.current_index = None;
                self.timer.reset();
                self.records.clear();
                vec![Event::RundownChanged, Event::CueChanged { index: None }]
            }
            SetTheme { theme } => {
                self.project.theme = theme;
                self.theme_rev += 1;
                vec![Event::ThemeChanged]
            }
            SetDefaultThresholds { thresholds } => {
                self.project.settings.default_thresholds = thresholds;
                vec![]
            }
            SetAutoStart { on } => {
                self.project.settings.auto_start_on_advance = on;
                vec![]
            }
            UpsertLayout { layout } => {
                if let Some(slot) = self
                    .project
                    .layouts
                    .iter_mut()
                    .find(|l| l.id == layout.id)
                {
                    *slot = layout;
                } else {
                    self.project.layouts.push(layout);
                }
                self.layout_rev += 1;
                vec![Event::LayoutsChanged]
            }
            RemoveLayout { id } => {
                self.project.layouts.retain(|l| l.id != id);
                self.project
                    .outputs
                    .iter_mut()
                    .filter(|o| o.layout_id == id)
                    .for_each(|o| o.layout_id = "builtin.stage".to_string());
                self.layout_rev += 1;
                vec![Event::LayoutsChanged]
            }
            AssignLayout { window, layout_id } => {
                if let Some(out) = self
                    .project
                    .outputs
                    .iter_mut()
                    .find(|o| o.window_id == window)
                {
                    out.layout_id = layout_id.clone();
                } else {
                    self.project.outputs.push(crate::project::OutputConfig {
                        window_id: window.clone(),
                        monitor: None,
                        layout_id: layout_id.clone(),
                    });
                }
                self.layout_rev += 1;
                vec![Event::OutputsChanged]
            }
            SetOutputs { outputs } => {
                self.project.outputs = outputs;
                self.layout_rev += 1;
                vec![Event::OutputsChanged]
            }
            LoadProject { project } => {
                self.trt = ShowClock::with_mode(project.settings.trt_mode);
                self.project = project;
                self.current_index = None;
                self.timer.reset();
                self.records.clear();
                self.message = None;
                self.blackout = false;
                self.theme_rev += 1;
                self.layout_rev += 1;
                vec![Event::ProjectLoaded, Event::CueChanged { index: None }]
            }
        };
        events.extend(self.check_phase(now));
        events
    }

    /// Periodic housekeeping: message expiry and phase-crossing events.
    pub fn tick(&mut self, now: Instant) -> Vec<Event> {
        let mut events = vec![];
        if let Some(msg) = &self.message {
            if msg.expires_at.is_some_and(|t| now >= t) {
                self.message = None;
                events.push(Event::MessageCleared);
            }
        }
        events.extend(self.check_phase(now));
        events
    }

    fn check_phase(&mut self, now: Instant) -> Vec<Event> {
        let phase = self.phase(now);
        if phase != self.last_phase {
            self.last_phase = phase;
            vec![Event::PhaseChanged { phase }]
        } else {
            vec![]
        }
    }

    fn phase(&self, now: Instant) -> Phase {
        match self.current_segment() {
            None => Phase::Idle,
            Some(seg) => compute_phase(
                self.timer.remaining_ms(seg.planned, now),
                self.effective_thresholds(),
            ),
        }
    }

    pub fn diff_ms(&self, now: Instant) -> i64 {
        compute_diff(
            &self.records,
            self.current_segment().map(|s| s.planned),
            self.current_segment().map(|_| self.timer.elapsed(now)),
        )
    }

    /// Resolve all monotonic anchors into a plain-number wire snapshot.
    /// `wall_ms` is the caller's wall clock (epoch ms) for time-of-day display.
    pub fn snapshot(&mut self, now: Instant, wall_ms: u64) -> StateSnapshot {
        self.seq += 1;
        let seg = self.current_segment();
        let allotted = seg.map(|s| s.planned).unwrap_or_default();
        let cue_info = |s: &Segment| CueInfo {
            id: s.id,
            title: s.title.clone(),
            presenter: s.presenter.clone(),
            notes: s.notes.clone(),
            planned_ms: s.planned.as_millis() as u64,
        };
        StateSnapshot {
            seq: self.seq,
            timer: TimerView {
                remaining_ms: self.timer.remaining_ms(allotted, now),
                elapsed_ms: self.timer.elapsed(now).as_millis() as u64,
                allotted_ms: allotted.as_millis() as u64,
                adjustment_ms: self.timer.adjustment_ms(),
                running: self.timer.is_running(),
                phase: self.phase(now),
            },
            trt: TrtView {
                elapsed_ms: self.trt.elapsed(now).as_millis() as u64,
                remaining_ms: self.trt.remaining_ms(now),
                mode: self.trt.mode,
                running: self.trt.is_running(),
            },
            diff_ms: self.diff_ms(now),
            clock_ms: wall_ms,
            cue: CueView {
                index: self.current_index,
                total: self.project.rundown.segments.len(),
                current: seg.map(cue_info),
                next: self
                    .current_index
                    .map(|i| i + 1)
                    .or(Some(0).filter(|_| self.current_index.is_none()))
                    .and_then(|i| self.project.rundown.segments.get(i))
                    .map(cue_info),
            },
            message: self.message.as_ref().map(|m| MessageView {
                text: m.text.clone(),
                flash: m.flash,
                expires_in_ms: m.expires_at.map(|t| {
                    t.saturating_duration_since(now).as_millis() as u64
                }),
            }),
            blackout: self.blackout,
            flash_seq: self.flash_seq,
            theme_rev: self.theme_rev,
            layout_rev: self.layout_rev,
        }
    }

    /// Export the recoverable runtime position (see `RuntimeState`).
    pub fn export_runtime(&self, now: Instant, wall_ms: u64) -> RuntimeState {
        RuntimeState {
            current_index: self.current_index,
            current_segment_id: self.current_segment().map(|s| s.id),
            records: self.records.clone(),
            timer_accumulated_ms: self.timer.elapsed(now).as_millis() as u64,
            timer_adjustment_ms: self.timer.adjustment_ms(),
            timer_was_running: self.timer.is_running(),
            trt_accumulated_ms: self.trt.elapsed(now).as_millis() as u64,
            trt_was_running: self.trt.is_running(),
            wall_ms,
            generation: 0, // stamped by the persistence layer
        }
    }

    /// Restore a crashed show. `downtime` is added to running clocks when the
    /// operator chooses to count the time the app was down; both clocks come
    /// back PAUSED — the operator resumes deliberately.
    pub fn restore_runtime(&mut self, rs: &RuntimeState, downtime: Duration) {
        let gap = |was_running: bool| if was_running { downtime } else { Duration::ZERO };
        // Prefer stable segment identity; fall back to the recorded index.
        self.current_index = rs
            .current_segment_id
            .and_then(|id| self.project.rundown.index_of(id))
            .or(rs
                .current_index
                .filter(|&i| i < self.project.rundown.segments.len()));
        self.records = rs.records.clone();
        self.timer = SpeakerTimer::restore(
            Duration::from_millis(rs.timer_accumulated_ms) + gap(rs.timer_was_running),
            rs.timer_adjustment_ms,
        );
        self.trt = ShowClock::restore(
            Duration::from_millis(rs.trt_accumulated_ms) + gap(rs.trt_was_running),
            self.project.settings.trt_mode,
        );
    }
}
